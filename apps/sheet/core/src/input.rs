// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a person means by what they type in a cell: a number, a date, an
//! amount, a formula, or only text.

use crate::dates;
use crate::format::DATE;
use crate::formula::digit;
use crate::num;
use crate::sheet::Error;
use alloc::string::String;
use alloc::vec::Vec;

/// What was typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    Nothing,
    /// A number, and the format its writing asks for.
    Num(f64, Option<String>),
    Bool(bool),
    Error(Error),
    Text(String),
    /// Without its `=`.
    Formula(String),
}

/// `sign`: what a dinar is written with, for amounts typed with one.
pub fn read(s: &str, year: i64) -> Typed {
    if let Some(t) = s.strip_prefix('\'') {
        return Typed::Text(t.into());
    }
    if let Some(f) = s.strip_prefix('=')
        && !f.trim().is_empty()
    {
        return Typed::Formula(f.into());
    }
    let t = s.trim();
    if t.is_empty() {
        return if s.is_empty() {
            Typed::Nothing
        } else {
            Typed::Text(s.into())
        };
    }
    if let Some((v, f)) = number(t).or_else(|| date_time(t, year)) {
        return Typed::Num(v, f);
    }
    match t.to_uppercase().as_str() {
        "TRUE" | "VRAI" => return Typed::Bool(true),
        "FALSE" | "FAUX" => return Typed::Bool(false),
        _ => {}
    }
    match Error::read(t) {
        Some(e) if e != Error::Circle => Typed::Error(e),
        _ => Typed::Text(s.into()),
    }
}

/// How a dinar may be written.
pub const DINARS: [&str; 7] = ["د.ج", "دج", "د ج", "DZD", "DA", "D.A", "دينار"];

/// A number as people write it: `1 234,5`, `1.5`, `12 %`, `1500 DA`.
pub fn number(s: &str) -> Option<(f64, Option<String>)> {
    let mut t = s.trim();
    let mut sign = 1.0;
    for (c, v) in [('-', -1.0), ('−', -1.0), ('+', 1.0)] {
        if let Some(r) = t.strip_prefix(c) {
            (t, sign) = (r.trim_start(), v);
            break;
        }
    }
    let mut dinar = None;
    for d in DINARS {
        let end = t
            .len()
            .checked_sub(d.len())
            .filter(|n| t.is_char_boundary(*n));
        if let Some(n) = end
            && t[n..].eq_ignore_ascii_case(d)
        {
            t = t[..n].trim_end();
            dinar = Some(d);
            break;
        }
    }
    let percent = t.strip_suffix(['%', '٪']);
    if let Some(r) = percent {
        t = r.trim_end();
    }
    let (v, after, grouped) = plain_number(t)?;
    let arabic = |d: &str| d.starts_with('د');
    let format = match (dinar, percent) {
        (Some(_), Some(_)) => return None,
        (Some(d), _) => {
            let sign = if arabic(d) { "د.ج" } else { "DA" };
            Some(money(sign, if after == 0 { 0 } else { 2 }))
        }
        (_, Some(_)) => Some(crate::format::with_decimals("0%", after.min(6))),
        _ if grouped => Some(crate::format::with_decimals("#,##0", after.min(6))),
        _ => None,
    };
    let v = sign * v;
    let v = if percent.is_some() {
        // 12.5 % is 0.125, not the nearest to a hundredth of 12.5.
        num::round(v / 100.0, after as i32 + 2, num::Way::Near)
    } else {
        v
    };
    Some((v, format))
}

/// The format of an amount in dinars.
pub fn money(sign: &str, decimals: usize) -> String {
    let n = crate::format::with_decimals("#,##0", decimals);
    alloc::format!("{n}\\ \"{sign}\"")
}

/// Digits with groups and a point: the value, the digits after the point,
/// and whether it was written in groups.
fn plain_number(s: &str) -> Option<(f64, usize, bool)> {
    if !s.starts_with(|c| digit(c).is_some() || matches!(c, ',' | '،' | '.' | '٫')) {
        return None;
    }
    let (body, power) = match s.find(['e', 'E']) {
        Some(i) => {
            let p = s[i + 1..].strip_prefix('+').unwrap_or(&s[i + 1..]);
            let digits = p.strip_prefix('-').unwrap_or(p);
            let ok = !digits.is_empty()
                && digits.len() < 4
                && digits.bytes().all(|b| b.is_ascii_digit());
            (&s[..i], ok.then_some(p)?)
        }
        None => (s, ""),
    };
    // The digits, and the marks between them.
    let mut parts: Vec<(char, String)> = Vec::new();
    let mut now = (' ', String::new());
    for c in body.chars() {
        match digit(c) {
            Some(d) => now.1.push(d),
            None => {
                let mark = match c {
                    ' ' | '\u{a0}' | '\u{202f}' | '\'' => ' ',
                    // The Arabic keyboard has one of its own.
                    ',' | '،' => ',',
                    '.' => '.',
                    '٫' => '!', // surely a point
                    '٬' => ' ',
                    _ => return None,
                };
                parts.push(core::mem::replace(&mut now, (mark, String::new())));
            }
        }
    }
    parts.push(now);
    let last = parts.len() - 1;
    let count = |m: char| parts[1..].iter().filter(|p| p.0 == m).count();
    // The point is the last mark, if it stands once; a space never is.
    let mark = parts[last].0;
    let point = last > 0 && mark != ' ' && count(mark) == 1;
    let whole = if point { &parts[..last] } else { &parts[..] };
    let grouped = whole.len() > 1;
    if grouped {
        let same = whole[1..]
            .iter()
            .all(|p| p.0 == whole[1].0 && p.1.len() == 3);
        let first = (1..=3).contains(&whole[0].1.len());
        // One comma or point is a point: 1,234 is a little over one.
        if !same || !first || whole[1].0 == '!' || (point && whole[1].0 == mark) {
            return None;
        }
    }
    let after = if point { parts[last].1.as_str() } else { "" };
    let mut text: String = whole.iter().map(|p| p.1.as_str()).collect();
    if text.is_empty() && after.is_empty() {
        return None;
    }
    let decimals = after.len();
    text.push('.');
    text.push_str(after);
    if !power.is_empty() {
        text.push('e');
        text.push_str(power);
    }
    let v: f64 = text.parse().ok()?;
    v.is_finite().then_some((v, decimals, grouped))
}

/// `27/12/2026`, `2026-12-27`, `27 ديسمبر 2026`, `14:30`, or both.
pub fn date_time(s: &str, year: i64) -> Option<(f64, Option<String>)> {
    let s: String = s.trim().chars().map(|c| digit(c).unwrap_or(c)).collect();
    if s.len() > 40 {
        return None;
    }
    if let Some((v, f)) = time(&s) {
        return Some((v, Some(f)));
    }
    if let Some((d, f)) = date(&s, year) {
        return Some((d as f64, Some(f.into())));
    }
    let (a, b) = s.rsplit_once([' ', 'T'])?;
    let ((d, f), (v, _)) = (date(a.trim(), year)?, time(b)?);
    let time = if v * 1440.0 == num::floor(v * 1440.0 + 1e-6) {
        "h:mm"
    } else {
        "h:mm:ss"
    };
    (v < 1.0).then(|| (d as f64 + v, Some(alloc::format!("{f} {time}"))))
}

fn date(s: &str, year: i64) -> Option<(i64, &'static str)> {
    let small = |p: &str, most: usize| {
        let ok = !p.is_empty() && p.len() <= most && p.bytes().all(|b| b.is_ascii_digit());
        ok.then(|| p.parse::<i64>().unwrap_or(0))
    };
    // A year of two digits is of this century up to 30 years from now.
    let full = |p: &str| {
        let y = small(p, 4)?;
        match p.len() {
            4 => Some(y),
            1 | 2 => {
                let y = year - year % 100 + y;
                Some(if y > year + 30 { y - 100 } else { y })
            }
            _ => None,
        }
    };
    let (d, m, y, f);
    let by_mark: Vec<&str> = s.split(['/', '-', '.']).map(str::trim).collect();
    let words: Vec<&str> = s.split_whitespace().collect();
    if let [a, b, c] = by_mark[..]
        && let Some(month) = small(b, 2)
    {
        // Points alone are not enough: 1.2.3 is a list's number.
        if s.contains('.') && c.len() != 4 {
            return None;
        }
        (y, m, d, f) = if a.len() == 4 {
            (small(a, 4)?, month, small(c, 2)?, "yyyy-mm-dd")
        } else {
            (full(c)?, month, small(a, 2)?, DATE)
        };
    } else if let [a, b] = by_mark[..]
        && s.contains('/')
    {
        (y, m, d, f) = match (small(a, 2), small(b, 2)) {
            (Some(a), Some(b)) => (year, b, a, DATE),
            (Some(a), None) => (small(b, 4).filter(|_| b.len() == 4)?, a, 1, "mm/yyyy"),
            _ => return None,
        };
    } else {
        let (a, b, c) = match words[..] {
            [a, b, c] => (a, b, Some(c)),
            [a, b] => (a, b, None),
            _ => return None,
        };
        m = i64::from(dates::month_of(b)?);
        d = small(a, 2)?;
        y = c.map_or(Some(year), full)?;
        f = "d mmmm yyyy";
    }
    let month = u32::try_from(m).ok().filter(|m| (1..=12).contains(m))?;
    let ok = (1900..=9999).contains(&y) && d >= 1 && d <= i64::from(dates::days_in(y, month));
    ok.then(|| (dates::number(y, month, d as u32), f))
}

fn time(s: &str) -> Option<(f64, String)> {
    let parts: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let read = |p: &str, most: u32| {
        let ok = (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
        p.parse::<u32>().ok().filter(|v| ok && *v < most)
    };
    let (h, m) = (read(parts[0], 10_000)?, read(parts[1], 60)?);
    let s = parts.get(2).map_or(Some(0), |p| read(p, 60))?;
    if parts[1].len() != 2 || parts.get(2).is_some_and(|p| p.len() != 2) {
        return None;
    }
    let f = match (h >= 24, parts.len()) {
        (true, 2) => "[h]:mm",
        (true, _) => "[h]:mm:ss",
        (_, 2) => "h:mm",
        _ => "h:mm:ss",
    };
    Some((f64::from(h * 3600 + m * 60 + s) / 86_400.0, f.into()))
}

/// A text used where a number is needed: `"12"+1`.
pub fn as_number(s: &str, year: i64) -> Option<f64> {
    number(s).or_else(|| date_time(s, year)).map(|n| n.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Option<f64> {
        match read(s, 2026) {
            Typed::Num(v, _) => Some(v),
            _ => None,
        }
    }

    fn f(s: &str) -> String {
        match read(s, 2026) {
            Typed::Num(_, f) => f.unwrap_or_default(),
            t => panic!("{s}: {t:?}"),
        }
    }

    #[test]
    fn numbers_as_people_write_them() {
        for (s, v) in [
            ("1200", 1200.0),
            ("1 234 567,89", 1234567.89),
            ("1234.5", 1234.5),
            ("1,234.5", 1234.5),
            ("1.234.567,8", 1234567.8),
            ("1,234,567", 1234567.0),
            ("1,5", 1.5),
            (",5", 0.5),
            ("-3", -3.0),
            ("−3", -3.0),
            ("+7", 7.0),
            ("١٢٣٫٥", 123.5),
            ("1500،75", 1500.75),
            ("12%", 0.12),
            ("12,5 %", 0.125),
            ("1500 DA", 1500.0),
            ("1 500,50 د.ج", 1500.5),
            ("-20دج", -20.0),
            ("1e3", 1000.0),
            ("2,5E-3", 0.0025),
            ("0021", 21.0),
        ] {
            assert_eq!(n(s), Some(v), "{s}");
        }
        for s in [
            "12 34", "1,23,456", "1.2.3", "12a", "-", "%", "DA", "1e", "1e5000", "1 2345",
            "1234 567", ".", "بند 1",
        ] {
            assert_eq!(n(s), None, "{s}");
        }
        assert_eq!(f("12,5%"), "0.0%");
        assert_eq!(f("1 234,50"), "#,##0.00");
        assert_eq!(f("1500 DA"), "#,##0\\ \"DA\"");
        assert_eq!(f("1500,5 دج"), "#,##0.00\\ \"د.ج\"");
        assert_eq!(f("12"), "");
    }

    #[test]
    fn dates_and_times() {
        let day = dates::number(2026, 12, 27) as f64;
        for s in [
            "27/12/2026",
            "27-12-26",
            "2026-12-27",
            "27/12",
            "27 ديسمبر 2026",
            "27 dec",
            "27.12.2026",
            "٢٧/١٢/٢٠٢٦",
        ] {
            assert_eq!(n(s), Some(day), "{s}");
        }
        assert_eq!(n("27/12/2026 18:00"), Some(day + 0.75));
        assert_eq!(n("12:00"), Some(0.5));
        assert_eq!(n("36:00"), Some(1.5));
        assert_eq!(f("36:00"), "[h]:mm");
        assert_eq!(n("1/1/80"), Some(dates::number(1980, 1, 1) as f64));
        for s in [
            "31/2/2026",
            "13/13/2026",
            "1/2/3/4",
            "12:60",
            "1:2",
            "12/2026/1",
            "2/x",
        ] {
            assert_eq!(n(s), None, "{s}");
        }
        assert_eq!(f("12/2026"), "mm/yyyy");
    }

    #[test]
    fn the_rest() {
        let r = |s| read(s, 2026);
        assert_eq!(r("'=1"), Typed::Text("=1".into()));
        assert_eq!(r("=A1"), Typed::Formula("A1".into()));
        assert_eq!(r("="), Typed::Text("=".into()));
        assert_eq!(r("vrai"), Typed::Bool(true));
        assert_eq!(r("#n/a"), Typed::Error(Error::NotThere));
        assert_eq!(r(" نص "), Typed::Text(" نص ".into()));
        assert_eq!(r(""), Typed::Nothing);
    }
}
