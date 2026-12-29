// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Dates as numbers: days since the start of 1900, the time as a part of a
//! day. Day 60 is the 29th of February 1900, which never was: every
//! spreadsheet counts it, and files depend on it.

use crate::num;

/// The languages months and days are named in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tongue {
    English,
    Arabic,
    French,
}

/// 9999-12-31.
pub const LAST: i64 = 2_958_465;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

/// Days since 1970-01-01 of a real date.
fn since_1970(y: i64, m: u32, d: u32) -> i64 {
    // Years from March, so that the leap day is the last.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let era = y.div_euclid(400);
    let of = y.rem_euclid(400);
    let day = (153 * i64::from(m) + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + of * 365 + of / 4 - of / 100 + day - 719_468
}

fn from_1970(days: i64) -> Date {
    let n = days + 719_468;
    let (era, n) = (n.div_euclid(146_097), n.rem_euclid(146_097));
    let of = (n - n / 1460 + n / 36_524 - n / 146_096) / 365;
    let day = n - (365 * of + of / 4 - of / 100);
    let m = (5 * day + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    Date {
        year: era * 400 + of + i64::from(month <= 2),
        month: month as u32,
        day: (day - (153 * m + 2) / 5 + 1) as u32,
    }
}

const START: i64 = 25_569; // 1970-01-01

/// The number of a real date.
pub fn number(y: i64, m: u32, d: u32) -> i64 {
    let n = since_1970(y, m, d) + START;
    if n <= 60 { n - 1 } else { n }
}

/// The date of a number, 0 to `LAST`.
pub fn date(n: i64) -> Option<Date> {
    match n {
        0 => Some(Date {
            year: 1900,
            month: 1,
            day: 0,
        }),
        60 => Some(Date {
            year: 1900,
            month: 2,
            day: 29,
        }),
        1..60 => Some(from_1970(n + 1 - START)),
        61..=LAST => Some(from_1970(n - START)),
        _ => None,
    }
}

pub fn days_in(y: i64, m: u32) -> u32 {
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    }
}

/// A date with a month or day beyond its end goes on into the next.
pub fn build(y: f64, m: f64, d: f64) -> Option<f64> {
    let whole = |v: f64| (v.abs() < 1e7).then(|| num::floor(v) as i64);
    let (y, m, d) = (whole(y)?, whole(m)?, whole(d)?);
    let y = if (0..1900).contains(&y) { y + 1900 } else { y };
    let y = y + (m - 1).div_euclid(12);
    let m = (m - 1).rem_euclid(12) as u32 + 1;
    if !(1899..=10_000).contains(&y) {
        return None;
    }
    let n = number(y, m, 1) + d - 1;
    (0..=LAST).contains(&n).then_some(n as f64)
}

/// The same day `by` months on, or that month's last.
pub fn months_on(n: i64, by: i64) -> Option<i64> {
    let d = date(n)?;
    let m = d.year * 12 + i64::from(d.month) - 1 + by;
    let (y, m) = (m.div_euclid(12), m.rem_euclid(12) as u32 + 1);
    let n = number(y, m, d.day.min(days_in(y, m)));
    ((1900..=9999).contains(&y) && n >= 0).then_some(n)
}

/// 0: Sunday.
pub fn weekday(n: i64) -> u32 {
    (n + 6).rem_euclid(7) as u32
}

/// Hours, minutes, seconds of a number's part of a day, and the thousandths.
pub fn time(v: f64) -> (u32, u32, u32, u32) {
    let ms = num::round((v - num::floor(v)) * 86_400_000.0, 0, num::Way::Near) as u64 % 86_400_000;
    let s = ms / 1000;
    (
        (s / 3600) as u32,
        (s / 60 % 60) as u32,
        (s % 60) as u32,
        (ms % 1000) as u32,
    )
}

pub fn month_name(m: u32, t: Tongue) -> &'static str {
    const AR: [&str; 12] = [
        "جانفي",
        "فيفري",
        "مارس",
        "أفريل",
        "ماي",
        "جوان",
        "جويلية",
        "أوت",
        "سبتمبر",
        "أكتوبر",
        "نوفمبر",
        "ديسمبر",
    ];
    const FR: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    const EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let i = (m.clamp(1, 12) - 1) as usize;
    match t {
        Tongue::Arabic => AR[i],
        Tongue::French => FR[i],
        Tongue::English => EN[i],
    }
}

/// `short`: three letters (Arabic has none shorter).
pub fn month_short(m: u32, t: Tongue) -> &'static str {
    const FR: [&str; 12] = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ];
    match t {
        Tongue::Arabic => month_name(m, t),
        Tongue::French => FR[(m.clamp(1, 12) - 1) as usize],
        Tongue::English => &month_name(m, t)[..3],
    }
}

pub fn day_name(d: u32, t: Tongue) -> &'static str {
    const AR: [&str; 7] = [
        "الأحد",
        "الاثنين",
        "الثلاثاء",
        "الأربعاء",
        "الخميس",
        "الجمعة",
        "السبت",
    ];
    const FR: [&str; 7] = [
        "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
    ];
    const EN: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let i = (d % 7) as usize;
    match t {
        Tongue::Arabic => AR[i],
        Tongue::French => FR[i],
        Tongue::English => EN[i],
    }
}

/// The month a text names, in any of the three languages, or as in the
/// East (`ديسمبر`, `كانون الأول`, `يناير`).
pub fn month_of(s: &str) -> Option<u32> {
    let s = s.trim_end_matches('.').to_lowercase();
    if s.chars().count() < 3 {
        return None;
    }
    const EAST: [&str; 12] = [
        "يناير",
        "فبراير",
        "مارس",
        "أبريل",
        "مايو",
        "يونيو",
        "يوليو",
        "أغسطس",
        "سبتمبر",
        "أكتوبر",
        "نوفمبر",
        "ديسمبر",
    ];
    (1..=12).find(|&m| {
        let is = |t| {
            month_name(m, t).to_lowercase() == s
                || month_short(m, t).trim_end_matches('.').to_lowercase() == s
        };
        is(Tongue::English) || is(Tongue::French) || is(Tongue::Arabic) || EAST[m as usize - 1] == s
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_dates_go_there_and_back() {
        assert_eq!(number(1900, 1, 1), 1);
        assert_eq!(number(1900, 2, 28), 59);
        assert_eq!(number(1900, 3, 1), 61);
        assert_eq!(number(2026, 12, 27), 46_383);
        assert_eq!(number(9999, 12, 31), LAST);
        for n in (1..=LAST).filter(|n| n % 7 == 0 || *n < 800) {
            let d = date(n).unwrap();
            assert!(n == 60 || number(d.year, d.month, d.day) == n, "{n}");
            assert!(n == 60 || d.day <= days_in(d.year, d.month));
        }
        assert_eq!(weekday(46_383), 0); // a Sunday
        assert_eq!(date(-1), None);
        assert_eq!(date(LAST + 1), None);
    }

    #[test]
    fn months_go_on() {
        let jan31 = number(2027, 1, 31);
        assert_eq!(months_on(jan31, 1), Some(number(2027, 2, 28)));
        assert_eq!(months_on(jan31, -11), Some(number(2026, 2, 28)));
        assert_eq!(build(2026.0, 14.0, 0.0), Some(number(2027, 1, 31) as f64));
        assert_eq!(build(126.0, 1.0, 1.0), Some(number(2026, 1, 1) as f64));
        assert_eq!(build(1e300, 1.0, 1.0), None);
        assert_eq!(time(0.999_999_999_9), (0, 0, 0, 0));
        assert_eq!(time(46_383.604_166_666_67), (14, 30, 0, 0));
        for w in ["ديسمبر", "Décembre", "dec", "déc."] {
            assert_eq!(month_of(w), Some(12), "{w}");
        }
        assert_eq!(month_of("جويلية"), Some(7));
        assert_eq!(month_of("ma"), None);
    }
}
