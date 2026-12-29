// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The mathematics that Rust's `core` lacks. Powers, exponentials and
//! logarithms are worked out in pairs of numbers (about 31 digits), so that
//! what is shown (15 digits) is right to the last one.

/// `hi + lo`, `lo` below the last digit of `hi`.
#[derive(Clone, Copy)]
struct Two {
    hi: f64,
    lo: f64,
}

const LN2: Two = Two {
    hi: core::f64::consts::LN_2,
    lo: 2.319_046_813_846_299_6e-17,
};
const LN10: Two = Two {
    hi: core::f64::consts::LN_10,
    lo: -2.170_756_223_382_249_4e-16,
};
pub const PI: f64 = core::f64::consts::PI;
const HALF_PI: Two = Two {
    hi: core::f64::consts::FRAC_PI_2,
    lo: 6.123_233_995_736_766e-17,
};

fn sum(a: f64, b: f64) -> Two {
    let hi = a + b;
    let c = hi - a;
    Two {
        hi,
        lo: (a - (hi - c)) + (b - c),
    }
}

fn product(a: f64, b: f64) -> Two {
    let split = |v: f64| {
        let t = v * 134_217_729.0;
        let h = t - (t - v);
        (h, v - h)
    };
    let hi = a * b;
    let ((ah, al), (bh, bl)) = (split(a), split(b));
    Two {
        hi,
        lo: ((ah * bh - hi) + ah * bl + al * bh) + al * bl,
    }
}

impl Two {
    const ONE: Two = Two { hi: 1.0, lo: 0.0 };

    fn add(self, b: Two) -> Two {
        let s = sum(self.hi, b.hi);
        sum(s.hi, s.lo + self.lo + b.lo)
    }

    fn mul(self, b: Two) -> Two {
        let p = product(self.hi, b.hi);
        sum(p.hi, p.lo + self.hi * b.lo + self.lo * b.hi)
    }

    fn over(self, b: Two) -> Two {
        let q = self.hi / b.hi;
        let p = b.mul(Two { hi: q, lo: 0.0 });
        let r = self.add(Two {
            hi: -p.hi,
            lo: -p.lo,
        });
        sum(q, r.hi / b.hi)
    }
}

/// `x` times 2 to the `n`.
fn scale(mut x: f64, mut n: i32) -> f64 {
    while n > 1000 {
        x *= f64::from_bits(2023 << 52);
        n -= 1000;
    }
    while n < -1000 {
        x *= f64::from_bits(23 << 52);
        n += 1000;
    }
    x * f64::from_bits(((1023 + n) as u64) << 52)
}

pub fn trunc(x: f64) -> f64 {
    if x.abs() < 4_503_599_627_370_496.0 {
        (x as i64) as f64
    } else {
        x
    }
}

pub fn floor(x: f64) -> f64 {
    let t = trunc(x);
    if t > x { t - 1.0 } else { t }
}

pub fn ceil(x: f64) -> f64 {
    -floor(-x)
}

/// The rest of `a / b`, with the sign of `b` (`MOD`).
pub fn modulo(a: f64, b: f64) -> f64 {
    let q = a / b;
    if q.abs() >= 1e15 {
        return f64::NAN;
    }
    // 1 has ten times 0.1 in it, though it does not divide it exactly.
    let near = round(q, 0, Way::Near);
    let q = if same(q, near) { near } else { floor(q) };
    add(a, -(b * q))
}

/// The rest of `a / b` with the sign of `a`, exactly.
pub fn fmod(a: f64, b: f64) -> f64 {
    let (mut x, y) = (a.abs(), b.abs());
    if y == 0.0 || !x.is_finite() || !y.is_finite() {
        return if y.is_infinite() && x.is_finite() {
            a
        } else {
            f64::NAN
        };
    }
    while x >= y {
        // The largest y * 2^n not above x: taken away without rounding.
        let mut n = exponent(x) - exponent(y);
        if scale(y, n) > x {
            n -= 1;
        }
        x -= scale(y, n);
    }
    if a < 0.0 { -x } else { x }
}

fn exponent(x: f64) -> i32 {
    let e = ((x.to_bits() >> 52) & 0x7ff) as i32;
    if e == 0 {
        // Below the smallest normal number.
        return ((x * f64::from_bits(1077 << 52)).to_bits() >> 52) as i32 - 1077;
    }
    e - 1023
}

/// 10 to the `n`.
pub fn ten(n: i32) -> f64 {
    const EXACT: [f64; 23] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
        1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
    ];
    match n {
        0..=22 => EXACT[n as usize],
        -22..=-1 => 1.0 / EXACT[-n as usize],
        _ => power(10.0, f64::from(n)),
    }
}

/// How a number is brought to `digits` after the point.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// To the nearest, a half away from zero.
    Near,
    Up,
    Down,
}

/// `x` with `digits` digits after the point (before it, if negative). The
/// digits are those a person reads: 2.675 to two is 2.68, although the
/// nearest binary number is a little below it.
pub fn round(x: f64, digits: i32, way: Way) -> f64 {
    if x == 0.0 || !x.is_finite() || digits > 300 {
        return x;
    }
    if digits < -308 {
        return 0.0;
    }
    let a = x.abs();
    let by = ten(digits.abs());
    let v = if digits >= 0 { a * by } else { a / by };
    if !v.is_finite() || v >= 9_007_199_254_740_992.0 {
        return x;
    }
    let low = floor(v);
    let rest = v - low;
    // Within the last digit read, it is the digit read.
    let near = v * 4.5e-16;
    let up = match way {
        Way::Near => rest + near >= 0.5,
        Way::Up => rest > near,
        Way::Down => 1.0 - rest <= near,
    };
    let v = if up { low + 1.0 } else { low };
    let r = if digits >= 0 { v / by } else { v * by };
    if x < 0.0 { -r } else { r }
}

pub fn sqrt(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if x < 0.0 {
        return f64::NAN;
    }
    // m * 2^e with e even, the root of m found digit by digit.
    let (mut m, mut e) = {
        let b = x.to_bits();
        let e = ((b >> 52) & 0x7ff) as i32;
        let f = b & ((1 << 52) - 1);
        if e == 0 {
            (f, -1074)
        } else {
            (f | 1 << 52, e - 1075)
        }
    };
    while m < 1 << 52 {
        m <<= 1;
        e -= 1;
    }
    if e & 1 != 0 {
        m <<= 1;
        e -= 1;
    }
    let m = u128::from(m) << 56;
    let (mut root, mut bit) = (0u128, 1u128 << 55);
    while bit != 0 {
        let t = root | bit;
        if t * t <= m {
            root = t;
        }
        bit >>= 1;
    }
    // 55 digits, and whether anything is left: rounded once.
    let r = (root as u64) << 1 | u64::from(root * root != m);
    scale(r as f64, (e - 56) / 2 - 1)
}

fn exp_two(x: Two) -> Two {
    if x.hi > 710.0 {
        return Two {
            hi: f64::INFINITY,
            lo: 0.0,
        };
    }
    if x.hi < -746.0 {
        return Two { hi: 0.0, lo: 0.0 };
    }
    let n = round(x.hi / LN2.hi, 0, Way::Near);
    let r = x.add(LN2.mul(Two { hi: -n, lo: 0.0 }));
    // |r| < 0.35: 26 terms are below the last digit of the pair.
    let mut s = Two::ONE;
    for k in (1..=26).rev() {
        let k = Two {
            hi: f64::from(k),
            lo: 0.0,
        };
        s = Two::ONE.add(s.mul(r).over(k));
    }
    let n = n as i32;
    Two {
        hi: scale(s.hi, n),
        lo: if n > -900 { scale(s.lo, n) } else { 0.0 },
    }
}

fn ln_two(x: f64) -> Two {
    // Near enough with one number, then one step of Newton's with two.
    let e = exponent(x);
    let mut m = scale(x, -e);
    let mut e = f64::from(e);
    if m > core::f64::consts::SQRT_2 {
        m /= 2.0;
        e += 1.0;
    }
    let s = (m - 1.0) / (m + 1.0);
    let (q, mut t) = (s * s, 0.0);
    for k in (0..12).rev() {
        t = t * q + 1.0 / f64::from(2 * k + 1);
    }
    let y = 2.0 * s * t;
    let back = exp_two(Two { hi: -y, lo: 0.0 }).mul(Two { hi: m, lo: 0.0 });
    let step = back.add(Two { hi: -1.0, lo: 0.0 });
    let ln = sum(y, step.hi);
    let ln = ln.add(Two {
        hi: step.lo,
        lo: 0.0,
    });
    ln.add(LN2.mul(Two { hi: e, lo: 0.0 }))
}

pub fn exp(x: f64) -> f64 {
    exp_two(Two { hi: x, lo: 0.0 }).hi
}

pub fn ln(x: f64) -> f64 {
    if x <= 0.0 {
        return if x == 0.0 {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        };
    }
    if x == 1.0 || !x.is_finite() {
        return if x == 1.0 { 0.0 } else { x };
    }
    ln_two(x).hi
}

pub fn log10(x: f64) -> f64 {
    if x <= 0.0 || x == 1.0 || !x.is_finite() {
        return ln(x);
    }
    ln_two(x).over(LN10).hi
}

/// The logarithm of `x` for the base `b`.
pub fn log(x: f64, b: f64) -> f64 {
    if x <= 0.0 || b <= 0.0 || !x.is_finite() || !b.is_finite() || x == 1.0 || b == 1.0 {
        return ln(x) / ln(b);
    }
    ln_two(x).over(ln_two(b)).hi
}

/// `a` to the power `b`; not a number where there is no real answer.
pub fn power(a: f64, b: f64) -> f64 {
    if b == 0.0 || a == 1.0 {
        return 1.0;
    }
    let whole = trunc(b) == b;
    if a == 0.0 {
        return if b > 0.0 { 0.0 } else { f64::INFINITY };
    }
    if whole && b.abs() <= 65_536.0 {
        let (mut n, mut by, mut r) = (b.abs() as u32, Two { hi: a, lo: 0.0 }, Two::ONE);
        while n > 0 {
            if n & 1 != 0 {
                r = r.mul(by);
            }
            n >>= 1;
            if n > 0 {
                by = by.mul(by);
            }
        }
        if r.lo.is_finite() && (1e-290..1e290).contains(&r.hi.abs()) {
            return if b < 0.0 { Two::ONE.over(r).hi } else { r.hi };
        }
    }
    if a < 0.0 && !whole {
        // The odd roots people ask for: (-8)^(1/3).
        let n = round(1.0 / b, 0, Way::Near);
        if (1.0 / b - n).abs() < 1e-14 && fmod(n, 2.0) != 0.0 {
            return -power(-a, b);
        }
        return f64::NAN;
    }
    let l = ln_two(a.abs());
    let r = exp_two(l.mul(Two { hi: b, lo: 0.0 })).hi;
    if a < 0.0 && fmod(b, 2.0) != 0.0 {
        -r
    } else {
        r
    }
}

/// Quarter turns taken away from `x`, and what is left (at most an eighth).
fn turn(x: f64) -> (i64, f64) {
    let n = round(x / HALF_PI.hi, 0, Way::Near);
    let r = Two { hi: x, lo: 0.0 }.add(HALF_PI.mul(Two { hi: -n, lo: 0.0 }));
    (n as i64 & 3, r.hi + r.lo)
}

fn sin_near(r: f64) -> f64 {
    let q = r * r;
    let mut s = 1.0;
    for k in (1..=9).rev() {
        s = 1.0 - s * q / f64::from(2 * k * (2 * k + 1));
    }
    r * s
}

fn cos_near(r: f64) -> f64 {
    let q = r * r;
    let mut s = 1.0;
    for k in (1..=9).rev() {
        s = 1.0 - s * q / f64::from(2 * k * (2 * k - 1));
    }
    s
}

pub fn sin(x: f64) -> f64 {
    if x.abs() > 1e12 || x.is_nan() {
        return f64::NAN;
    }
    match turn(x) {
        (0, r) => sin_near(r),
        (1, r) => cos_near(r),
        (2, r) => -sin_near(r),
        (_, r) => -cos_near(r),
    }
}

pub fn cos(x: f64) -> f64 {
    if x.abs() > 1e12 || x.is_nan() {
        return f64::NAN;
    }
    match turn(x) {
        (0, r) => cos_near(r),
        (1, r) => -sin_near(r),
        (2, r) => -cos_near(r),
        (_, r) => sin_near(r),
    }
}

pub fn atan(x: f64) -> f64 {
    let a = x.abs();
    let r = if a > 1.0 {
        HALF_PI.hi - atan_low(1.0 / a) + HALF_PI.lo
    } else {
        atan_low(a)
    };
    if x < 0.0 { -r } else { r }
}

/// For 0 to 1.
fn atan_low(x: f64) -> f64 {
    // From the nearest eighth: atan x = atan c + atan((x - c) / (1 + xc)).
    const EIGHTHS: [f64; 9] = [
        0.0,
        0.124_354_994_546_761_44,
        0.244_978_663_126_864_14,
        0.358_770_670_270_572_2,
        0.463_647_609_000_806_1,
        0.558_599_315_343_562_4,
        0.643_501_108_793_284_4,
        0.718_829_999_621_624_5,
        core::f64::consts::FRAC_PI_4,
    ];
    let n = round(x * 8.0, 0, Way::Near);
    let c = n / 8.0;
    let r = (x - c) / (1.0 + x * c);
    let (q, mut s) = (r * r, 0.0);
    for k in (0..=8).rev() {
        s = 1.0 / f64::from(2 * k + 1) - s * q;
    }
    EIGHTHS[n as usize] + r * s
}

pub fn atan2(y: f64, x: f64) -> f64 {
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        atan(y / x) + if y < 0.0 { -PI } else { PI }
    } else if y == 0.0 {
        0.0
    } else {
        HALF_PI.hi * y.signum()
    }
}

pub fn asin(x: f64) -> f64 {
    if x.abs() > 1.0 {
        return f64::NAN;
    }
    atan2(x, sqrt((1.0 - x) * (1.0 + x)))
}

pub fn acos(x: f64) -> f64 {
    if x.abs() > 1.0 {
        return f64::NAN;
    }
    atan2(sqrt((1.0 - x) * (1.0 + x)), x)
}

/// Are they the same to the 15 digits people read?
pub fn same(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < a.abs().max(b.abs()) * 3.6e-15
}

/// `a + b`; what is left of numbers that cancel out to their last digits is
/// none (0.3 - 0.2 - 0.1 is 0).
pub fn add(a: f64, b: f64) -> f64 {
    let s = a + b;
    if s != 0.0 && s.abs() < a.abs() * 3.6e-15 {
        0.0
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        let ulps = (a.to_bits() as i64 - b.to_bits() as i64).abs();
        assert!(a == b || ulps <= 4, "{a:e} is not {b:e} ({ulps} apart)");
    }

    #[test]
    fn the_mathematics_agree_with_the_computers_own() {
        let mut seed = 1u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for i in 0..20_000 {
            let u = next() * 2.0 - 1.0;
            let x = u * [1.0, 10.0, 1e3, 1e6, 1e-3, 1e300, 1e-300][i % 7];
            assert_eq!(trunc(x), x.trunc());
            assert_eq!(floor(x), x.floor());
            assert_eq!(ceil(x), x.ceil());
            let p = x.abs();
            assert_eq!(sqrt(p), p.sqrt(), "the root of {p:e}");
            near(ln(p), p.ln());
            near(log10(p), p.log10());
            near(exp(u * 700.0), (u * 700.0).exp());
            let (a, b) = (next() * 100.0, u * 30.0);
            near(power(a, b), a.powf(b));
            let n = (u * 200.0).trunc();
            near(power(a, n), a.powf(n));
            near(power(-a, n), (-a).powf(n));
            let t = u * 1000.0;
            // Close to a zero what is left is compared by its size.
            assert!((sin(t) - t.sin()).abs() < 3e-16, "sin {t}");
            assert!((cos(t) - t.cos()).abs() < 3e-16, "cos {t}");
            near(atan(x), x.atan());
            assert!((asin(u) - u.asin()).abs() < 5e-16);
            assert!((acos(u) - u.acos()).abs() < 9e-16);
            assert!((atan2(u, b) - u.atan2(b)).abs() < 9e-16);
            let y = next() * 97.0 + 0.01;
            assert_eq!(fmod(x, y), x % y);
        }
    }

    #[test]
    fn powers_people_check_are_exact() {
        assert_eq!(power(10.0, 15.0), 1e15);
        assert_eq!(power(2.0, 0.5), 2f64.sqrt());
        assert_eq!(power(27.0, 1.0 / 3.0), 3.0);
        assert_eq!(power(-8.0, 1.0 / 3.0), -2.0);
        assert!(power(-2.0, 0.5).is_nan());
        assert_eq!(log10(1000.0), 3.0);
        assert_eq!(log(8.0, 2.0), 3.0);
        assert_eq!(power(1.05, 360.0), 1.05f64.powf(360.0));
        for n in -300..=300 {
            near(ten(n), format!("1e{n}").parse().unwrap());
        }
    }

    #[test]
    fn rounding_is_as_a_person_reads_it() {
        assert_eq!(round(2.675, 2, Way::Near), 2.68);
        assert_eq!(round(1.005, 2, Way::Near), 1.01);
        assert_eq!(round(-2.5, 0, Way::Near), -3.0);
        assert_eq!(round(1234.5, -2, Way::Near), 1200.0);
        assert_eq!(round(0.1 + 0.2, 1, Way::Up), 0.3);
        assert_eq!(round(1.21, 1, Way::Up), 1.3);
        assert_eq!(round(-1.29, 1, Way::Down), -1.2);
        assert_eq!(round(8.7 * 10.0, 0, Way::Down), 87.0);
        assert_eq!(round(1e300, 2, Way::Near), 1e300);
        assert_eq!(add(add(0.3, -0.2), -0.1), 0.0);
        assert!(same(0.1 + 0.2, 0.3) && !same(1.0, 1.000_000_000_001));
        assert_eq!(modulo(-7.0, 3.0), 2.0);
        assert_eq!(modulo(7.0, -3.0), -2.0);
    }
}
