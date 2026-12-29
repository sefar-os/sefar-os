// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! More of the functions: working days, loans, looking things up, and the
//! rest of what is less often asked for. A part of `calc.rs`.

use super::*;
use crate::refs::{self, COLS, ROWS};

/// The days of the week that are free, Monday first.
type Week = [bool; 7];

/// Money lent or saved in equal parts: at `rate` for each of `n` times, paid
/// at their ends or (`early`) at their starts.
struct Loan {
    rate: f64,
    n: f64,
    early: f64,
}

impl Loan {
    /// What 1 becomes, and what 1 paid each time comes to.
    fn grown(&self) -> (f64, f64) {
        if self.rate == 0.0 {
            return (1.0, self.n);
        }
        let q = num::power(1.0 + self.rate, self.n);
        (q, (1.0 + self.rate * self.early) * (q - 1.0) / self.rate)
    }

    fn payment(&self, now: f64, then: f64) -> f64 {
        let (q, s) = self.grown();
        -(now * q + then) / s
    }

    fn then(&self, now: f64, each: f64) -> f64 {
        let (q, s) = self.grown();
        -(now * q + each * s)
    }

    fn now(&self, each: f64, then: f64) -> f64 {
        let (q, s) = self.grown();
        -(then + each * s) / q
    }

    /// The part of payment `k` that is interest.
    fn interest(&self, k: f64, now: f64, then: f64) -> f64 {
        let each = self.payment(now, then);
        let before = |n: f64| Loan { n, ..*self }.then(now, each);
        self.rate
            * if self.early == 0.0 {
                if k == 1.0 { -now } else { before(k - 1.0) }
            } else if k == 1.0 {
                0.0
            } else {
                before(k - 2.0) - each
            }
    }
}

/// Where `f` is 0 near `guess`: by its slope, and where that leads nowhere
/// between two places on both sides of it.
fn zero(guess: f64, f: impl Fn(f64) -> f64) -> Res<f64> {
    let mut x = guess;
    for _ in 0..60 {
        let y = f(x);
        let step = 1e-6 * x.abs().max(1e-2);
        let slope = (f(x + step) - f(x - step)) / (2.0 * step);
        let next = x - y / slope;
        if !next.is_finite() || next <= -1.0 {
            break;
        }
        if (next - x).abs() <= 1e-15 * x.abs().max(1.0) || y == 0.0 {
            return Ok(if y == 0.0 { x } else { next });
        }
        if (next - x).abs() < 1e-12 && f(next).abs() >= y.abs() {
            return Ok(x);
        }
        x = next;
    }
    let (mut a, mut last) = (-0.999, f(-0.999));
    let mut b = -0.99;
    while b < 1e6 {
        let y = f(b);
        if last.is_finite() && y.is_finite() && (last < 0.0) != (y < 0.0) {
            for _ in 0..200 {
                let m = (a + b) / 2.0;
                if (f(m) < 0.0) == (last < 0.0) {
                    a = m;
                } else {
                    b = m;
                }
            }
            return Ok((a + b) / 2.0);
        }
        (a, last) = (b, y);
        b = if b < 1.0 { b + 0.01 } else { b * 1.1 };
    }
    Err(Error::Num)
}

fn gcd(mut a: f64, mut b: f64) -> f64 {
    while b != 0.0 {
        (a, b) = (b, num::fmod(a, b));
    }
    a
}

/// Thirty days in each month, twelve months in a year.
fn days_360(a: dates::Date, b: dates::Date, europe: bool) -> i64 {
    let end = |d: &dates::Date| d.day == dates::days_in(d.year, d.month);
    let (mut x, mut y) = (i64::from(a.day), i64::from(b.day));
    if europe {
        (x, y) = (x.min(30), y.min(30));
    } else {
        if a.month == 2 && end(&a) || x == 31 {
            x = 30;
        }
        if y == 31 && x >= 30 {
            y = 30;
        }
    }
    (b.year - a.year) * 360 + (i64::from(b.month) - i64::from(a.month)) * 30 + y - x
}

fn is_leap(y: i64) -> bool {
    dates::days_in(y, 2) == 29
}

impl Calc<'_> {
    pub(super) fn more_ones(&mut self, f: F, v: &[Val]) -> Res<Val> {
        let n = |i: usize| self.to_num(&v[i]);
        let int = |i: usize| self.to_int(&v[i]);
        let s = |i: usize| self.to_text(&v[i]);
        let has = |i: usize| v.len() > i && !matches!(v[i], Val::Nothing);
        let or = |i: usize, usual: f64| if has(i) { n(i) } else { Ok(usual) };
        let loan = |rate: f64, count: f64, early: usize| -> Res<Loan> {
            Ok(Loan {
                rate,
                n: count,
                early: f64::from(u8::from(or(early, 0.0)? != 0.0)),
            })
        };
        Ok(match f {
            F::Pmt | F::Fv | F::Pv | F::NPer => {
                let (a, b, c, d) = (n(0)?, n(1)?, n(2)?, or(3, 0.0)?);
                let l = loan(a, b, 4)?;
                number(match f {
                    F::Pmt => l.payment(c, d),
                    F::Fv => l.then(d, c),
                    F::Pv => l.now(c, d),
                    _ if a == 0.0 => -(c + d) / b,
                    _ => {
                        let each = b * (1.0 + a * l.early) / a;
                        num::ln((each - d) / (each + c)) / num::ln(1.0 + a)
                    }
                })
            }
            F::IPmt | F::PPmt => {
                let (k, now, then) = (n(1)?, n(3)?, or(4, 0.0)?);
                let l = loan(n(0)?, n(2)?, 5)?;
                if k < 1.0 || k > l.n {
                    return Err(Error::Num);
                }
                let part = l.interest(k, now, then);
                number(if f == F::IPmt {
                    part
                } else {
                    l.payment(now, then) - part
                })
            }
            F::CumIPmt | F::CumPrinc => {
                let l = loan(n(0)?, n(1)?, 5)?;
                let (now, from, to) = (n(2)?, num::ceil(n(3)?), num::floor(n(4)?));
                let ok = l.rate > 0.0 && now > 0.0 && from >= 1.0 && to >= from && to <= l.n;
                if !ok || to > 100_000.0 {
                    return Err(Error::Num);
                }
                let mut sum = Sum::default();
                for k in from as u32..=to as u32 {
                    let part = l.interest(k.into(), now, 0.0);
                    sum.add(if f == F::CumIPmt {
                        part
                    } else {
                        l.payment(now, 0.0) - part
                    });
                }
                number(sum.total())
            }
            F::Rate => {
                let (count, each, now) = (n(0)?, n(1)?, n(2)?);
                let (then, early) = (or(3, 0.0)?, or(4, 0.0)?);
                let early = f64::from(u8::from(early != 0.0));
                if count <= 0.0 {
                    return Err(Error::Num);
                }
                let r = zero(or(5, 0.1)?, |rate| {
                    let l = Loan {
                        rate,
                        n: count,
                        early,
                    };
                    let (q, s) = l.grown();
                    now * q + each * s + then
                })?;
                // None at all is told as such, not as 1E-17.
                number(if r.abs() < 1e-14 { 0.0 } else { r })
            }
            F::Sln => {
                let life = n(2)?;
                if life == 0.0 {
                    return Err(Error::Div0);
                }
                number((n(0)? - n(1)?) / life)
            }
            F::WeekNum => {
                let d = self.to_day(&v[0])?;
                let first = match if has(1) { int(1)? } else { 1 } {
                    1 | 17 => 0,
                    2 | 11 => 1,
                    k @ 12..=16 => k - 10,
                    21 => return self.more_ones(F::IsoWeekNum, &v[..1]),
                    _ => return Err(Error::Num),
                };
                let y = dates::date(d).ok_or(Error::Num)?.year;
                let start = dates::number(y, 1, 1);
                let before = (i64::from(dates::weekday(start)) - first).rem_euclid(7);
                Val::Num(((d - start + before) / 7 + 1) as f64)
            }
            F::IsoWeekNum => {
                // A week is of the year its Thursday is in.
                let d = self.to_day(&v[0])?;
                let monday = (i64::from(dates::weekday(d)) + 6) % 7;
                let thursday = d - monday + 3;
                let y = dates::date(thursday).ok_or(Error::Num)?.year;
                Val::Num(((thursday - dates::number(y, 1, 1)) / 7 + 1) as f64)
            }
            F::Days360 | F::YearFrac => {
                let (mut a, mut b) = (self.to_day(&v[0])?, self.to_day(&v[1])?);
                let basis = if has(2) { int(2)? } else { 0 };
                if f == F::YearFrac && a > b {
                    (a, b) = (b, a);
                }
                let (x, y) = (dates::date(a), dates::date(b));
                let (Some(x), Some(y)) = (x, y) else {
                    return Err(Error::Num);
                };
                if f == F::Days360 {
                    return Ok(Val::Num(days_360(x, y, basis != 0) as f64));
                }
                let days = (b - a) as f64;
                number(match basis {
                    0 | 4 => days_360(x, y, basis == 4) as f64 / 360.0,
                    1 => {
                        let one = (x.month, x.day) >= (y.month, y.day);
                        if x.year == y.year || x.year + 1 == y.year && one {
                            // Up to a year: does it have a 29th of February?
                            let in_year =
                                |y: i64| is_leap(y) && (a..=b).contains(&dates::number(y, 2, 29));
                            let long = if x.year == y.year {
                                is_leap(x.year)
                            } else {
                                in_year(x.year) || in_year(y.year)
                            };
                            days / if long { 366.0 } else { 365.0 }
                        } else {
                            let all = dates::number(y.year + 1, 1, 1) - dates::number(x.year, 1, 1);
                            days / (all as f64 / (y.year - x.year + 1) as f64)
                        }
                    }
                    2 => days / 360.0,
                    3 => days / 365.0,
                    _ => return Err(Error::Num),
                })
            }
            F::Fact => {
                let x = num::floor(n(0)?);
                if !(0.0..=170.0).contains(&x) {
                    return Err(Error::Num);
                }
                Val::Num((2..=x as u32).fold(1.0, |p, k| p * f64::from(k)))
            }
            F::Combin => {
                let (a, k) = (num::floor(n(0)?), num::floor(n(1)?));
                if a < 0.0 || k < 0.0 || k > a {
                    return Err(Error::Num);
                }
                let k = k.min(a - k);
                if k > 10_000.0 {
                    return Err(Error::Num);
                }
                let c = (1..=k as u32).fold(1.0, |p, i| p * (a - k + f64::from(i)) / f64::from(i));
                number(num::round(c, 0, Way::Near))
            }
            F::CeilingMath | F::FloorMath => {
                let (x, step) = (n(0)?, or(1, 1.0)?.abs());
                let away = or(2, 0.0)? != 0.0;
                if step == 0.0 {
                    return Ok(Val::Num(0.0));
                }
                let q = x / step;
                let near = num::round(q, 0, Way::Near);
                if num::same(q, near) {
                    return Ok(number(near * step));
                }
                // Below 0 the other way, if asked.
                let up = (f == F::CeilingMath) != (x < 0.0 && away);
                number(if up { num::ceil(q) } else { num::floor(q) } * step)
            }
            F::Clean => text(s(0)?.chars().filter(|c| !c.is_control()).collect()),
            F::UniChar => {
                let c = u32::try_from(int(0)?)
                    .ok()
                    .filter(|c| *c > 0)
                    .and_then(char::from_u32);
                text(c.ok_or(Error::Value)?.into())
            }
            F::Unicode => Val::Num(s(0)?.chars().next().ok_or(Error::Value)? as u32 as f64),
            F::Fixed => {
                let places = if has(1) { int(1)? } else { 2 }.clamp(-300, 100) as i32;
                let plain = has(2) && self.to_bool(&v[2])?;
                let x = num::round(n(0)?, places, Way::Near);
                let mut code = String::from(if plain { "0" } else { "#,##0" });
                if places > 0 {
                    code.push('.');
                    (0..places).for_each(|_| code.push('0'));
                }
                let shown = Format::new(&code).number(x, self.book.local);
                text(shown.ok_or(Error::Value)?.text)
            }
            F::NumberValue => {
                let one = |i: usize, usual: char| -> Res<char> {
                    if !has(i) {
                        return Ok(usual);
                    }
                    s(i)?.chars().next().ok_or(Error::Value)
                };
                let l = self.book.local;
                let (point, group) = (one(1, l.point)?, one(2, l.group)?);
                let (mut plain, mut percent, mut dot) = (String::new(), 0, false);
                for c in s(0)?.chars() {
                    match c {
                        '%' => percent += 1,
                        c if c == point && !dot => {
                            plain.push('.');
                            dot = true;
                        }
                        c if c.is_whitespace() || c == group && !dot => {}
                        c => plain.push(crate::formula::digit(c).unwrap_or(c)),
                    }
                }
                if plain.is_empty() {
                    return Ok(Val::Num(0.0));
                }
                let good = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
                if !plain.chars().all(good) {
                    return Err(Error::Value);
                }
                let x: f64 = plain.parse().map_err(|_| Error::Value)?;
                number((0..percent).fold(x, |x, _| x / 100.0))
            }
            F::Hyperlink => match v.get(1) {
                None | Some(Val::Nothing) => text(String::from(&*s(0)?)),
                Some(v) => v.clone(),
            },
            F::Address => {
                let (row, col, kind) = (int(0)?, int(1)?, if has(2) { int(2)? } else { 1 });
                let ok = (1..=i64::from(ROWS)).contains(&row)
                    && (1..=i64::from(COLS)).contains(&col)
                    && (1..=4).contains(&kind);
                if !ok {
                    return Err(Error::Value);
                }
                let (fix_row, fix_col) = (kind <= 2, kind % 2 == 1);
                let mut out = String::new();
                if has(4) && !s(4)?.is_empty() {
                    crate::formula::write_sheet(&mut out, &s(4)?);
                }
                if has(3) && !self.to_bool(&v[3])? {
                    // Rows and columns by numbers.
                    for (letter, n, fixed) in [('R', row, fix_row), ('C', col, fix_col)] {
                        out.push(letter);
                        out.push_str(&if fixed {
                            alloc::format!("{n}")
                        } else {
                            alloc::format!("[{n}]")
                        });
                    }
                    return Ok(text(out));
                }
                out.push_str(if fix_col { "$" } else { "" });
                refs::col_name(&mut out, col as u32 - 1);
                out.push_str(if fix_row { "$" } else { "" });
                out.push_str(&alloc::format!("{row}"));
                text(out)
            }
            _ => return Err(Error::Name),
        })
    }

    /// The first value of argument `i`; `None` if it is left out.
    fn single(&mut self, v: &[Val], i: usize) -> Res<Option<Val>> {
        match v.get(i) {
            None | Some(Val::Nothing) => Ok(None),
            Some(x) => match self.first(x) {
                Val::Error(e) => Err(e),
                x => Ok(Some(x)),
            },
        }
    }

    fn single_num(&mut self, v: &[Val], i: usize) -> Res<Option<f64>> {
        self.single(v, i)?.map(|x| self.to_num(&x)).transpose()
    }

    fn free_days(&mut self, v: &[Val], i: usize) -> Res<Week> {
        let mut w = [false; 7];
        match self.single(v, i)? {
            None => (w[5], w[6]) = (true, true),
            Some(Val::Text(t)) => {
                let s = self.str(&t);
                if s.len() != 7 || s.bytes().any(|b| !matches!(b, b'0' | b'1')) {
                    return Err(Error::Value);
                }
                for (day, b) in w.iter_mut().zip(s.bytes()) {
                    *day = b == b'1';
                }
            }
            Some(x) => match self.to_int(&x)? {
                // 1: Saturday and Sunday, 7: Friday and Saturday.
                k @ 1..=7 => {
                    w[(k as usize + 4) % 7] = true;
                    w[(k as usize + 5) % 7] = true;
                }
                // 11: Sunday alone, 16: Friday alone.
                k @ 11..=17 => w[(k as usize - 11 + 6) % 7] = true,
                _ => return Err(Error::Num),
            },
        }
        Ok(w)
    }

    /// Feasts, each once, that are on days that are not free anyway.
    fn feasts(&mut self, v: &[Val], i: usize, week: &Week) -> Res<Vec<i64>> {
        let mut all = Vec::new();
        if let Some(x) = v.get(i).filter(|x| !matches!(x, Val::Nothing)) {
            self.numbers(core::slice::from_ref(x), |n| {
                all.push(num::floor(n.clamp(-1.0, 1e7)) as i64);
            })?;
        }
        all.sort_unstable();
        all.dedup();
        all.retain(|d| !week[(dates::weekday(*d) as usize + 6) % 7]);
        Ok(all)
    }

    pub(super) fn more_areas(&mut self, f: F, v: &[Val]) -> Res<Val> {
        Ok(match f {
            F::NetworkDays | F::NetworkDaysIntl | F::WorkDay | F::WorkDayIntl => {
                let own = matches!(f, F::NetworkDaysIntl | F::WorkDayIntl);
                let from = self.first(&v[0]);
                let from = self.to_day(&from)?;
                let week = self.free_days(v, if own { 2 } else { 99 })?;
                let feasts = self.feasts(v, if own { 3 } else { 2 }, &week)?;
                let free = |d: i64| week[(dates::weekday(d) as usize + 6) % 7];
                let to = self.first(&v[1]);
                if matches!(f, F::NetworkDays | F::NetworkDaysIntl) {
                    let to = self.to_day(&to)?;
                    let (a, b) = (from.min(to), from.max(to));
                    let (weeks, left) = ((b - a + 1) / 7, (b - a + 1) % 7);
                    let mut n = weeks * week.iter().filter(|f| !**f).count() as i64;
                    n += (b - left + 1..=b).filter(|d| !free(*d)).count() as i64;
                    n -= feasts.iter().filter(|d| (a..=b).contains(*d)).count() as i64;
                    return Ok(Val::Num(if from > to { -n } else { n } as f64));
                }
                let by = num::trunc(self.to_num(&to)?);
                if week.iter().all(|f| *f) {
                    return Err(Error::Value);
                }
                let (step, mut left) = (if by < 0.0 { -1 } else { 1 }, by.abs());
                let mut d = from;
                while left > 0.0 {
                    d += step;
                    if !(0..=dates::LAST).contains(&d) {
                        return Err(Error::Num);
                    }
                    if !free(d) && feasts.binary_search(&d).is_err() {
                        left -= 1.0;
                    }
                }
                Val::Num(d as f64)
            }
            F::Npv => {
                let rate = self.first(&v[0]);
                let rate = self.to_num(&rate)?;
                let all = self.list(&v[1..])?;
                if rate == -1.0 {
                    return Err(Error::Div0);
                }
                let mut s = Sum::default();
                for (i, x) in all.iter().enumerate() {
                    s.add(x / num::power(1.0 + rate, i as f64 + 1.0));
                }
                number(s.total())
            }
            F::Irr => {
                let guess = self.single_num(v, 1)?.unwrap_or(0.1);
                let all = self.list(&v[..1])?;
                if !(all.iter().any(|x| *x > 0.0) && all.iter().any(|x| *x < 0.0)) {
                    return Err(Error::Num);
                }
                number(zero(guess, |r| {
                    all.iter().rev().fold(0.0, |s, x| s / (1.0 + r) + x)
                })?)
            }
            F::XLookup | F::XMatch => {
                let key = self.first(&v[0]);
                if let Val::Error(e) = key {
                    return Err(e);
                }
                let at_mode = if f == F::XLookup { 4 } else { 2 };
                let mode = self.single_num(v, at_mode)?.unwrap_or(0.0) as i32;
                let last = self.single_num(v, at_mode + 1)?.unwrap_or(1.0) < 0.0;
                let (rows, cols) = Self::size(&v[1]);
                if rows > 1 && cols > 1 || !(-1..=2).contains(&mode) {
                    return Err(Error::Value);
                }
                let found = self.look(&key, &v[1], mode, last);
                if f == F::XMatch {
                    return Ok(Val::Num(f64::from(found.ok_or(Error::NotThere)?) + 1.0));
                }
                let across = cols > 1;
                let (h, w) = Self::size(&v[2]);
                if if across { w != cols } else { h != rows } {
                    return Err(Error::Value);
                }
                match found {
                    Some(i) => {
                        let (r, c) = if across {
                            (None, Some(i))
                        } else {
                            (Some(i), None)
                        };
                        let got = self.part_of(&v[2], r, c);
                        if Self::size(&got) == (1, 1) {
                            let one = self.first(&got);
                            as_found(one)?
                        } else {
                            got
                        }
                    }
                    None => match v.get(3) {
                        Some(x) if !matches!(x, Val::Nothing) => x.clone(),
                        _ => return Err(Error::NotThere),
                    },
                }
            }
            F::Lookup => {
                let key = self.first(&v[0]);
                if let Val::Error(e) = key {
                    return Err(e);
                }
                let (rows, cols) = Self::size(&v[1]);
                // Of a table: its longer side is searched, and the other end
                // of it is the answer.
                let across = cols > rows;
                let line = if across {
                    self.part_of(&v[1], Some(0), None)
                } else {
                    self.part_of(&v[1], None, Some(0))
                };
                let i = self.find(&key, &line, 1).ok_or(Error::NotThere)?;
                let (from, side) = match v.get(2) {
                    Some(r) => {
                        let (h, w) = Self::size(r);
                        if h > 1 && w > 1 {
                            return Err(Error::NotThere);
                        }
                        (r, w > 1)
                    }
                    None => (&v[1], across),
                };
                let (h, w) = Self::size(from);
                let p = if side { at(h - 1, i) } else { at(i, w - 1) };
                let got = self.pick(from, p);
                as_found(got)?
            }
            F::Offset => {
                let Val::Area(s, a) = v[0] else {
                    return Err(Error::Value);
                };
                let mut all = [0; 4];
                for (i, n) in all.iter_mut().enumerate() {
                    let usual = [0, 0, a.rows(), a.cols()][i];
                    let x = self.single_num(v, i + 1)?.unwrap_or(f64::from(usual));
                    *n = num::trunc(x.clamp(-1e8, 1e8)) as i64;
                }
                let [down, right, h, w] = all;
                let span = |from: i64, n: i64, most: u32| {
                    let (a, b) = if n < 0 {
                        (from + n + 1, from)
                    } else {
                        (from, from + n - 1)
                    };
                    let ok = n != 0 && a >= 0 && b < i64::from(most);
                    ok.then_some((a as u32, b as u32)).ok_or(Error::Ref)
                };
                let (r0, r1) = span(i64::from(a.r0) + down, h, ROWS)?;
                let (c0, c1) = span(i64::from(a.c0) + right, w, COLS)?;
                Val::Area(s, Area::new(at(r0, c0), at(r1, c1)))
            }
            F::Indirect => {
                let a1 = self.single(v, 1)?;
                if a1.map(|x| self.to_bool(&x)).transpose()? == Some(false) {
                    return Err(Error::Ref);
                }
                let s = self.first(&v[0]);
                let s = self.to_text(&s)?;
                self.said(&s).ok_or(Error::Ref)?
            }
            F::Subtotal => {
                let which = self.first(&v[0]);
                let which = self.to_int(&which)?;
                let f = match which % 100 {
                    1 => F::Average,
                    2 => F::Count,
                    3 => F::CountA,
                    4 => F::Max,
                    5 => F::Min,
                    6 => F::Product,
                    7 => F::StDev,
                    8 => F::StDevP,
                    9 => F::Sum,
                    10 => F::Var,
                    11 => F::VarP,
                    _ => return Err(Error::Value),
                };
                if !(1..=11).contains(&which) && !(101..=111).contains(&which) {
                    return Err(Error::Value);
                }
                let mut cells = Vec::new();
                for x in &v[1..] {
                    let Val::Area(s, a) = *x else {
                        return Err(Error::Value);
                    };
                    let sheet = self.sheet_at(s);
                    let formulas = &self.book.formulas;
                    self.each(x, |p, v| {
                        let p = at(p.row + a.r0, p.col + a.c0);
                        // Not the totals among them, nor rows not seen.
                        let hidden = sheet.rows.get(p.row).hidden;
                        let filtered = sheet.filter().is_some_and(|f| f.has(at(p.row, f.c0)));
                        let skip = hidden && (which > 100 || filtered);
                        let total = formulas
                            .get(sheet.get(p).formula)
                            .iter()
                            .any(|i| matches!(i.node, Node::Call(F::Subtotal, _)));
                        if !skip && !total {
                            cells.push(v);
                        }
                        false
                    });
                }
                if cells.is_empty() {
                    cells.push(Val::Blank);
                }
                let grid = Grid {
                    rows: cells.len() as u32,
                    cols: 1,
                    cells,
                };
                self.areas(f, &[Val::Grid(Rc::new(grid))])?
            }
            F::MaxIfs | F::MinIfs => {
                if v.len() % 2 != 1 || Self::size(&v[0]) != Self::size(&v[1]) {
                    return Err(Error::Value);
                }
                let mut best: Option<f64> = None;
                let mut places = Vec::new();
                let last = self.book.last_row();
                self.meeting(&v[1..], |p, _| {
                    if p.row <= last {
                        places.push(p);
                    }
                })?;
                for p in places {
                    match self.pick(&v[0], p) {
                        Val::Num(x) => {
                            let better = |b| if f == F::MaxIfs { x > b } else { x < b };
                            if best.is_none_or(better) {
                                best = Some(x);
                            }
                        }
                        Val::Error(e) => return Err(e),
                        _ => {}
                    }
                }
                Val::Num(best.unwrap_or(0.0))
            }
            F::AverageA => {
                let (mut s, mut n, mut wrong) = (Sum::default(), 0u64, None);
                for x in v {
                    let own = !matches!(x, Val::Area(..) | Val::Grid(_));
                    if own {
                        s.add(self.to_num(x)?);
                        n += 1;
                        continue;
                    }
                    self.each(x, |_, x| {
                        match x {
                            Val::Num(x) => s.add(x),
                            Val::Bool(b) => s.add(f64::from(u8::from(b))),
                            Val::Text(_) => {}
                            Val::Error(e) => wrong = Some(e),
                            _ => return false,
                        }
                        n += 1;
                        wrong.is_some()
                    });
                }
                if let Some(e) = wrong {
                    return Err(e);
                }
                if n == 0 {
                    return Err(Error::Div0);
                }
                number(s.total() / n as f64)
            }
            F::Percentile | F::Quartile => {
                let mut all = self.list(&v[..1])?;
                let k = self.first(&v[1]);
                let k = self.to_num(&k)?;
                let k = if f == F::Quartile {
                    num::floor(k) / 4.0
                } else {
                    k
                };
                if all.is_empty() || !(0.0..=1.0).contains(&k) {
                    return Err(Error::Num);
                }
                all.sort_unstable_by(f64::total_cmp);
                let place = k * (all.len() - 1) as f64;
                let i = num::floor(place) as usize;
                let next = all[(i + 1).min(all.len() - 1)];
                number(all[i] + (place - i as f64) * (next - all[i]))
            }
            F::GeoMean => {
                let all = self.list(v)?;
                if all.is_empty() || all.iter().any(|x| *x <= 0.0) {
                    return Err(Error::Num);
                }
                let mut s = Sum::default();
                all.iter().for_each(|x| s.add(num::ln(*x)));
                number(num::exp(s.total() / all.len() as f64))
            }
            F::Correl | F::Slope | F::Intercept => {
                let (rows, cols) = Self::size(&v[0]);
                if Self::size(&v[1]) != (rows, cols) {
                    return Err(Error::NotThere);
                }
                let mut pairs = Vec::new();
                let mut first = Vec::new();
                self.each(&v[0], |p, x| {
                    first.push((p, x));
                    false
                });
                for (p, a) in first {
                    match (a, self.pick(&v[1], p)) {
                        (Val::Error(e), _) | (_, Val::Error(e)) => return Err(e),
                        (Val::Num(a), Val::Num(b)) => pairs.push((a, b)),
                        _ => {}
                    }
                }
                let n = pairs.len() as f64;
                if pairs.is_empty() {
                    return Err(Error::Div0);
                }
                let mean = |f: fn(&(f64, f64)) -> f64| {
                    let mut s = Sum::default();
                    pairs.iter().for_each(|p| s.add(f(p)));
                    s.total() / n
                };
                let (y, x) = (mean(|p| p.0), mean(|p| p.1));
                let (mut xy, mut xx, mut yy) = (Sum::default(), Sum::default(), Sum::default());
                for (b, a) in &pairs {
                    xy.add((a - x) * (b - y));
                    xx.add((a - x) * (a - x));
                    yy.add((b - y) * (b - y));
                }
                let (xy, xx, yy) = (xy.total(), xx.total(), yy.total());
                let under = if f == F::Correl {
                    num::sqrt(xx) * num::sqrt(yy)
                } else {
                    xx
                };
                if under == 0.0 {
                    return Err(Error::Div0);
                }
                number(match f {
                    F::Intercept => y - xy / under * x,
                    _ => xy / under,
                })
            }
            F::Gcd | F::Lcm => {
                let all = self.list(v)?;
                let mut r = if f == F::Gcd { 0.0 } else { 1.0 };
                for x in all {
                    let x = num::floor(x);
                    if !(0.0..9e15).contains(&x) {
                        return Err(Error::Num);
                    }
                    r = if f == F::Gcd {
                        gcd(r, x)
                    } else if x == 0.0 {
                        0.0
                    } else {
                        r / gcd(r, x).max(1.0) * x
                    };
                }
                number(r)
            }
            F::Type => Val::Num(match self.first(&v[0]) {
                _ if Self::size(&v[0]) != (1, 1) => 64.0,
                Val::Text(_) => 2.0,
                Val::Bool(_) => 4.0,
                Val::Error(_) => 16.0,
                _ => 1.0,
            }),
            F::IsFormula => match v[0] {
                Val::Area(s, a) => Val::Bool(self.sheet_at(s).get(a.first()).formula != 0),
                Val::Error(e) => return Err(e),
                _ => return Err(Error::Value),
            },
            _ => return Err(Error::Name),
        })
    }

    /// Where `key` is, for `XLOOKUP`. `mode`: 0 the same, -1 or the next
    /// below it, 1 or the next above, 2 with `*` and `?`.
    fn look(&mut self, key: &Val, line: &Val, mode: i32, last: bool) -> Option<u32> {
        let key = match key {
            Val::Blank | Val::Nothing => Val::Num(0.0),
            k => k.clone(),
        };
        if mode == 2 && !last && matches!(key, Val::Text(_)) {
            return self.find(&key, line, 0);
        }
        let rule = (mode == 2).then(|| self.rule(&key));
        let mut all = Vec::new();
        self.each(line, |p, v| {
            all.push((p.row.max(p.col), v));
            false
        });
        let mut best: Option<(u32, Val)> = None;
        for (i, v) in all {
            let kin = matches!(
                (&key, &v),
                (Val::Num(_), Val::Num(_))
                    | (Val::Text(_), Val::Text(_))
                    | (Val::Bool(_), Val::Bool(_))
            );
            if !kin {
                continue;
            }
            let o = match &rule {
                Some(r) if self.meets(r, &v) => Ordering::Equal,
                Some(_) => continue,
                None => self.order(&v, &key),
            };
            let fits = o == Ordering::Equal
                || mode == -1 && o == Ordering::Less
                || mode == 1 && o == Ordering::Greater;
            if !fits {
                continue;
            }
            // The nearest; of those as near the first, or the last.
            let better = match &best {
                None => true,
                Some((_, b)) => match self.order(&v, b) {
                    Ordering::Equal => last,
                    o => (o == Ordering::Greater) == (mode == -1),
                },
            };
            if better {
                best = Some((i, v));
            }
        }
        best.map(|b| b.0)
    }

    /// The cells a text names.
    fn said(&mut self, s: &str) -> Option<Val> {
        let s = s.trim();
        let words = crate::formula::words(s, self.book.way());
        let [t] = words[..] else { return None };
        match t.word {
            crate::formula::Word::Cells(sheet, a, b) => {
                let sheet = match sheet {
                    None => self.sheet,
                    Some(end) => {
                        let name = &s[..end];
                        let name = match name.strip_prefix('\'') {
                            Some(n) => n[..n.len() - 1].replace("''", "'"),
                            None => name.into(),
                        };
                        self.book.named(&name)?
                    }
                };
                let b = b.unwrap_or(a);
                let row = |s: crate::formula::Side, usual| s.row.map_or(usual, |r| r.0);
                let col = |s: crate::formula::Side, usual| s.col.map_or(usual, |c| c.0);
                let (r, c) = ((row(a, 0), row(b, ROWS - 1)), (col(a, 0), col(b, COLS - 1)));
                let area = Area::new(
                    at(r.0.min(r.1), c.0.min(c.1)),
                    at(r.0.max(r.1), c.0.max(c.1)),
                );
                Some(Val::Area(sheet, area))
            }
            crate::formula::Word::Name => Some(self.name(s, true)),
            _ => None,
        }
    }

    /// `IFS` and `SWITCH`: which of its values it comes to, worked out one
    /// after the other.
    pub(super) fn cases(&mut self, f: F, kids: &[usize], many: bool) -> Val {
        if many {
            let all: Vec<Val> = kids.iter().map(|k| self.eval(*k, true)).collect();
            if all.iter().any(|v| Self::size(v) != (1, 1)) {
                return self.broad(&all, |c, v| {
                    let v = core::mem::take(v);
                    let n = v.len();
                    let got = c.case(f, n, |_, i| v[i].clone());
                    got.unwrap_or_else(Val::Error)
                });
            }
        }
        let got = self.case(f, kids.len(), |c, i| {
            let v = c.eval(kids[i], many);
            c.one(v)
        });
        got.unwrap_or_else(Val::Error)
    }

    fn case(&mut self, f: F, n: usize, get: impl Fn(&mut Self, usize) -> Val) -> Res<Val> {
        let before = self.missing.len();
        let of = |c: &mut Self, i: usize| match get(c, i) {
            Val::Error(e) => Err(e),
            v => Ok(v),
        };
        let result = |c: &mut Self, i: usize| match get(c, i) {
            Val::Nothing => Ok(Val::Num(0.0)),
            v => Ok(v),
        };
        if f == F::Ifs {
            for i in (0..n - n % 2).step_by(2) {
                let is = of(self, i)?;
                if self.missing.len() > before {
                    return Ok(Val::Blank);
                }
                if self.to_bool(&is)? {
                    return result(self, i + 1);
                }
            }
            return Err(Error::NotThere);
        }
        let key = of(self, 0)?;
        for i in (1..n).step_by(2) {
            if i + 1 == n {
                return result(self, i); // otherwise
            }
            let v = of(self, i)?;
            if self.missing.len() > before {
                return Ok(Val::Blank);
            }
            if self.order(&key, &v) == Ordering::Equal {
                return result(self, i + 1);
            }
        }
        Err(Error::NotThere)
    }
}
