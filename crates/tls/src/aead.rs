// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
//! Authenticated encryption: ChaCha20-Poly1305 (RFC 8439) and AES-GCM
//! (NIST SP 800-38D) with 128- and 256-bit keys.
//!
//! ChaCha20, Poly1305 and GHASH run in constant time. AES uses its S-box
//! as a lookup table, which is not constant time: an attacker sharing the
//! CPU could in principle learn key bits from cache timing. A TLS client
//! offers ChaCha20-Poly1305 first for that reason; AES-NI would remove the
//! issue later (ADR 0031).

use crate::hmac::ct_eq;
use alloc::vec::Vec;

/// Tag length of every AEAD here.
pub const TAG: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The tag did not match: the data was changed, or the key is wrong.
    BadTag,
    BadLength,
}

// ---------------------------------------------------------------- ChaCha20

fn chacha_block(key: &[u32; 8], counter: u32, nonce: &[u32; 3]) -> [u8; 64] {
    let mut s = [0u32; 16];
    s[0..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    s[4..12].copy_from_slice(key);
    s[12] = counter;
    s[13..16].copy_from_slice(nonce);
    let mut w = s;
    fn qr(w: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
        w[a] = w[a].wrapping_add(w[b]);
        w[d] = (w[d] ^ w[a]).rotate_left(16);
        w[c] = w[c].wrapping_add(w[d]);
        w[b] = (w[b] ^ w[c]).rotate_left(12);
        w[a] = w[a].wrapping_add(w[b]);
        w[d] = (w[d] ^ w[a]).rotate_left(8);
        w[c] = w[c].wrapping_add(w[d]);
        w[b] = (w[b] ^ w[c]).rotate_left(7);
    }
    for _ in 0..10 {
        qr(&mut w, 0, 4, 8, 12);
        qr(&mut w, 1, 5, 9, 13);
        qr(&mut w, 2, 6, 10, 14);
        qr(&mut w, 3, 7, 11, 15);
        qr(&mut w, 0, 5, 10, 15);
        qr(&mut w, 1, 6, 11, 12);
        qr(&mut w, 2, 7, 8, 13);
        qr(&mut w, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[4 * i..4 * i + 4].copy_from_slice(&w[i].wrapping_add(s[i]).to_le_bytes());
    }
    out
}

fn words<const N: usize>(b: &[u8]) -> [u32; N] {
    core::array::from_fn(|i| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()))
}

/// XOR `data` with the ChaCha20 key stream starting at block `counter`.
pub fn chacha20(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    let (k, n) = (words::<8>(key), words::<3>(nonce));
    for (i, chunk) in data.chunks_mut(64).enumerate() {
        let ks = chacha_block(&k, counter.wrapping_add(i as u32), &n);
        for (d, s) in chunk.iter_mut().zip(ks) {
            *d ^= s;
        }
    }
}

// ---------------------------------------------------------------- Poly1305

/// Poly1305 (RFC 8439 section 2.5), three 44/44/42-bit limbs.
struct Poly1305 {
    r: [u64; 3],
    s: [u64; 2],
    h: [u64; 3],
    pad: [u64; 2],
}

const M44: u64 = (1 << 44) - 1;
const M42: u64 = (1 << 42) - 1;

impl Poly1305 {
    fn new(key: &[u8; 32]) -> Self {
        let t0 = u64::from_le_bytes(key[0..8].try_into().unwrap());
        let t1 = u64::from_le_bytes(key[8..16].try_into().unwrap());
        let r = [
            t0 & 0xffc_0fff_ffff,
            ((t0 >> 44) | (t1 << 20)) & 0xfff_ffc0_ffff,
            (t1 >> 24) & 0x00f_ffff_fc0f,
        ];
        Poly1305 {
            r,
            s: [r[1] * (5 << 2), r[2] * (5 << 2)],
            h: [0; 3],
            pad: [
                u64::from_le_bytes(key[16..24].try_into().unwrap()),
                u64::from_le_bytes(key[24..32].try_into().unwrap()),
            ],
        }
    }

    /// One 16-byte block (`hibit` 1 << 40 for full blocks; padded ones
    /// carry their own 1 byte and pass 0).
    fn block(&mut self, m: &[u8; 16], hibit: u64) {
        let t0 = u64::from_le_bytes(m[0..8].try_into().unwrap());
        let t1 = u64::from_le_bytes(m[8..16].try_into().unwrap());
        let [mut h0, mut h1, mut h2] = self.h;
        h0 += t0 & M44;
        h1 += ((t0 >> 44) | (t1 << 20)) & M44;
        h2 += ((t1 >> 24) & M42) | hibit;
        let [r0, r1, r2] = self.r;
        let [s1, s2] = self.s;
        let m = |a: u64, b: u64| a as u128 * b as u128;
        let d0 = m(h0, r0) + m(h1, s2) + m(h2, s1);
        let mut d1 = m(h0, r1) + m(h1, r0) + m(h2, s2);
        let mut d2 = m(h0, r2) + m(h1, r1) + m(h2, r0);
        let mut c = (d0 >> 44) as u64;
        h0 = d0 as u64 & M44;
        d1 += c as u128;
        c = (d1 >> 44) as u64;
        h1 = d1 as u64 & M44;
        d2 += c as u128;
        c = (d2 >> 42) as u64;
        h2 = d2 as u64 & M42;
        h0 += c * 5;
        c = h0 >> 44;
        h0 &= M44;
        h1 += c;
        self.h = [h0, h1, h2];
    }

    /// Absorb `data`, zero-padded to 16 bytes (as the AEAD construction does).
    fn padded(&mut self, data: &[u8]) {
        for chunk in data.chunks(16) {
            let mut b = [0u8; 16];
            b[..chunk.len()].copy_from_slice(chunk);
            self.block(&b, 1 << 40);
        }
    }

    fn finish(self) -> [u8; 16] {
        let [mut h0, mut h1, mut h2] = self.h;
        let mut c = h1 >> 44;
        h1 &= M44;
        h2 += c;
        c = h2 >> 42;
        h2 &= M42;
        h0 += c * 5;
        c = h0 >> 44;
        h0 &= M44;
        h1 += c;
        c = h1 >> 44;
        h1 &= M44;
        h2 += c;
        c = h2 >> 42;
        h2 &= M42;
        h0 += c * 5;
        c = h0 >> 44;
        h0 &= M44;
        h1 += c;
        // h - p, used if it does not go negative.
        let mut g0 = h0 + 5;
        c = g0 >> 44;
        g0 &= M44;
        let mut g1 = h1 + c;
        c = g1 >> 44;
        g1 &= M44;
        let mut g2 = (h2 + c).wrapping_sub(1 << 42);
        let mask = (g2 >> 63).wrapping_sub(1);
        g0 &= mask;
        g1 &= mask;
        g2 &= mask;
        let keep = !mask;
        h0 = (h0 & keep) | g0;
        h1 = (h1 & keep) | g1;
        h2 = (h2 & keep) | g2;
        // + s, modulo 2^128.
        let [t0, t1] = self.pad;
        h0 += t0 & M44;
        c = h0 >> 44;
        h0 &= M44;
        h1 += (((t0 >> 44) | (t1 << 20)) & M44) + c;
        c = h1 >> 44;
        h1 &= M44;
        h2 += ((t1 >> 24) & M42) + c;
        h2 &= M42;
        let lo = h0 | (h1 << 44);
        let hi = (h1 >> 20) | (h2 << 24);
        let mut out = [0u8; 16];
        out[0..8].copy_from_slice(&lo.to_le_bytes());
        out[8..16].copy_from_slice(&hi.to_le_bytes());
        out
    }
}

/// Poly1305 of a whole message (for the RFC's test of the MAC alone).
pub fn poly1305(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let mut p = Poly1305::new(key);
    let mut chunks = msg.chunks_exact(16);
    for c in &mut chunks {
        p.block(c.try_into().unwrap(), 1 << 40);
    }
    let rest = chunks.remainder();
    if !rest.is_empty() {
        let mut b = [0u8; 16];
        b[..rest.len()].copy_from_slice(rest);
        b[rest.len()] = 1;
        p.block(&b, 0);
    }
    p.finish()
}

fn chacha_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let mut otk = [0u8; 64];
    chacha20(key, nonce, 0, &mut otk);
    let mut p = Poly1305::new(otk[..32].try_into().unwrap());
    p.padded(aad);
    p.padded(ct);
    let mut lens = [0u8; 16];
    lens[0..8].copy_from_slice(&(aad.len() as u64).to_le_bytes());
    lens[8..16].copy_from_slice(&(ct.len() as u64).to_le_bytes());
    p.block(&lens, 1 << 40);
    p.finish()
}

/// Encrypt `data` in place and return the tag.
pub fn chacha20_poly1305_seal(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    data: &mut [u8],
) -> [u8; 16] {
    chacha20(key, nonce, 1, data);
    chacha_tag(key, nonce, aad, data)
}

/// Check the tag, then decrypt `data` in place.
pub fn chacha20_poly1305_open(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    data: &mut [u8],
    tag: &[u8],
) -> Result<(), Error> {
    if !ct_eq(&chacha_tag(key, nonce, aad, data), tag) {
        return Err(Error::BadTag);
    }
    chacha20(key, nonce, 1, data);
    Ok(())
}

// ---------------------------------------------------------------- AES

/// The AES S-box, computed (multiplicative inverse in GF(2^8), then the
/// affine map) instead of typed in.
const fn sbox() -> [u8; 256] {
    const fn gmul(mut a: u8, mut b: u8) -> u8 {
        let mut p = 0u8;
        while b != 0 {
            if b & 1 != 0 {
                p ^= a;
            }
            let hi = a & 0x80;
            a <<= 1;
            if hi != 0 {
                a ^= 0x1b;
            }
            b >>= 1;
        }
        p
    }
    let mut s = [0u8; 256];
    let mut x = 0usize;
    while x < 256 {
        // Inverse by search (const fn, done once at compile time).
        let mut inv = 0u8;
        if x != 0 {
            let mut y = 1usize;
            while y < 256 {
                if gmul(x as u8, y as u8) == 1 {
                    inv = y as u8;
                    break;
                }
                y += 1;
            }
        }
        let b = inv;
        s[x] = b ^ b.rotate_left(1) ^ b.rotate_left(2) ^ b.rotate_left(3) ^ b.rotate_left(4) ^ 0x63;
        x += 1;
    }
    s
}

static SBOX: [u8; 256] = sbox();

const fn inv_sbox() -> [u8; 256] {
    let s = sbox();
    let mut inv = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        inv[s[i] as usize] = i as u8;
        i += 1;
    }
    inv
}

static INV_SBOX: [u8; 256] = inv_sbox();

/// Multiplication in AES's GF(2^8).
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

fn xtime(a: u8) -> u8 {
    (a << 1) ^ (0x1b & 0u8.wrapping_sub(a >> 7))
}

/// An expanded AES key (128 or 256 bits).
#[derive(Clone)]
pub struct Aes {
    rk: Vec<[u8; 16]>,
}

impl Aes {
    pub fn new(key: &[u8]) -> Result<Aes, Error> {
        let nk = match key.len() {
            16 => 4,
            32 => 8,
            _ => return Err(Error::BadLength),
        };
        let rounds = nk + 6;
        let total = 4 * (rounds + 1);
        let mut w: Vec<[u8; 4]> = key.chunks(4).map(|c| c.try_into().unwrap()).collect();
        let mut rcon = 1u8;
        for i in nk..total {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [
                    SBOX[t[1] as usize] ^ rcon,
                    SBOX[t[2] as usize],
                    SBOX[t[3] as usize],
                    SBOX[t[0] as usize],
                ];
                rcon = xtime(rcon);
            } else if nk > 6 && i % nk == 4 {
                t = t.map(|b| SBOX[b as usize]);
            }
            let p = w[i - nk];
            w.push(core::array::from_fn(|j| p[j] ^ t[j]));
        }
        let rk = w
            .chunks(4)
            .map(|c| core::array::from_fn(|i| c[i / 4][i % 4]))
            .collect();
        Ok(Aes { rk })
    }

    /// Encrypt one block.
    pub fn encrypt(&self, b: &mut [u8; 16]) {
        let n = self.rk.len() - 1;
        let xor = |s: &mut [u8; 16], k: &[u8; 16]| {
            for i in 0..16 {
                s[i] ^= k[i];
            }
        };
        xor(b, &self.rk[0]);
        for r in 1..=n {
            // SubBytes and ShiftRows (column-major state: byte 4c + row).
            let s = *b;
            for c in 0..4 {
                for row in 0..4 {
                    b[4 * c + row] = SBOX[s[4 * ((c + row) % 4) + row] as usize];
                }
            }
            if r != n {
                for c in 0..4 {
                    let a: [u8; 4] = b[4 * c..4 * c + 4].try_into().unwrap();
                    let t = a[0] ^ a[1] ^ a[2] ^ a[3];
                    for i in 0..4 {
                        b[4 * c + i] = a[i] ^ t ^ xtime(a[i] ^ a[(i + 1) % 4]);
                    }
                }
            }
            xor(b, &self.rk[r]);
        }
    }

    /// Decrypt one block (the inverse cipher; WPA2's key unwrap needs it).
    pub fn decrypt(&self, b: &mut [u8; 16]) {
        let n = self.rk.len() - 1;
        let xor = |s: &mut [u8; 16], k: &[u8; 16]| {
            for i in 0..16 {
                s[i] ^= k[i];
            }
        };
        xor(b, &self.rk[n]);
        for r in (0..n).rev() {
            // InvShiftRows and InvSubBytes.
            let s = *b;
            for c in 0..4 {
                for row in 0..4 {
                    b[4 * ((c + row) % 4) + row] = INV_SBOX[s[4 * c + row] as usize];
                }
            }
            xor(b, &self.rk[r]);
            if r != 0 {
                for c in 0..4 {
                    let a: [u8; 4] = b[4 * c..4 * c + 4].try_into().unwrap();
                    for i in 0..4 {
                        b[4 * c + i] = gmul(a[i], 14)
                            ^ gmul(a[(i + 1) % 4], 11)
                            ^ gmul(a[(i + 2) % 4], 13)
                            ^ gmul(a[(i + 3) % 4], 9);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- GCM

/// Multiply in GF(2^128) as GCM defines it (bit-reflected), in constant
/// time: no branches or lookups on the data.
fn gf_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        let bit = (x >> (127 - i)) & 1;
        z ^= v & 0u128.wrapping_sub(bit);
        let lsb = v & 1;
        v >>= 1;
        v ^= 0xe1u128 << 120 & 0u128.wrapping_sub(lsb);
    }
    z
}

fn ghash(h: u128, aad: &[u8], ct: &[u8]) -> u128 {
    let mut y = 0u128;
    for part in [aad, ct] {
        for chunk in part.chunks(16) {
            let mut b = [0u8; 16];
            b[..chunk.len()].copy_from_slice(chunk);
            y = gf_mul(y ^ u128::from_be_bytes(b), h);
        }
    }
    let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
    gf_mul(y ^ lens, h)
}

/// AES-GCM with a 12-byte nonce.
#[derive(Clone)]
pub struct AesGcm {
    aes: Aes,
    h: u128,
}

impl AesGcm {
    pub fn new(key: &[u8]) -> Result<AesGcm, Error> {
        let aes = Aes::new(key)?;
        let mut z = [0u8; 16];
        aes.encrypt(&mut z);
        Ok(AesGcm {
            aes,
            h: u128::from_be_bytes(z),
        })
    }

    fn ctr(&self, nonce: &[u8; 12], data: &mut [u8]) {
        for (i, chunk) in data.chunks_mut(16).enumerate() {
            let mut b = [0u8; 16];
            b[..12].copy_from_slice(nonce);
            b[12..].copy_from_slice(&(i as u32 + 2).to_be_bytes());
            self.aes.encrypt(&mut b);
            for (d, k) in chunk.iter_mut().zip(b) {
                *d ^= k;
            }
        }
    }

    fn tag(&self, nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> [u8; 16] {
        let mut j0 = [0u8; 16];
        j0[..12].copy_from_slice(nonce);
        j0[15] = 1;
        self.aes.encrypt(&mut j0);
        (u128::from_be_bytes(j0) ^ ghash(self.h, aad, ct)).to_be_bytes()
    }

    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], data: &mut [u8]) -> [u8; 16] {
        self.ctr(nonce, data);
        self.tag(nonce, aad, data)
    }

    pub fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        data: &mut [u8],
        tag: &[u8],
    ) -> Result<(), Error> {
        if !ct_eq(&self.tag(nonce, aad, data), tag) {
            return Err(Error::BadTag);
        }
        self.ctr(nonce, data);
        Ok(())
    }
}
