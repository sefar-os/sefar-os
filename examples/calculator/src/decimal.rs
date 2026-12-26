// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Decimal numbers for the calculator: whole numbers of 10^-12, so that
//! 0.1 + 0.2 is exactly 0.3 (binary floating point gives
//! 0.30000000000000004), below 10^16. Products and quotients are rounded
//! to 12 places, half away from zero.
//!
//! Only `core` is used, so the tests run on the developer's computer:
//! `rustc --edition 2024 --test src/decimal.rs -o target/decimal-test && target/decimal-test`

/// Units (10^-12) in 1.
const ONE: u128 = 1_000_000_000_000;
/// Places after the point.
const PLACES: usize = 12;
/// Numbers stay below 10^16.
const MAX: u128 = 10_000_000_000_000_000 * ONE;
/// The most digits typed before the point.
pub const MAX_DIGITS: usize = 16;

/// A number: its sign and its size in units. Zero is never negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dec {
    neg: bool,
    units: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// 10^16 or more.
    TooLarge,
    DivideByZero,
}

impl Dec {
    pub const ZERO: Dec = Dec {
        neg: false,
        units: 0,
    };

    fn new(neg: bool, units: u128) -> Result<Dec, Error> {
        if units >= MAX {
            return Err(Error::TooLarge);
        }
        Ok(Dec {
            neg: neg && units != 0,
            units,
        })
    }

    /// From typed text: an optional `-`, digits and at most one `.`, with
    /// at most 16 digits before it and 12 after. `""`, `"-"` and `"."` are 0.
    pub fn parse(s: &str) -> Option<Dec> {
        let (neg, s) = match s.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, s),
        };
        let (int, frac) = s.split_once('.').unwrap_or((s, ""));
        let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        if int.len() > MAX_DIGITS || frac.len() > PLACES || !digits(int) || !digits(frac) {
            return None;
        }
        let mut units: u128 = 0;
        for b in int.bytes() {
            units = units * 10 + u128::from(b - b'0');
        }
        units *= ONE;
        let mut scale = ONE / 10;
        for b in frac.bytes() {
            units += u128::from(b - b'0') * scale;
            scale /= 10;
        }
        Dec::new(neg, units).ok()
    }

    pub fn is_zero(self) -> bool {
        self.units == 0
    }

    pub fn negate(self) -> Dec {
        Dec {
            neg: !self.neg && self.units != 0,
            units: self.units,
        }
    }

    pub fn add(self, o: Dec) -> Result<Dec, Error> {
        if self.neg == o.neg {
            Dec::new(self.neg, self.units + o.units)
        } else if self.units >= o.units {
            Dec::new(self.neg, self.units - o.units)
        } else {
            Dec::new(o.neg, o.units - self.units)
        }
    }

    pub fn sub(self, o: Dec) -> Result<Dec, Error> {
        self.add(o.negate())
    }

    pub fn mul(self, o: Dec) -> Result<Dec, Error> {
        // (ai + af) * (bi + bf), with the whole (i) and fractional (f)
        // parts apart so that no product overflows on the way.
        let (ai, af) = (self.units / ONE, self.units % ONE);
        let (bi, bf) = (o.units / ONE, o.units % ONE);
        let units = ai
            .checked_mul(bi)
            .and_then(|w| w.checked_mul(ONE))
            .and_then(|w| w.checked_add(ai * bf))
            .and_then(|w| w.checked_add(af * bi))
            .and_then(|w| w.checked_add((af * bf + ONE / 2) / ONE))
            .ok_or(Error::TooLarge)?;
        Dec::new(self.neg != o.neg, units)
    }

    pub fn div(self, o: Dec) -> Result<Dec, Error> {
        if o.units == 0 {
            return Err(Error::DivideByZero);
        }
        let (a, b) = (self.units, o.units);
        let whole = (a / b).checked_mul(ONE).ok_or(Error::TooLarge)?;
        // The places one digit at a time, as on paper.
        let (mut r, mut frac) = (a % b, 0u128);
        for _ in 0..PLACES {
            r *= 10;
            frac = frac * 10 + r / b;
            r %= b;
        }
        if r * 10 / b >= 5 {
            frac += 1;
        }
        Dec::new(self.neg != o.neg, whole + frac)
    }

    /// The number divided by 100.
    pub fn percent(self) -> Dec {
        // Smaller than the number itself: never too large.
        self.div(Dec {
            neg: false,
            units: 100 * ONE,
        })
        .unwrap_or(Dec::ZERO)
    }

    /// The number written out: "42", "-12.5", "0.3".
    pub fn text(self) -> Text {
        let mut t = Text {
            buf: [0; 32],
            len: 0,
        };
        if self.neg {
            t.push(b'-');
        }
        let (whole, frac) = (self.units / ONE, self.units % ONE);
        let mut digits = [0u8; 16];
        let mut n = 0;
        let mut w = whole;
        loop {
            digits[n] = b'0' + (w % 10) as u8;
            n += 1;
            w /= 10;
            if w == 0 {
                break;
            }
        }
        for &d in digits[..n].iter().rev() {
            t.push(d);
        }
        if frac != 0 {
            t.push(b'.');
            let mut places = [0u8; PLACES];
            let mut f = frac;
            for p in places.iter_mut().rev() {
                *p = b'0' + (f % 10) as u8;
                f /= 10;
            }
            let used = PLACES - places.iter().rev().take_while(|&&d| d == b'0').count();
            for &d in &places[..used] {
                t.push(d);
            }
        }
        t
    }
}

/// A number written out (at most `-`, 16 digits, `.` and 12 digits).
pub struct Text {
    buf: [u8; 32],
    len: usize,
}

impl Text {
    fn push(&mut self, b: u8) {
        self.buf[self.len] = b;
        self.len += 1;
    }

    pub fn as_str(&self) -> &str {
        // Only ASCII digits, '-' and '.' are pushed.
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Dec {
        Dec::parse(s).unwrap()
    }

    fn t(r: Result<Dec, Error>) -> std::string::String {
        match r {
            Ok(v) => v.text().as_str().into(),
            Err(e) => std::format!("{e:?}"),
        }
    }

    #[test]
    fn decimals_are_exact() {
        assert_eq!(t(d("0.1").add(d("0.2"))), "0.3");
        assert_eq!(t(d("1").sub(d("0.9"))), "0.1");
        assert_eq!(t(d("7").mul(d("6"))), "42");
        assert_eq!(t(d("1.5").mul(d("1.5"))), "2.25");
        assert_eq!(t(d("-2").mul(d("3.5"))), "-7");
        assert_eq!(t(d("0.000001").mul(d("0.000001"))), "0.000000000001");
        assert_eq!(t(d("100").sub(d("100"))), "0");
        assert_eq!(t(d("-5").add(d("3"))), "-2");
        assert_eq!(t(d("3").sub(d("5"))), "-2");
    }

    #[test]
    fn division_rounds_to_twelve_places() {
        assert_eq!(t(d("1").div(d("3"))), "0.333333333333");
        assert_eq!(t(d("2").div(d("3"))), "0.666666666667");
        assert_eq!(t(d("-2").div(d("3"))), "-0.666666666667");
        assert_eq!(t(d("7").div(d("2"))), "3.5");
        assert_eq!(t(d("10").div(d("4"))), "2.5");
        assert_eq!(t(d("1").div(d("0"))), "DivideByZero");
        assert_eq!(t(d("0").div(d("0"))), "DivideByZero");
        assert_eq!(t(Ok(d("50").percent())), "0.5");
        assert_eq!(t(Ok(d("12.5").percent())), "0.125");
    }

    #[test]
    fn too_large() {
        let big = d("9999999999999999");
        assert_eq!(t(Ok(big)), "9999999999999999");
        assert_eq!(t(big.add(d("1"))), "TooLarge");
        assert_eq!(t(big.mul(big)), "TooLarge");
        assert_eq!(t(big.div(d("0.000000000001"))), "TooLarge");
        assert_eq!(t(big.negate().sub(big)), "TooLarge");
        assert_eq!(t(big.mul(d("0.5"))), "4999999999999999.5");
        assert_eq!(Dec::parse("12345678901234567"), None);
    }

    #[test]
    fn typed_text() {
        assert_eq!(t(Ok(d("-0"))), "0");
        assert_eq!(t(Ok(d("."))), "0");
        assert_eq!(t(Ok(d(""))), "0");
        assert_eq!(t(Ok(d("-"))), "0");
        assert_eq!(t(Ok(d("007.250"))), "7.25");
        assert_eq!(t(Ok(d("0.123456789012"))), "0.123456789012");
        for bad in ["1.2.3", "1a", "--1", "1-", "0.1234567890123", "١"] {
            assert_eq!(Dec::parse(bad), None, "{bad}");
        }
        assert!(d("-0").is_zero() && !d("-0").negate().neg);
    }
}
