// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Ed25519 signatures (RFC 8032), for signing `.sefar` app packages
//! (docs/sdk-plan.md step 3). Written from the RFC; reuses the field
//! arithmetic of `x25519`. Signing walks the secret scalar in constant
//! time; scalar reduction mod L is a plain shift-and-subtract.

use crate::sha2::{Hash, Sha512};
use crate::x25519::{Fe, add, invert, load, mul, sq, store, sub};
use alloc::vec::Vec;

const ZERO: Fe = [0; 5];
const ONE: Fe = [1, 0, 0, 0, 0];

fn neg(a: &Fe) -> Fe {
    sub(&ZERO, a)
}
fn eq(a: &Fe, b: &Fe) -> bool {
    store(a) == store(b)
}
fn is_neg(a: &Fe) -> u8 {
    store(a)[0] & 1
}
fn small(n: u64) -> Fe {
    [n, 0, 0, 0, 0]
}
/// a^e, e as little-endian bytes (public exponents only).
fn pow(a: &Fe, e: &[u8; 32]) -> Fe {
    let mut r = ONE;
    for i in (0..256).rev() {
        r = sq(&r);
        if (e[i / 8] >> (i % 8)) & 1 == 1 {
            r = mul(&r, a);
        }
    }
    r
}
/// d = -121665/121666.
fn d() -> Fe {
    neg(&mul(&small(121665), &invert(&small(121666))))
}
/// sqrt(-1) = 2^((p-1)/4).
fn sqrt_m1() -> Fe {
    let mut e = [0xffu8; 32];
    e[0] = 0xfb; // (p-1)/4 = 2^253 - 5
    e[31] = 0x1f;
    pow(&small(2), &e)
}

#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

const IDENTITY: Point = Point {
    x: ZERO,
    y: ONE,
    z: ONE,
    t: ZERO,
};

/// Complete addition on the twisted Edwards curve (a = -1), extended
/// coordinates (Hisil et al. 2008, "add-2008-hwcd-3").
fn padd(p: &Point, q: &Point, d2: &Fe) -> Point {
    let a = mul(&sub(&p.y, &p.x), &sub(&q.y, &q.x));
    let b = mul(&add(&p.y, &p.x), &add(&q.y, &q.x));
    let c = mul(&mul(&p.t, d2), &q.t);
    let dd = mul(&p.z, &add(&q.z, &q.z));
    let (e, f, g, h) = (sub(&b, &a), sub(&dd, &c), add(&dd, &c), add(&b, &a));
    Point {
        x: mul(&e, &f),
        y: mul(&g, &h),
        t: mul(&e, &h),
        z: mul(&f, &g),
    }
}

fn select(bit: u64, a: &Point, b: &Point) -> Point {
    // bit 1 -> a, 0 -> b, without a branch.
    let m = 0u64.wrapping_sub(bit);
    let s = |x: &Fe, y: &Fe| -> Fe { core::array::from_fn(|i| (x[i] & m) | (y[i] & !m)) };
    Point {
        x: s(&a.x, &b.x),
        y: s(&a.y, &b.y),
        z: s(&a.z, &b.z),
        t: s(&a.t, &b.t),
    }
}

fn scalar_mul(k: &[u8; 32], p: &Point) -> Point {
    let d2 = add(&d(), &d());
    let mut r = IDENTITY;
    for i in (0..256).rev() {
        r = padd(&r, &r, &d2);
        let q = padd(&r, p, &d2);
        r = select(((k[i / 8] >> (i % 8)) & 1) as u64, &q, &r);
    }
    r
}

fn compress(p: &Point) -> [u8; 32] {
    let zi = invert(&p.z);
    let x = mul(&p.x, &zi);
    let mut out = store(&mul(&p.y, &zi));
    out[31] |= is_neg(&x) << 7;
    out
}

fn decompress(b: &[u8; 32]) -> Option<Point> {
    let sign = b[31] >> 7;
    let mut yb = *b;
    yb[31] &= 0x7f;
    let y = load(&yb);
    if store(&y) != yb {
        return None; // y >= p: not canonical
    }
    let y2 = sq(&y);
    let u = sub(&y2, &ONE);
    let v = add(&mul(&d(), &y2), &ONE);
    let v3 = mul(&sq(&v), &v);
    let v7 = mul(&sq(&v3), &v);
    // (p-5)/8 = 2^252 - 3
    let mut e = [0xffu8; 32];
    e[0] = 0xfd;
    e[31] = 0x0f;
    let mut x = mul(&mul(&u, &v3), &pow(&mul(&u, &v7), &e));
    let vx2 = mul(&v, &sq(&x));
    if eq(&vx2, &u) {
    } else if eq(&vx2, &neg(&u)) {
        x = mul(&x, &sqrt_m1());
    } else {
        return None;
    }
    if eq(&x, &ZERO) && sign == 1 {
        return None;
    }
    if is_neg(&x) != sign {
        x = neg(&x);
    }
    Some(Point {
        x,
        y,
        z: ONE,
        t: mul(&x, &y),
    })
}

fn base() -> Point {
    let mut b = [0x66u8; 32];
    b[0] = 0x58;
    decompress(&b).unwrap()
}

/// L = 2^252 + 27742317777372353535851937790883648493, little-endian.
const L: [u64; 4] = [
    0x5812631a5cf5d3ed,
    0x14def9dea2f79cd6,
    0,
    0x1000000000000000,
];

/// Any little-endian number mod L.
fn mod_l(n: &[u8]) -> [u8; 32] {
    let mut r = [0u64; 5];
    for i in (0..n.len() * 8).rev() {
        // r = 2r + bit
        let mut c = ((n[i / 8] >> (i % 8)) & 1) as u64;
        for w in r.iter_mut() {
            let nc = *w >> 63;
            *w = (*w << 1) | c;
            c = nc;
        }
        // if r >= L: r -= L
        let mut t = [0u64; 5];
        let mut borrow = 0u64;
        for j in 0..5 {
            let l = if j < 4 { L[j] } else { 0 };
            let (a, b1) = r[j].overflowing_sub(l);
            let (a, b2) = a.overflowing_sub(borrow);
            t[j] = a;
            borrow = (b1 | b2) as u64;
        }
        let m = 0u64.wrapping_sub(1 - borrow); // keep t when no borrow
        for j in 0..5 {
            r[j] = (t[j] & m) | (r[j] & !m);
        }
    }
    let mut out = [0u8; 32];
    for j in 0..4 {
        out[j * 8..j * 8 + 8].copy_from_slice(&r[j].to_le_bytes());
    }
    out
}

/// a*b + c, as 64 little-endian bytes.
fn mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 64] {
    let w = |x: &[u8; 32], i: usize| u64::from_le_bytes(x[i * 8..i * 8 + 8].try_into().unwrap());
    let mut r = [0u64; 8];
    for (i, ri) in r.iter_mut().take(4).enumerate() {
        *ri = w(c, i);
    }
    for i in 0..4 {
        let mut carry: u128 = 0;
        for j in 0..4 {
            let v = r[i + j] as u128 + w(a, i) as u128 * w(b, j) as u128 + carry;
            r[i + j] = v as u64;
            carry = v >> 64;
        }
        let mut k = i + 4;
        while carry != 0 && k < 8 {
            let v = r[k] as u128 + carry;
            r[k] = v as u64;
            carry = v >> 64;
            k += 1;
        }
    }
    let mut out = [0u8; 64];
    for i in 0..8 {
        out[i * 8..i * 8 + 8].copy_from_slice(&r[i].to_le_bytes());
    }
    out
}

fn sha512(parts: &[&[u8]]) -> Vec<u8> {
    let mut h = Sha512::new();
    for p in parts {
        h.update(p);
    }
    h.finish()
}

fn expand(seed: &[u8; 32]) -> ([u8; 32], Vec<u8>) {
    let h = sha512(&[seed]);
    let mut a: [u8; 32] = h[..32].try_into().unwrap();
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    (a, h[32..].to_vec())
}

/// The public key for a 32-byte secret seed.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    compress(&scalar_mul(&expand(seed).0, &base()))
}

/// Sign `msg` with a 32-byte secret seed.
pub fn sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    let (a, prefix) = expand(seed);
    let pubk = compress(&scalar_mul(&a, &base()));
    let r = mod_l(&sha512(&[&prefix, msg]));
    let rb = compress(&scalar_mul(&r, &base()));
    let k = mod_l(&sha512(&[&rb, &pubk, msg]));
    let s = mod_l(&mul_add(&k, &a, &r));
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&rb);
    sig[32..].copy_from_slice(&s);
    sig
}

/// Whether `sig` is a valid signature of `msg` by `public`.
pub fn verify(public: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    let s: [u8; 32] = sig[32..].try_into().unwrap();
    if mod_l(&s) != s {
        return false; // S >= L: malleable, refused (RFC 8032 5.1.7)
    }
    let Some(a) = decompress(public) else {
        return false;
    };
    let rb: [u8; 32] = sig[..32].try_into().unwrap();
    let k = mod_l(&sha512(&[&rb, public, msg]));
    let minus_a = Point {
        x: neg(&a.x),
        y: a.y,
        z: a.z,
        t: neg(&a.t),
    };
    let d2 = add(&d(), &d());
    let p = padd(&scalar_mul(&s, &base()), &scalar_mul(&k, &minus_a), &d2);
    compress(&p) == rb
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
    #[test]
    fn rfc8032_test1() {
        let seed: [u8; 32] =
            hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
                .try_into()
                .unwrap();
        let pk = public_key(&seed);
        assert_eq!(
            pk.to_vec(),
            hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        );
        let sig = sign(&seed, b"");
        assert_eq!(
            sig.to_vec(),
            hex(
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
            )
        );
        assert!(verify(&pk, b"", &sig));
    }
    #[test]
    fn tampering_refused() {
        let seed = [7u8; 32];
        let pk = public_key(&seed);
        let msg = b"org.example.calculator 1.0";
        let sig = sign(&seed, msg);
        assert!(verify(&pk, msg, &sig));
        assert!(!verify(&pk, b"org.example.calculator 1.1", &sig));
        for i in [0, 31, 32, 63] {
            let mut bad = sig;
            bad[i] ^= 1;
            assert!(!verify(&pk, msg, &bad));
        }
        let other = public_key(&[8u8; 32]);
        assert!(!verify(&other, msg, &sig));
    }
}
