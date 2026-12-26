// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! ECDSA signature verification on P-256 and P-384 (FIPS 186-4, SEC 1).

use crate::bignum::{Limbs, Mont, from_be, ge, is_zero, sub_assign, to_be};
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Curve {
    P256,
    P384,
}

fn h(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

struct Params {
    p: Mont,
    n: Mont,
    b: Limbs,
    g: (Limbs, Limbs),
    len: usize,
}

impl Curve {
    pub fn size(self) -> usize {
        match self {
            Curve::P256 => 32,
            Curve::P384 => 48,
        }
    }

    fn params(self) -> Params {
        let (p, n, b, gx, gy) = match self {
            Curve::P256 => (
                "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
                "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
                "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
                "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
                "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
            ),
            Curve::P384 => (
                "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
                "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
                "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
                "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
                "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
            ),
        };
        let pm = Mont::new(&h(p)).unwrap();
        let nm = Mont::new(&h(n)).unwrap();
        let k = pm.limbs();
        let f = |s: &str| pm.to(&from_be(&h(s), k).unwrap());
        Params {
            b: f(b),
            g: (f(gx), f(gy)),
            p: pm,
            n: nm,
            len: self.size(),
        }
    }
}

/// A point in Jacobian coordinates (Montgomery form); z = 0 is infinity.
#[derive(Clone)]
struct Pt {
    x: Limbs,
    y: Limbs,
    z: Limbs,
}

impl Params {
    fn three(&self, a: &[u32]) -> Limbs {
        let f = &self.p;
        f.add(&f.add(a, a), a)
    }

    fn on_curve(&self, x: &[u32], y: &[u32]) -> bool {
        // y^2 = x^3 - 3x + b
        let f = &self.p;
        let lhs = f.mul(y, y);
        let x3 = f.mul(&f.mul(x, x), x);
        let rhs = f.add(&f.sub(&x3, &self.three(x)), &self.b);
        lhs == rhs
    }

    fn double(&self, a: &Pt) -> Pt {
        let f = &self.p;
        if is_zero(&a.z) || is_zero(&a.y) {
            return Pt {
                x: f.one.clone(),
                y: f.one.clone(),
                z: alloc::vec![0; f.limbs()],
            };
        }
        // dbl-2001-b (a = -3)
        let delta = f.mul(&a.z, &a.z);
        let gamma = f.mul(&a.y, &a.y);
        let beta = f.mul(&a.x, &gamma);
        let alpha = self.three(&f.mul(&f.sub(&a.x, &delta), &f.add(&a.x, &delta)));
        let beta4 = f.add(&f.add(&beta, &beta), &f.add(&beta, &beta));
        let x3 = f.sub(&f.mul(&alpha, &alpha), &f.add(&beta4, &beta4));
        let yz = f.add(&a.y, &a.z);
        let z3 = f.sub(&f.sub(&f.mul(&yz, &yz), &gamma), &delta);
        let g2 = f.mul(&gamma, &gamma);
        let g8 = {
            let t = f.add(&g2, &g2);
            let t = f.add(&t, &t);
            f.add(&t, &t)
        };
        let y3 = f.sub(&f.mul(&alpha, &f.sub(&beta4, &x3)), &g8);
        Pt {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    fn add(&self, a: &Pt, b: &Pt) -> Pt {
        let f = &self.p;
        if is_zero(&a.z) {
            return b.clone();
        }
        if is_zero(&b.z) {
            return a.clone();
        }
        let z1z1 = f.mul(&a.z, &a.z);
        let z2z2 = f.mul(&b.z, &b.z);
        let u1 = f.mul(&a.x, &z2z2);
        let u2 = f.mul(&b.x, &z1z1);
        let s1 = f.mul(&f.mul(&a.y, &b.z), &z2z2);
        let s2 = f.mul(&f.mul(&b.y, &a.z), &z1z1);
        let hh = f.sub(&u2, &u1);
        let r = f.sub(&s2, &s1);
        if is_zero(&hh) {
            if is_zero(&r) {
                return self.double(a);
            }
            return Pt {
                x: f.one.clone(),
                y: f.one.clone(),
                z: alloc::vec![0; f.limbs()],
            };
        }
        let h2 = f.mul(&hh, &hh);
        let h3 = f.mul(&h2, &hh);
        let u1h2 = f.mul(&u1, &h2);
        let x3 = f.sub(&f.sub(&f.mul(&r, &r), &h3), &f.add(&u1h2, &u1h2));
        let y3 = f.sub(&f.mul(&r, &f.sub(&u1h2, &x3)), &f.mul(&s1, &h3));
        let z3 = f.mul(&f.mul(&a.z, &b.z), &hh);
        Pt {
            x: x3,
            y: y3,
            z: z3,
        }
    }
}

/// Verify `sig` (DER `SEQUENCE { r INTEGER, s INTEGER }`) over the
/// message hash `digest` with the public point `point` (SEC 1
/// uncompressed: 04 || x || y).
pub fn verify(curve: Curve, point: &[u8], digest: &[u8], sig: &[u8]) -> bool {
    let Some((r, s)) = parse_sig(sig) else {
        return false;
    };
    verify_rs(curve, point, digest, r, s)
}

fn parse_sig(sig: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut d = crate::der::Der::new(sig);
    let mut seq = d.seq()?;
    d.end()?;
    let r = seq.uint()?;
    let s = seq.uint()?;
    seq.end()?;
    Some((r, s))
}

fn verify_rs(curve: Curve, point: &[u8], digest: &[u8], r: &[u8], s: &[u8]) -> bool {
    let c = curve.params();
    let (f, n) = (&c.p, &c.n);
    let k = f.limbs();
    if point.len() != 1 + 2 * c.len || point[0] != 4 {
        return false;
    }
    let (Some(qx), Some(qy)) = (f.parse(&point[1..1 + c.len]), f.parse(&point[1 + c.len..])) else {
        return false;
    };
    let (qx, qy) = (f.to(&qx), f.to(&qy));
    if !c.on_curve(&qx, &qy) {
        return false;
    }
    let (Some(r), Some(s)) = (n.parse(r), n.parse(s)) else {
        return false;
    };
    if is_zero(&r) || is_zero(&s) {
        return false;
    }
    // e = leftmost bits of the hash (n is a whole number of bytes here),
    // reduced once (e < 2n).
    let e_bytes = &digest[..digest.len().min(c.len)];
    let mut e = from_be(e_bytes, k).unwrap();
    if ge(&e, &n.m) {
        sub_assign(&mut e, &n.m);
    }
    let w = n.inv(&n.to(&s));
    let u1 = n.from(&n.mul(&n.to(&e), &w));
    let u2 = n.from(&n.mul(&n.to(&r), &w));
    // u1 G + u2 Q, both scalars together (Shamir's trick).
    let g = Pt {
        x: c.g.0.clone(),
        y: c.g.1.clone(),
        z: f.one.clone(),
    };
    let q = Pt {
        x: qx,
        y: qy,
        z: f.one.clone(),
    };
    let gq = c.add(&g, &q);
    let mut acc = Pt {
        x: f.one.clone(),
        y: f.one.clone(),
        z: alloc::vec![0; k],
    };
    let (b1, b2) = (to_be(&u1, 4 * k), to_be(&u2, 4 * k));
    for i in 0..8 * 4 * k {
        acc = c.double(&acc);
        let (x1, x2) = (b1[i / 8] >> (7 - i % 8) & 1, b2[i / 8] >> (7 - i % 8) & 1);
        match (x1, x2) {
            (1, 1) => acc = c.add(&acc, &gq),
            (1, 0) => acc = c.add(&acc, &g),
            (0, 1) => acc = c.add(&acc, &q),
            _ => {}
        }
    }
    if is_zero(&acc.z) {
        return false;
    }
    // x = X / Z^2, then compare x mod n with r.
    let zi = f.inv(&acc.z);
    let x = f.from(&f.mul(&acc.x, &f.mul(&zi, &zi)));
    let mut xv = x;
    if ge(&xv, &n.m) {
        sub_assign(&mut xv, &n.m);
    }
    xv == r
}

#[cfg(test)]
pub(crate) fn generator_on_curve(curve: Curve) -> bool {
    let c = curve.params();
    c.on_curve(&c.g.0, &c.g.1)
}
