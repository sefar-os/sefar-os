// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The cryptography of WPA2-Personal (IEEE 802.11-2020 clause 12):
//! the passphrase-to-PMK function, the PRF, the EAPOL-Key MIC, AES key
//! wrap (RFC 3394) and CCMP (AES-CCM, RFC 3610, M = 8, L = 2).

use crate::sha1::Sha1;
use alloc::vec::Vec;
use tls::aead::Aes;
use tls::hmac::{Hmac, hmac};

pub fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    hmac::<Sha1>(key, data).try_into().unwrap()
}

/// The pairwise master key from a passphrase (PBKDF2-HMAC-SHA1, 4096
/// rounds, the SSID as salt).
pub fn pmk(passphrase: &[u8], ssid: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let base = Hmac::<Sha1>::new(passphrase);
    for (blk, chunk) in out.chunks_mut(20).enumerate() {
        let mut m = base.clone();
        m.update(ssid);
        m.update(&(blk as u32 + 1).to_be_bytes());
        let mut u: [u8; 20] = m.finish().try_into().unwrap();
        let mut t = u;
        for _ in 1..4096 {
            let mut m = base.clone();
            m.update(&u);
            u = m.finish().try_into().unwrap();
            for (a, b) in t.iter_mut().zip(u) {
                *a ^= b;
            }
        }
        chunk.copy_from_slice(&t[..chunk.len()]);
    }
    out
}

/// PRF-n (12.7.1.2): `len` bytes from HMAC-SHA1 over label, 0, data, i.
pub fn prf(key: &[u8], label: &[u8], data: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 20);
    let mut i = 0u8;
    while out.len() < len {
        let mut m = Hmac::<Sha1>::new(key);
        m.update(label);
        m.update(&[0]);
        m.update(data);
        m.update(&[i]);
        out.extend_from_slice(&m.finish());
        i += 1;
    }
    out.truncate(len);
    out
}

/// The pairwise transient key: KCK (16), KEK (16), TK (16).
pub fn ptk(
    pmk: &[u8; 32],
    aa: &[u8; 6],
    spa: &[u8; 6],
    anonce: &[u8; 32],
    snonce: &[u8; 32],
) -> [u8; 48] {
    let mut d = Vec::with_capacity(76);
    let (a1, a2) = if aa < spa { (aa, spa) } else { (spa, aa) };
    d.extend_from_slice(a1);
    d.extend_from_slice(a2);
    let (n1, n2) = if anonce < snonce {
        (anonce, snonce)
    } else {
        (snonce, anonce)
    };
    d.extend_from_slice(n1);
    d.extend_from_slice(n2);
    prf(pmk, b"Pairwise key expansion", &d, 48)
        .try_into()
        .unwrap()
}

/// AES key unwrap (RFC 3394). None if the integrity check fails.
pub fn key_unwrap(kek: &[u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 24 || data.len() % 8 != 0 {
        return None;
    }
    let aes = Aes::new(kek).ok()?;
    let n = data.len() / 8 - 1;
    let mut a: [u8; 8] = data[..8].try_into().ok()?;
    let mut r: Vec<[u8; 8]> = data[8..].chunks(8).map(|c| c.try_into().unwrap()).collect();
    for j in (0..6).rev() {
        for i in (0..n).rev() {
            let t = (n * j + i + 1) as u64;
            let mut b = [0u8; 16];
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                b[k] = a[k] ^ x;
            }
            b[8..].copy_from_slice(&r[i]);
            aes.decrypt(&mut b);
            a.copy_from_slice(&b[..8]);
            r[i].copy_from_slice(&b[8..]);
        }
    }
    if a != [0xa6; 8] {
        return None;
    }
    Some(r.concat())
}

/// AES key wrap (RFC 3394), for tests.
#[allow(clippy::needless_range_loop)] // RFC 3394 indexes R[i]
pub fn key_wrap(kek: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let aes = Aes::new(kek).unwrap();
    let n = data.len() / 8;
    let mut a = [0xa6u8; 8];
    let mut r: Vec<[u8; 8]> = data.chunks(8).map(|c| c.try_into().unwrap()).collect();
    for j in 0..6 {
        for i in 0..n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&a);
            b[8..].copy_from_slice(&r[i]);
            aes.encrypt(&mut b);
            let t = (n * j + i + 1) as u64;
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                a[k] = b[k] ^ x;
            }
            r[i].copy_from_slice(&b[8..]);
        }
    }
    let mut out = a.to_vec();
    out.extend(r.concat());
    out
}

/// AES-CCM with M = 8 (tag), L = 2 (length field), 13-byte nonce.
/// Encrypts `data` in place and returns the tag.
fn ccm(aes: &Aes, nonce: &[u8; 13], aad: &[u8], data: &mut [u8], encrypt: bool) -> [u8; 8] {
    // CBC-MAC over B0, the AAD (length-prefixed) and the plaintext.
    let mut x = [0u8; 16];
    x[0] = 0x40 | (((8 - 2) / 2) << 3) | (2 - 1);
    x[1..14].copy_from_slice(nonce);
    x[14..].copy_from_slice(&(data.len() as u16).to_be_bytes());
    aes.encrypt(&mut x);
    let mut a = Vec::with_capacity(aad.len() + 2);
    a.extend_from_slice(&(aad.len() as u16).to_be_bytes());
    a.extend_from_slice(aad);
    let mac = |x: &mut [u8; 16], part: &[u8]| {
        for chunk in part.chunks(16) {
            for (i, b) in chunk.iter().enumerate() {
                x[i] ^= b;
            }
            aes.encrypt(x);
        }
    };
    mac(&mut x, &a);
    if encrypt {
        mac(&mut x, data);
    }
    // CTR with counter blocks A_i = flags(L-1) | nonce | i.
    let ctr = |i: u16| {
        let mut b = [0u8; 16];
        b[0] = 2 - 1;
        b[1..14].copy_from_slice(nonce);
        b[14..].copy_from_slice(&i.to_be_bytes());
        aes.encrypt(&mut b);
        b
    };
    for (i, chunk) in data.chunks_mut(16).enumerate() {
        let s = ctr(i as u16 + 1);
        for (d, k) in chunk.iter_mut().zip(s) {
            *d ^= k;
        }
    }
    if !encrypt {
        mac(&mut x, data);
    }
    let s0 = ctr(0);
    core::array::from_fn(|i| x[i] ^ s0[i])
}

pub fn ccm_seal(key: &[u8; 16], nonce: &[u8; 13], aad: &[u8], data: &mut [u8]) -> [u8; 8] {
    ccm(&Aes::new(key).unwrap(), nonce, aad, data, true)
}

/// Decrypt in place; false (and the data scrambled) if the tag is wrong.
pub fn ccm_open(key: &[u8; 16], nonce: &[u8; 13], aad: &[u8], data: &mut [u8], tag: &[u8]) -> bool {
    let t = ccm(&Aes::new(key).unwrap(), nonce, aad, data, false);
    // Compare without an early exit.
    tag.len() == 8 && t.iter().zip(tag).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}
