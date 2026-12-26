// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! X25519 key exchange (RFC 7748): the Montgomery ladder on Curve25519,
//! in constant time (no branches or table lookups on secret data).
//!
//! Field elements are five 51-bit limbs modulo p = 2^255 - 19.

pub(crate) type Fe = [u64; 5];
const MASK: u64 = (1 << 51) - 1;

pub(crate) fn load(b: &[u8; 32]) -> Fe {
    let w = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    [
        w(0) & MASK,
        (w(6) >> 3) & MASK,
        (w(12) >> 6) & MASK,
        (w(19) >> 1) & MASK,
        (w(24) >> 12) & MASK, // bit 255 dropped
    ]
}

pub(crate) fn carry(mut f: [u128; 5]) -> Fe {
    for i in 0..4 {
        f[i + 1] += f[i] >> 51;
        f[i] &= MASK as u128;
    }
    let c = f[4] >> 51;
    f[4] &= MASK as u128;
    f[0] += c * 19;
    let c = f[0] >> 51;
    f[0] &= MASK as u128;
    f[1] += c;
    [
        f[0] as u64,
        f[1] as u64,
        f[2] as u64,
        f[3] as u64,
        f[4] as u64,
    ]
}

pub(crate) fn add(a: &Fe, b: &Fe) -> Fe {
    carry(core::array::from_fn(|i| (a[i] + b[i]) as u128))
}

/// a - b, adding 4p first so no limb goes negative.
pub(crate) fn sub(a: &Fe, b: &Fe) -> Fe {
    const P4: Fe = [4 * ((1 << 51) - 19), 4 * MASK, 4 * MASK, 4 * MASK, 4 * MASK];
    carry(core::array::from_fn(|i| (a[i] + P4[i] - b[i]) as u128))
}

pub(crate) fn mul(a: &Fe, b: &Fe) -> Fe {
    let m = |x: u64, y: u64| x as u128 * y as u128;
    let b19: [u64; 5] = core::array::from_fn(|i| b[i] * 19);
    carry([
        m(a[0], b[0]) + m(a[1], b19[4]) + m(a[2], b19[3]) + m(a[3], b19[2]) + m(a[4], b19[1]),
        m(a[0], b[1]) + m(a[1], b[0]) + m(a[2], b19[4]) + m(a[3], b19[3]) + m(a[4], b19[2]),
        m(a[0], b[2]) + m(a[1], b[1]) + m(a[2], b[0]) + m(a[3], b19[4]) + m(a[4], b19[3]),
        m(a[0], b[3]) + m(a[1], b[2]) + m(a[2], b[1]) + m(a[3], b[0]) + m(a[4], b19[4]),
        m(a[0], b[4]) + m(a[1], b[3]) + m(a[2], b[2]) + m(a[3], b[1]) + m(a[4], b[0]),
    ])
}

fn mul_small(a: &Fe, k: u64) -> Fe {
    carry(core::array::from_fn(|i| a[i] as u128 * k as u128))
}

pub(crate) fn sq(a: &Fe) -> Fe {
    mul(a, a)
}

/// a^(p-2) = 1/a (Fermat), by the usual addition chain.
pub(crate) fn invert(z: &Fe) -> Fe {
    let sqn = |x: &Fe, n: usize| {
        let mut y = *x;
        for _ in 0..n {
            y = sq(&y);
        }
        y
    };
    let z2 = sq(z);
    let z9 = mul(&sqn(&z2, 2), z);
    let z11 = mul(&z9, &z2);
    let z2_5_0 = mul(&sq(&z11), &z9);
    let z2_10_0 = mul(&sqn(&z2_5_0, 5), &z2_5_0);
    let z2_20_0 = mul(&sqn(&z2_10_0, 10), &z2_10_0);
    let z2_40_0 = mul(&sqn(&z2_20_0, 20), &z2_20_0);
    let z2_50_0 = mul(&sqn(&z2_40_0, 10), &z2_10_0);
    let z2_100_0 = mul(&sqn(&z2_50_0, 50), &z2_50_0);
    let z2_200_0 = mul(&sqn(&z2_100_0, 100), &z2_100_0);
    let z2_250_0 = mul(&sqn(&z2_200_0, 50), &z2_50_0);
    mul(&sqn(&z2_250_0, 5), &z11)
}

/// The canonical 32-byte encoding (fully reduced).
pub(crate) fn store(a: &Fe) -> [u8; 32] {
    let mut t = carry(a.map(|x| x as u128));
    // Subtract p if t >= p: add 19, see whether bit 255 is set.
    let mut q = (t[0] + 19) >> 51;
    q = (t[1] + q) >> 51;
    q = (t[2] + q) >> 51;
    q = (t[3] + q) >> 51;
    q = (t[4] + q) >> 51;
    t[0] += 19 * q;
    for i in 0..4 {
        t[i + 1] += t[i] >> 51;
        t[i] &= MASK;
    }
    t[4] &= MASK;
    let mut out = [0u8; 32];
    let bits = [t[0], t[1], t[2], t[3], t[4]];
    let mut acc: u128 = 0;
    let mut n = 0;
    let mut o = 0;
    for limb in bits {
        acc |= (limb as u128) << n;
        n += 51;
        while n >= 8 && o < 32 {
            out[o] = acc as u8;
            acc >>= 8;
            n -= 8;
            o += 1;
        }
    }
    if o < 32 {
        out[o] = acc as u8;
    }
    out
}

/// Swap `a` and `b` if `swap` is 1, without a branch.
fn cswap(swap: u64, a: &mut Fe, b: &mut Fe) {
    let m = 0u64.wrapping_sub(swap);
    for i in 0..5 {
        let t = m & (a[i] ^ b[i]);
        a[i] ^= t;
        b[i] ^= t;
    }
}

/// X25519(scalar, u): the shared secret (or, with u = 9, the public key).
pub fn x25519(scalar: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = load(u);
    let mut x2: Fe = [1, 0, 0, 0, 0];
    let mut z2: Fe = [0; 5];
    let mut x3 = x1;
    let mut z3: Fe = [1, 0, 0, 0, 0];
    let mut swap = 0u64;
    for t in (0..255).rev() {
        let kt = ((k[t / 8] >> (t % 8)) & 1) as u64;
        swap ^= kt;
        cswap(swap, &mut x2, &mut x3);
        cswap(swap, &mut z2, &mut z3);
        swap = kt;
        let a = add(&x2, &z2);
        let aa = sq(&a);
        let b = sub(&x2, &z2);
        let bb = sq(&b);
        let e = sub(&aa, &bb);
        let c = add(&x3, &z3);
        let d = sub(&x3, &z3);
        let da = mul(&d, &a);
        let cb = mul(&c, &b);
        x3 = sq(&add(&da, &cb));
        z3 = mul(&x1, &sq(&sub(&da, &cb)));
        x2 = mul(&aa, &bb);
        z2 = mul(&e, &add(&aa, &mul_small(&e, 121665)));
    }
    cswap(swap, &mut x2, &mut x3);
    cswap(swap, &mut z2, &mut z3);
    store(&mul(&x2, &invert(&z2)))
}

/// The public key for a private scalar.
pub fn public_key(scalar: &[u8; 32]) -> [u8; 32] {
    let mut nine = [0u8; 32];
    nine[0] = 9;
    x25519(scalar, &nine)
}
