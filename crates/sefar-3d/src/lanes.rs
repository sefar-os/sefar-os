// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sixteen 32-bit numbers at a time, one for each vertex or pixel.
//!
//! Sefar's native programs are built without floating-point registers, so
//! that `a + b` on two `f32` is a call into a library. These functions use
//! the processor's vector instructions directly. On other processors (the
//! tests run on ARM as well) plain Rust does the same: every operation here
//! is exact in IEEE 754, so the results are the same to the last bit.

pub const N: usize = 16;
pub type Lanes = [u32; N];

pub fn splat(v: f32) -> Lanes {
    [v.to_bits(); N]
}

macro_rules! two {
    ($name:ident, $instruction:literal, $plain:expr) => {
        pub fn $name(a: &Lanes, b: &Lanes) -> Lanes {
            #[cfg(target_arch = "x86_64")]
            {
                let mut to = [0; N];
                // SAFETY: SSE2 is part of x86-64; the four steps read and
                // write 64 bytes each, the size of `Lanes`; the kernel
                // keeps these registers for every thread.
                unsafe {
                    core::arch::asm!(
                        "movups xmm0, [{a}]",
                        "movups xmm1, [{b}]",
                        concat!($instruction, " xmm0, xmm1"),
                        "movups [{to}], xmm0",
                        "movups xmm0, [{a} + 16]",
                        "movups xmm1, [{b} + 16]",
                        concat!($instruction, " xmm0, xmm1"),
                        "movups [{to} + 16], xmm0",
                        "movups xmm0, [{a} + 32]",
                        "movups xmm1, [{b} + 32]",
                        concat!($instruction, " xmm0, xmm1"),
                        "movups [{to} + 32], xmm0",
                        "movups xmm0, [{a} + 48]",
                        "movups xmm1, [{b} + 48]",
                        concat!($instruction, " xmm0, xmm1"),
                        "movups [{to} + 48], xmm0",
                        a = in(reg) a.as_ptr(),
                        b = in(reg) b.as_ptr(),
                        to = in(reg) to.as_mut_ptr(),
                        out("xmm0") _,
                        out("xmm1") _,
                        options(nostack, preserves_flags),
                    );
                }
                to
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let f: fn(f32, f32) -> u32 = $plain;
                core::array::from_fn(|i| f(f32::from_bits(a[i]), f32::from_bits(b[i])))
            }
        }
    };
}
macro_rules! one {
    ($name:ident, $instruction:literal, $plain:expr) => {
        pub fn $name(a: &Lanes) -> Lanes {
            #[cfg(target_arch = "x86_64")]
            {
                let (mut to, a) = ([0; N], Aligned(*a));
                // SAFETY: as above.
                unsafe {
                    core::arch::asm!(
                        concat!($instruction, " xmm0, [{a}]"),
                        "movups [{to}], xmm0",
                        concat!($instruction, " xmm0, [{a} + 16]"),
                        "movups [{to} + 16], xmm0",
                        concat!($instruction, " xmm0, [{a} + 32]"),
                        "movups [{to} + 32], xmm0",
                        concat!($instruction, " xmm0, [{a} + 48]"),
                        "movups [{to} + 48], xmm0",
                        a = in(reg) a.0.as_ptr(),
                        to = in(reg) to.as_mut_ptr(),
                        out("xmm0") _,
                        options(nostack, preserves_flags),
                    );
                }
                to
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let f: fn(u32) -> u32 = $plain;
                core::array::from_fn(|i| f(a[i]))
            }
        }
    };
}
/// These instructions want their memory aligned.
#[cfg(target_arch = "x86_64")]
#[repr(align(16))]
struct Aligned(Lanes);

const fn mask(b: bool) -> u32 {
    if b { u32::MAX } else { 0 }
}

two!(add, "addps", |a, b| (a + b).to_bits());
two!(sub, "subps", |a, b| (a - b).to_bits());
two!(mul, "mulps", |a, b| (a * b).to_bits());
two!(div, "divps", |a, b| (a / b).to_bits());
// All bits set where true. Comparisons with a NaN are false.
two!(eq, "cmpeqps", |a, b| mask(a == b));
two!(lt, "cmpltps", |a, b| mask(a < b));
two!(le, "cmpleps", |a, b| mask(a <= b));
one!(sqrt, "sqrtps", |a| root(f32::from_bits(a)).to_bits());
// Towards zero; 0x8000_0000 for what does not fit.
one!(to_int, "cvttps2dq", |a| {
    let v = f32::from_bits(a);
    if (-2147483648.0..2147483648.0).contains(&v) {
        v as i32 as u32
    } else {
        1 << 31
    }
});
one!(from_int, "cvtdq2ps", |a| (a as i32 as f32).to_bits());

/// The square root without the standard library: exact, as IEEE 754 asks,
/// by the schoolbook method on the bits.
#[cfg(not(target_arch = "x86_64"))]
fn root(v: f32) -> f32 {
    if v == 0.0 || v.is_nan() || v == f32::INFINITY {
        return v;
    }
    if v < 0.0 {
        return f32::NAN;
    }
    let bits = v.to_bits();
    let (mut e, mut m) = ((bits >> 23) as i32 - 127, u64::from(bits & 0x7f_ffff));
    if e == -127 {
        e = -126;
        while m >> 23 == 0 {
            m <<= 1;
            e -= 1;
        }
    } else {
        m |= 1 << 23;
    }
    if e & 1 != 0 {
        m <<= 1;
        e -= 1;
    }
    // m * 2^(e - 23): the root of m << 25 has 24 or 25 bits, one of them
    // for rounding; it never lies exactly in the middle.
    let n = m << 25;
    let mut r = 0u64;
    for bit in (0..26).rev() {
        let t = r | 1 << bit;
        if t * t <= n {
            r = t;
        }
    }
    let r = (r + 1) >> 1;
    let up = (r >> 24) as i32;
    f32::from_bits((((e / 2 + 127 + up) as u32) << 23) | ((r >> up) as u32 & 0x7f_ffff))
}

pub fn select(mask: &Lanes, a: &Lanes, b: &Lanes) -> Lanes {
    core::array::from_fn(|i| a[i] & mask[i] | b[i] & !mask[i])
}
pub fn min(a: &Lanes, b: &Lanes) -> Lanes {
    select(&lt(b, a), b, a)
}
pub fn max(a: &Lanes, b: &Lanes) -> Lanes {
    select(&lt(a, b), b, a)
}
pub fn not(a: &Lanes) -> Lanes {
    a.map(|v| !v)
}
fn abs(a: &Lanes) -> Lanes {
    a.map(|v| v & 0x7fff_ffff)
}
fn neg(a: &Lanes) -> Lanes {
    a.map(|v| v ^ 1 << 31)
}

pub fn trunc(x: &Lanes) -> Lanes {
    // Numbers this large have no fraction.
    let small = lt(&abs(x), &splat(8388608.0));
    let t = from_int(&to_int(x));
    let signed = core::array::from_fn(|i| t[i] | x[i] & 1 << 31);
    select(&small, &signed, x)
}
pub fn floor(x: &Lanes) -> Lanes {
    let t = trunc(x);
    select(&lt(x, &t), &sub(&t, &splat(1.0)), &t)
}
pub fn ceil(x: &Lanes) -> Lanes {
    neg(&floor(&neg(x)))
}
/// To the nearest; in the middle to the even one.
pub fn round(x: &Lanes) -> Lanes {
    let magic = splat(8388608.0);
    let r = sub(&add(&abs(x), &magic), &magic);
    let signed = core::array::from_fn(|i| r[i] | x[i] & 1 << 31);
    select(&lt(&abs(x), &magic), &signed, x)
}
pub fn from_uint(a: &Lanes) -> Lanes {
    let high = from_int(&a.map(|v| v >> 16));
    let low = from_int(&a.map(|v| v & 0xffff));
    add(&mul(&high, &splat(65536.0)), &low)
}
pub fn to_uint(a: &Lanes) -> Lanes {
    let half = splat(2147483648.0);
    let high = le(&half, a);
    let upper = to_int(&sub(a, &half)).map(|v| v ^ 1 << 31);
    let r = select(&high, &upper, &to_int(a));
    select(&lt(a, &splat(0.0)), &[0; N], &r)
}

/// c[0] + x * (c[1] + x * (c[2] + ...))
fn series(x: &Lanes, c: &[f32]) -> Lanes {
    let (last, rest) = c.split_last().unwrap();
    rest.iter()
        .rev()
        .fold(splat(*last), |sum, &c| add(&splat(c), &mul(x, &sum)))
}

pub fn sin(x: &Lanes) -> Lanes {
    wave(x, 0)
}
pub fn cos(x: &Lanes) -> Lanes {
    wave(x, 1)
}
/// Sine of x + `quarters` quarter turns: x is brought into an eighth of a
/// turn around zero, where short series are exact enough.
fn wave(x: &Lanes, quarters: u32) -> Lanes {
    let q = round(&mul(x, &splat(core::f32::consts::FRAC_2_PI)));
    // A quarter turn in three parts, so that little is lost.
    let part = |r: Lanes, c: f32| sub(&r, &mul(&q, &splat(c)));
    let r = part(part(part(*x, 1.5703125), 4.837_513e-4), 7.549_79e-8);
    let s = mul(&r, &r);
    let sine = series(&s, &[1.0, -1.0 / 6.0, 1.0 / 120.0, -1.0 / 5040.0]);
    let sine = mul(&r, &sine);
    let cosine = series(&s, &[1.0, -0.5, 1.0 / 24.0, -1.0 / 720.0, 1.0 / 40320.0]);
    let n = to_int(&q).map(|v| v.wrapping_add(quarters));
    let v = select(&n.map(|v| mask(v & 1 == 1)), &cosine, &sine);
    core::array::from_fn(|i| v[i] ^ (n[i] & 2) << 30)
}

pub fn exp2(x: &Lanes) -> Lanes {
    let x = max(&min(x, &splat(129.0)), &splat(-151.0));
    let whole = round(&x);
    let y = mul(&sub(&x, &whole), &splat(core::f32::consts::LN_2));
    let c = [
        1.0,
        1.0,
        0.5,
        1.0 / 6.0,
        1.0 / 24.0,
        1.0 / 120.0,
        1.0 / 720.0,
    ];
    // In two steps: the ends of the range need powers that do not fit one.
    let n = to_int(&whole).map(|v| v as i32);
    let power = |v: i32| ((v + 127) as u32) << 23;
    let (a, b) = (n.map(|v| power(v / 2)), n.map(|v| power(v - v / 2)));
    mul(&mul(&series(&y, &c), &a), &b)
}

pub fn log2(x: &Lanes) -> Lanes {
    // x = m * 2^e with m between 0.707 and 1.414.
    let tiny = lt(x, &splat(f32::MIN_POSITIVE));
    let v = select(&tiny, &mul(x, &splat(8388608.0)), x);
    let e = v.map(|v| (v.wrapping_sub(0x3f35_04f3) as i32 >> 23) as u32);
    let m: Lanes = core::array::from_fn(|i| v[i].wrapping_sub(e[i] << 23));
    let e = sub(&from_int(&e), &select(&tiny, &splat(23.0), &[0; N]));
    let one = splat(1.0);
    let s = div(&sub(&m, &one), &add(&m, &one));
    let c = [1.0, 1.0 / 3.0, 1.0 / 5.0, 1.0 / 7.0, 1.0 / 9.0];
    let l = mul(&s, &series(&mul(&s, &s), &c));
    let r = add(&e, &mul(&l, &splat(2.0 * core::f32::consts::LOG2_E)));
    let r = select(&lt(x, &splat(f32::INFINITY)), &r, x);
    let r = select(&eq(x, &[0; N]), &splat(f32::NEG_INFINITY), &r);
    select(&lt(x, &[0; N]), &splat(f32::NAN), &r)
}

/// The angle whose tangent is y / x, in all four quarters.
pub fn atan2(y: &Lanes, x: &Lanes) -> Lanes {
    use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let (ay, ax) = (abs(y), abs(x));
    let steep = lt(&ax, &ay);
    let (low, high) = (min(&ay, &ax), max(&ay, &ax));
    let t = div(&low, &high);
    let t = select(&eq(&high, &[0; N]), &[0; N], &t);
    // Around an eighth of a turn, from there.
    let one = splat(1.0);
    let far = lt(&splat(0.414_213_57), &t);
    let t = select(&far, &div(&sub(&t, &one), &add(&t, &one)), &t);
    let c = [
        1.0,
        -1.0 / 3.0,
        1.0 / 5.0,
        -1.0 / 7.0,
        1.0 / 9.0,
        -1.0 / 11.0,
        1.0 / 13.0,
    ];
    let r = mul(&t, &series(&mul(&t, &t), &c));
    let r = add(&r, &select(&far, &splat(FRAC_PI_4), &[0; N]));
    let r = select(&steep, &sub(&splat(FRAC_PI_2), &r), &r);
    let r = select(&x.map(|v| mask(v >> 31 == 1)), &sub(&splat(PI), &r), &r);
    core::array::from_fn(|i| r[i] | y[i] & 1 << 31)
}
