// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Modular arithmetic on big numbers (Montgomery form), enough to *verify*
//! RSA and ECDSA signatures. Everything it handles is public (keys,
//! signatures, hashes), so it does not try to run in constant time.

use alloc::vec;
use alloc::vec::Vec;

/// A number as 32-bit limbs, least significant first, of a fixed length.
pub type Limbs = Vec<u32>;

/// Big-endian bytes to `k` limbs; None if the value does not fit.
pub fn from_be(bytes: &[u8], k: usize) -> Option<Limbs> {
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    let bytes = &bytes[start..];
    if bytes.len() > 4 * k {
        return None;
    }
    let mut out = vec![0u32; k];
    for (i, &b) in bytes.iter().rev().enumerate() {
        out[i / 4] |= (b as u32) << (8 * (i % 4));
    }
    Some(out)
}

/// Limbs to `len` big-endian bytes (the value must fit).
pub fn to_be(a: &[u32], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for i in 0..len {
        let limb = a.get(i / 4).copied().unwrap_or(0);
        out[len - 1 - i] = (limb >> (8 * (i % 4))) as u8;
    }
    out
}

pub fn is_zero(a: &[u32]) -> bool {
    a.iter().all(|&x| x == 0)
}

/// a >= b (same length).
pub fn ge(a: &[u32], b: &[u32]) -> bool {
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

/// a -= b, returning the borrow.
pub fn sub_assign(a: &mut [u32], b: &[u32]) -> bool {
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let d = a[i] as i64 - b[i] as i64 - borrow;
        a[i] = d as u32;
        borrow = (d < 0) as i64;
    }
    borrow != 0
}

/// a += b, returning the carry.
pub fn add_assign(a: &mut [u32], b: &[u32]) -> bool {
    let mut carry = 0u64;
    for i in 0..a.len() {
        let s = a[i] as u64 + b[i] as u64 + carry;
        a[i] = s as u32;
        carry = s >> 32;
    }
    carry != 0
}

/// Arithmetic modulo an odd number `m`, on values in Montgomery form.
#[derive(Clone)]
pub struct Mont {
    pub m: Limbs,
    k: usize,
    minv: u32,
    r2: Limbs,
    /// 1 in Montgomery form.
    pub one: Limbs,
}

impl Mont {
    /// The modulus as big-endian bytes; None if it is even or zero.
    pub fn new(m_be: &[u8]) -> Option<Mont> {
        let k = m_be.len().div_ceil(4);
        let m = from_be(m_be, k)?;
        if m[0] & 1 == 0 || k == 0 {
            return None;
        }
        // -m^-1 mod 2^32 by Newton's iteration.
        let mut x: u32 = 1;
        for _ in 0..5 {
            x = x.wrapping_mul(2u32.wrapping_sub(m[0].wrapping_mul(x)));
        }
        // R^2 mod m, R = 2^(32k): double 1 that many times, reducing.
        let mut r = vec![0u32; k];
        r[0] = 1;
        let reduce = |r: &mut Limbs| {
            if ge(r, &m) {
                sub_assign(r, &m);
            }
        };
        reduce(&mut r);
        for _ in 0..64 * k {
            let top = r[k - 1] >> 31;
            let r0 = r.clone();
            let c = add_assign(&mut r, &r0);
            if c || top != 0 || ge(&r, &m) {
                sub_assign(&mut r, &m);
            }
        }
        let mut mo = Mont {
            m,
            k,
            minv: x.wrapping_neg(),
            r2: r,
            one: Vec::new(),
        };
        let mut one = vec![0u32; k];
        one[0] = 1;
        mo.one = mo.to(&one);
        Some(mo)
    }

    pub fn limbs(&self) -> usize {
        self.k
    }

    /// a * b / R mod m (CIOS).
    pub fn mul(&self, a: &[u32], b: &[u32]) -> Limbs {
        let k = self.k;
        let mut t = vec![0u32; k + 2];
        for &bi in b.iter().take(k) {
            let mut c = 0u64;
            for j in 0..k {
                let s = t[j] as u64 + a[j] as u64 * bi as u64 + c;
                t[j] = s as u32;
                c = s >> 32;
            }
            let s = t[k] as u64 + c;
            t[k] = s as u32;
            t[k + 1] = (s >> 32) as u32;
            let q = t[0].wrapping_mul(self.minv) as u64;
            let s = t[0] as u64 + q * self.m[0] as u64;
            let mut c = s >> 32;
            for j in 1..k {
                let s = t[j] as u64 + q * self.m[j] as u64 + c;
                t[j - 1] = s as u32;
                c = s >> 32;
            }
            let s = t[k] as u64 + c;
            t[k - 1] = s as u32;
            t[k] = t[k + 1] + (s >> 32) as u32;
            t[k + 1] = 0;
        }
        let over = t[k] != 0;
        t.truncate(k);
        if over || ge(&t, &self.m) {
            sub_assign(&mut t, &self.m);
        }
        t
    }

    /// Into Montgomery form (a < m).
    pub fn to(&self, a: &[u32]) -> Limbs {
        self.mul(a, &self.r2)
    }

    /// Out of Montgomery form.
    pub fn from(&self, a: &[u32]) -> Limbs {
        let mut one = vec![0u32; self.k];
        one[0] = 1;
        self.mul(a, &one)
    }

    pub fn add(&self, a: &[u32], b: &[u32]) -> Limbs {
        let mut r = a.to_vec();
        if add_assign(&mut r, b) || ge(&r, &self.m) {
            sub_assign(&mut r, &self.m);
        }
        r
    }

    pub fn sub(&self, a: &[u32], b: &[u32]) -> Limbs {
        let mut r = a.to_vec();
        if sub_assign(&mut r, b) {
            add_assign(&mut r, &self.m);
        }
        r
    }

    /// a^e (a in Montgomery form, e big-endian bytes), in Montgomery form.
    pub fn pow(&self, a: &[u32], e: &[u8]) -> Limbs {
        let mut r = self.one.clone();
        for &byte in e {
            for bit in (0..8).rev() {
                r = self.mul(&r, &r);
                if byte >> bit & 1 == 1 {
                    r = self.mul(&r, a);
                }
            }
        }
        r
    }

    /// a^-1 for a prime modulus (Fermat), in Montgomery form.
    pub fn inv(&self, a: &[u32]) -> Limbs {
        let mut e = self.m.clone();
        let two = {
            let mut t = vec![0u32; self.k];
            t[0] = 2;
            t
        };
        sub_assign(&mut e, &two);
        self.pow(a, &to_be(&e, 4 * self.k))
    }

    /// Big-endian bytes (any length) into a value < m, if it is < m.
    pub fn parse(&self, be: &[u8]) -> Option<Limbs> {
        let v = from_be(be, self.k)?;
        if ge(&v, &self.m) { None } else { Some(v) }
    }
}
