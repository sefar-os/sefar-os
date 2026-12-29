// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How a value looks: the codes of spreadsheet files (`#,##0.00`,
//! `dd/mm/yyyy`), read and followed.

use crate::dates::{self, Tongue};
use crate::num::{self, Way};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// What stands between the parts of a number, and the language of months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub point: char,
    /// Between thousands.
    pub group: char,
    pub tongue: Tongue,
}

impl Local {
    /// As in Algeria: `1 234 567,89`.
    pub const fn here(tongue: Tongue) -> Local {
        Local {
            point: ',',
            group: '\u{a0}',
            tongue,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::enum_variant_names)]
enum Part {
    /// A digit's place: `0`, `#` or `?`.
    Digit(char),
    Point,
    Percent,
    /// The power's sign is always shown (`E+`); its least digits.
    Power(bool, u8),
    /// From this byte of the section's text to that one.
    Text(u32, u32),
    Year(u8),
    Month(u8),
    Day(u8),
    Hour(u8),
    Minute(u8),
    Second(u8),
    /// Parts of a second: so many digits.
    Part(u8),
    /// `[h]`, `[m]`, `[s]`: all of them.
    Hours(u8),
    Minutes(u8),
    Seconds(u8),
    /// `AM/PM`, or `A/P`.
    Half(bool),
    /// The text itself (`@`).
    Whole,
    /// As a number is shown without a format.
    General,
    /// `/` of a fraction.
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Number,
    Date,
    Text,
    General,
}

#[derive(Clone, Debug, PartialEq)]
struct Section {
    kind: Kind,
    parts: Vec<Part>,
    text: String,
    color: Option<u32>,
    /// `[>=100]`: the sign as -1, 0, 1 bits, and the number.
    when: Option<(u8, f64)>,
    /// Places before and after the point.
    before: usize,
    after: usize,
    grouped: bool,
    /// Thousands taken away (`0,` shows thousands).
    down: i32,
    percent: i32,
    tongue: Option<Tongue>,
}

/// A code, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    sections: Vec<Section>,
}

/// What a value shows as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    /// The format gives it a colour of its own (`[Red]`).
    pub color: Option<u32>,
}

const LESS: u8 = 1;
const SAME: u8 = 2;
const MORE: u8 = 4;

fn section(code: &str) -> Section {
    let mut s = Section {
        kind: Kind::Number,
        parts: Vec::new(),
        text: String::new(),
        color: None,
        when: None,
        before: 0,
        after: 0,
        grouped: false,
        down: 0,
        percent: 0,
        tongue: None,
    };
    fn text(s: &mut Section, c: char) {
        let from = s.text.len() as u32;
        s.text.push(c);
        let to = s.text.len() as u32;
        match s.parts.last_mut() {
            Some(Part::Text(_, end)) if *end == from => *end = to,
            _ => s.parts.push(Part::Text(from, to)),
        }
    }
    let (mut i, mut point, mut dated, mut power) = (0, false, false, false);
    while let Some(c) = code[i..].chars().next() {
        let rest = &code[i..];
        let same = rest
            .chars()
            .take_while(|x| x.eq_ignore_ascii_case(&c))
            .count();
        i += c.len_utf8();
        let run = same.min(9) as u8;
        match c {
            '"' => {
                let end = code[i..].find('"').map_or(code.len(), |n| i + n);
                code[i..end].chars().for_each(|c| text(&mut s, c));
                i = (end + 1).min(code.len());
            }
            '\\' => {
                if let Some(c) = code[i..].chars().next() {
                    text(&mut s, c);
                    i += c.len_utf8();
                }
            }
            // A space as wide as a letter; a letter to fill the cell with.
            '_' | '*' => {
                if let Some(x) = code[i..].chars().next() {
                    i += x.len_utf8();
                    if c == '_' {
                        text(&mut s, ' ');
                    }
                }
            }
            '[' => {
                let end = code[i..].find(']').map_or(code.len(), |n| i + n);
                let inner = &code[i..end];
                i = (end + 1).min(code.len());
                bracket(&mut s, inner, &mut dated, text);
            }
            '0' | '#' | '?' => {
                if power {
                    if let Some(Part::Power(_, n)) = s.parts.last_mut() {
                        *n = n.saturating_add(1);
                    }
                    continue;
                }
                if dated && point {
                    // `ss.00`
                    if let Some(Part::Point) = s.parts.last() {
                        s.parts.pop();
                        s.parts.push(Part::Part(0));
                    }
                    if let Some(Part::Part(n)) = s.parts.last_mut() {
                        *n = (*n + 1).min(3);
                    }
                    continue;
                }
                s.parts.push(Part::Digit(c));
                if point {
                    s.after += 1;
                } else {
                    s.before += 1;
                }
            }
            '.' if !point => {
                point = true;
                s.parts.push(Part::Point);
            }
            ',' if s.before > 0 => {
                // Between places it groups; after the last it divides.
                if code[i..].starts_with(['0', '#', '?']) && !point {
                    s.grouped = true;
                } else {
                    s.down += 1;
                }
            }
            '%' => {
                s.percent += 1;
                s.parts.push(Part::Percent);
            }
            'E' | 'e' if !dated && s.before > 0 && code[i..].starts_with(['+', '-']) => {
                s.parts.push(Part::Power(code[i..].starts_with('+'), 0));
                i += 1;
                power = true;
            }
            'G' | 'g'
                if rest.len() >= 7
                    && rest.is_char_boundary(7)
                    && rest[..7].eq_ignore_ascii_case("general") =>
            {
                s.parts.push(Part::General);
                i += 6;
            }
            'A' | 'a' if starts(rest, "AM/PM") => {
                s.parts.push(Part::Half(true));
                dated = true;
                i += 4;
            }
            'A' | 'a' if starts(rest, "A/P") => {
                s.parts.push(Part::Half(false));
                dated = true;
                i += 2;
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                s.parts.push(match c.to_ascii_lowercase() {
                    'y' => Part::Year(run),
                    'm' => Part::Month(run),
                    'd' => Part::Day(run),
                    'h' => Part::Hour(run),
                    _ => Part::Second(run),
                });
                dated = true;
                point = false;
                i += same - 1;
            }
            '@' => s.parts.push(Part::Whole),
            '/' if s.before > 0 && !dated && !point => s.parts.push(Part::Over),
            c => text(&mut s, c),
        }
    }
    minutes(&mut s.parts);
    s.kind = if dated {
        Kind::Date
    } else if s.parts.contains(&Part::Whole) {
        Kind::Text
    } else if s.parts.contains(&Part::General) {
        Kind::General
    } else {
        Kind::Number
    };
    s
}

fn starts(s: &str, with: &str) -> bool {
    s.get(..with.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(with))
}

/// What stands in `[ ]`.
fn bracket(s: &mut Section, inner: &str, dated: &mut bool, text: fn(&mut Section, char)) {
    let low = inner.to_ascii_lowercase();
    const COLORS: [(&str, u32); 8] = [
        ("black", 0),
        ("red", 0xc0_1c28),
        ("blue", 0x001c_5fd6),
        ("green", 0x001b_7f3b),
        ("white", 0xff_ffff),
        ("yellow", 0xb5_8900),
        ("magenta", 0xa3_2cc4),
        ("cyan", 0x0b_7285),
    ];
    if let Some((_, c)) = COLORS.iter().find(|(n, _)| *n == low) {
        s.color = Some(*c);
    } else if let Some(rest) = inner.strip_prefix('$') {
        // `[$د.ج-1401]`: a sign, and a language.
        let (sign, language) = rest.rsplit_once('-').unwrap_or((rest, ""));
        sign.chars().for_each(|c| text(s, c));
        s.tongue = match u32::from_str_radix(language, 16).unwrap_or(0) & 0x3ff {
            0x01 => Some(Tongue::Arabic),
            0x0c => Some(Tongue::French),
            0x09 => Some(Tongue::English),
            _ => None,
        };
    } else if let Some(c) = low.chars().next().filter(|c| "hms".contains(*c))
        && low.chars().all(|x| x == c)
    {
        let n = low.len().min(9) as u8;
        s.parts.push(match c {
            'h' => Part::Hours(n),
            'm' => Part::Minutes(n),
            _ => Part::Seconds(n),
        });
        *dated = true;
    } else {
        let n = low.find(|c| !"<>=".contains(c)).unwrap_or(low.len());
        let how = match &low[..n] {
            "<" => LESS,
            "<=" => LESS | SAME,
            ">" => MORE,
            ">=" => MORE | SAME,
            "=" => SAME,
            "<>" => LESS | MORE,
            _ => return,
        };
        if let Ok(v) = low[n..].trim().parse() {
            s.when = Some((how, v));
        }
    }
}

/// `m` after hours or before seconds means minutes.
fn minutes(parts: &mut [Part]) {
    let is_time = |p: &Part| !matches!(p, Part::Text(..) | Part::Point);
    for i in 0..parts.len() {
        let Part::Month(n @ 1..=2) = parts[i] else {
            continue;
        };
        let before = parts[..i].iter().rev().find(|p| is_time(p));
        let after = parts[i + 1..].iter().find(|p| is_time(p));
        if matches!(before, Some(Part::Hour(_) | Part::Hours(_)))
            || matches!(after, Some(Part::Second(_) | Part::Seconds(_)))
        {
            parts[i] = Part::Minute(n);
        }
    }
}

/// A code as people here write it (`# ##0,00`, `jj/mm/aaaa`), as files do.
fn as_in_files(code: &str) -> String {
    let mut c: String = code.into();
    if !c.contains('"') && !c.contains('[') {
        let has = |s: &str, l: [char; 2]| s.contains(l);
        if has(&c, ['j', 'J']) && !has(&c, ['d', 'D']) {
            c = c.replace(['j', 'J'], "d");
            c = c.replace(['a', 'A'], "y");
        }
        let comma = c
            .rfind(',')
            .filter(|i| *i > 0 && c.as_bytes()[i - 1] == b'0');
        if let Some(i) = comma
            && !c.contains('.')
            && c[i + 1..].starts_with(['0', '#'])
        {
            c.replace_range(i..i + 1, ".");
        }
        for space in [' ', '\u{a0}', '\u{202f}'] {
            c = c.replace(&format!("#{space}##0"), "#,##0");
        }
    }
    c
}

impl Format {
    /// Read a code; any text is one.
    pub fn new(code: &str) -> Format {
        let mut sections = Vec::new();
        let (mut from, mut quoted, mut escaped) = (0, false, false);
        for (i, c) in code.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' if !quoted => escaped = true,
                '"' => quoted = !quoted,
                ';' if !quoted => {
                    sections.push(section(&code[from..i]));
                    from = i + 1;
                }
                _ => {}
            }
            if sections.len() == 3 {
                break;
            }
        }
        sections.push(section(&code[from..]));
        Format { sections }
    }

    /// For `TEXT`: the code may be written as people here do.
    pub fn typed(code: &str) -> Format {
        Format::new(&as_in_files(code))
    }

    pub fn is_date(&self) -> bool {
        self.sections[0].kind == Kind::Date
    }

    /// A date with a time, or a time alone.
    pub fn has_time(&self) -> bool {
        self.sections[0].parts.iter().any(|p| {
            matches!(
                p,
                Part::Hour(_)
                    | Part::Minute(_)
                    | Part::Second(_)
                    | Part::Hours(_)
                    | Part::Minutes(_)
                    | Part::Seconds(_)
            )
        })
    }

    pub fn has_day(&self) -> bool {
        self.sections[0]
            .parts
            .iter()
            .any(|p| matches!(p, Part::Year(_) | Part::Month(_) | Part::Day(_)))
    }

    pub fn is_percent(&self) -> bool {
        self.sections[0].percent > 0
    }

    /// Numbers are kept as typed (`@`).
    pub fn is_text(&self) -> bool {
        self.sections[0].kind == Kind::Text
    }

    pub fn is_general(&self) -> bool {
        self.sections[0].kind == Kind::General
    }

    /// Digits after the point.
    pub fn decimals(&self) -> usize {
        self.sections[0].after
    }

    pub fn text(&self, t: &str) -> Shown {
        // The fourth section, or one that has only the text.
        let s = match (self.sections.get(3), &self.sections[..]) {
            (Some(s), _) => s,
            (_, [s]) | (_, [.., s]) if s.kind == Kind::Text => s,
            _ => {
                return Shown {
                    text: t.into(),
                    color: None,
                };
            }
        };
        let mut out = String::new();
        for p in &s.parts {
            match p {
                Part::Whole | Part::General => out.push_str(t),
                Part::Text(a, b) => out.push_str(&s.text[*a as usize..*b as usize]),
                _ => {}
            }
        }
        Shown {
            text: out,
            color: s.color,
        }
    }

    /// `v` as it shows; none: this format has no way to show it (a date
    /// before 1900), and the cell is filled with `#`.
    pub fn number(&self, v: f64, l: Local) -> Option<Shown> {
        let meets = |s: &Section| {
            s.when.is_some_and(|(how, n)| {
                let is = if v < n {
                    LESS
                } else if v > n {
                    MORE
                } else {
                    SAME
                };
                how & is != 0
            })
        };
        let all = &self.sections;
        let numbers = &all[..all.len().min(3)];
        // Its sign is shown by its section, when that is one for it.
        let (s, own) = if numbers.iter().any(|s| s.when.is_some()) {
            let found = numbers.iter().position(meets);
            let last = numbers.len() - 1;
            let n = found.unwrap_or(last);
            (&numbers[n], n > 0 && v < 0.0 && numbers.len() > 1)
        } else {
            match numbers {
                [a] => (a, false),
                [_, b, ..] if v < 0.0 => (b, true),
                [_, _, c] if v == 0.0 => (c, false),
                [a, ..] => (a, false),
                [] => return None,
            }
        };
        let v = if own { v.abs() } else { v };
        let text = match s.kind {
            Kind::Text | Kind::General => {
                let mut out = String::new();
                for p in &s.parts {
                    match p {
                        Part::Whole => out.push_str(&plain(v, l)),
                        Part::General => out.push_str(&general(v, l)),
                        Part::Percent => out.push('%'),
                        Part::Text(a, b) => out.push_str(&s.text[*a as usize..*b as usize]),
                        _ => {}
                    }
                }
                out
            }
            Kind::Date => s.date(v, l)?,
            Kind::Number => s.number(v, l),
        };
        Some(Shown {
            text,
            color: s.color,
        })
    }
}

impl Section {
    fn number(&self, v: f64, l: Local) -> String {
        if self.parts.contains(&Part::Over) {
            return self.fraction(v, l);
        }
        let mut a = v.abs() * num::ten(2 * self.percent) / num::ten(3 * self.down);
        let mut power = 0;
        let has_power = self.parts.iter().any(|p| matches!(p, Part::Power(..)));
        if has_power && a != 0.0 {
            // As many digits before the point as there are places.
            let step = self.before.max(1) as i32;
            power = num::floor(num::log10(a)) as i32;
            power = power.div_euclid(step) * step;
            a /= num::ten(power);
            if num::round(a, self.after as i32, Way::Near) >= num::ten(step) {
                a /= num::ten(step);
                power += step;
            }
        }
        let after = self.after.min(30);
        let digits = format!("{:.*}", after, num::round(a, after as i32, Way::Near));
        let (whole, rest) = digits.split_once('.').unwrap_or((&digits, ""));
        let whole = if whole == "0" { "" } else { whole };
        let nothing = whole.is_empty() && rest.bytes().all(|b| b == b'0');
        // Digits after the point that `#` leaves out.
        let marks: Vec<char> = self
            .parts
            .iter()
            .skip_while(|p| **p != Part::Point)
            .filter_map(|p| match p {
                Part::Digit(c) => Some(*c),
                _ => None,
            })
            .collect();
        let mut shown = rest.len();
        while shown > 0 && rest.as_bytes()[shown - 1] == b'0' && marks.get(shown - 1) == Some(&'#')
        {
            shown -= 1;
        }
        let mut out = String::new();
        if v < 0.0 && !nothing {
            out.push('-');
        }
        let (mut place, mut past, mut n) = (0usize, false, 0usize);
        // The digit `to_go` places before the point.
        let put = |out: &mut String, to_go: usize, d: char| {
            out.push(d);
            if self.grouped && to_go > 0 && to_go.is_multiple_of(3) {
                out.push(l.group);
            }
        };
        let digit = |to_go: usize| {
            let i = whole.len().checked_sub(to_go + 1)?;
            Some(whole.as_bytes()[i] as char)
        };
        for p in &self.parts {
            match p {
                Part::Digit(c) if !past => {
                    if place == 0 {
                        // Digits there are no places for.
                        for to_go in (self.before..whole.len()).rev() {
                            put(&mut out, to_go, digit(to_go).unwrap_or('0'));
                        }
                    }
                    let to_go = self.before - 1 - place;
                    match (digit(to_go), c) {
                        (Some(d), _) => put(&mut out, to_go, d),
                        (None, '0') => put(&mut out, to_go, '0'),
                        (None, '?') => out.push('\u{a0}'),
                        _ => {}
                    }
                    place += 1;
                }
                Part::Digit(_) => {
                    if n < shown {
                        out.push(rest.as_bytes()[n] as char);
                    }
                    n += 1;
                }
                Part::Point => {
                    if self.before == 0 && !whole.is_empty() {
                        out.push_str(whole);
                    }
                    past = true;
                    if shown > 0 || self.after == 0 || marks.contains(&'0') {
                        out.push(l.point);
                    }
                }
                Part::Percent => out.push('%'),
                Part::Power(sign, least) => {
                    let _ = write!(
                        out,
                        "E{}",
                        if power < 0 {
                            "-"
                        } else if *sign {
                            "+"
                        } else {
                            ""
                        }
                    );
                    let _ = write!(out, "{:0w$}", power.abs(), w = usize::from(*least));
                }
                Part::Text(a, b) => out.push_str(&self.text[*a as usize..*b as usize]),
                _ => {}
            }
        }
        out
    }

    /// `# ?/?`: the nearest fraction with a number so long below.
    fn fraction(&self, v: f64, l: Local) -> String {
        let over = self
            .parts
            .iter()
            .position(|p| *p == Part::Over)
            .unwrap_or(0);
        let places = self.parts[over..]
            .iter()
            .filter(|p| matches!(p, Part::Digit(_)))
            .count()
            .clamp(1, 3);
        let mixed = self.before > 2 * places
            || self.parts[..over].iter().any(|p| matches!(p, Part::Text(a, b) if self.text[*a as usize..*b as usize].contains(' ')));
        let a = v.abs();
        let whole = if mixed { num::floor(a) } else { 0.0 };
        let rest = a - whole;
        let most = [9, 99, 999][places - 1];
        let mut best = (0.0, 1, f64::INFINITY);
        for d in 1..=most {
            let n = num::round(rest * f64::from(d), 0, Way::Near);
            let off = (rest - n / f64::from(d)).abs();
            if off < best.2 - 1e-12 {
                best = (n, d, off);
            }
        }
        let (mut n, d, _) = best;
        let mut whole = whole;
        if mixed && n == f64::from(d) {
            whole += 1.0;
            n = 0.0;
        }
        let mut out = String::from(if v < 0.0 { "-" } else { "" });
        if n == 0.0 {
            out.push_str(&plain(whole, l));
        } else {
            if whole > 0.0 {
                out.push_str(&plain(whole, l));
                out.push(' ');
            }
            let _ = write!(out, "{n}/{d}");
        }
        out
    }

    fn date(&self, v: f64, l: Local) -> Option<String> {
        let t = self.tongue.unwrap_or(l.tongue);
        let part = self.parts.iter().find_map(|p| match p {
            Part::Part(n) => Some(u32::from(*n)),
            _ => None,
        });
        // Rounded to the smallest part shown.
        let unit = 86_400.0 * f64::from(10u32.pow(part.unwrap_or(0)));
        let all = num::round(v * unit, 0, Way::Near);
        if !(0.0..=(dates::LAST + 1) as f64 * unit).contains(&all) || v < 0.0 {
            return None;
        }
        let per = i64::from(10u32.pow(part.unwrap_or(0)));
        let all = all as i64;
        let (secs, frac) = (all / per, all % per);
        let (day, s) = (secs / 86_400, secs % 86_400);
        let d = dates::date(day)?;
        let half = self.parts.iter().any(|p| matches!(p, Part::Half(_)));
        let h = s / 3600;
        let shown_h = if half { (h + 11) % 12 + 1 } else { h };
        let mut out = String::new();
        for p in &self.parts {
            let (v, n) = match *p {
                Part::Year(n) if n <= 2 => (d.year % 100, 2),
                Part::Year(_) => (d.year, 4),
                Part::Month(n @ 1..=2) => (i64::from(d.month), n),
                Part::Day(n @ 1..=2) => (i64::from(d.day), n),
                Part::Hour(n) => (shown_h, n.min(2)),
                Part::Minute(n) => (s / 60 % 60, n.min(2)),
                Part::Second(n) => (s % 60, n.min(2)),
                Part::Hours(n) => (secs / 3600, n),
                Part::Minutes(n) => (secs / 60, n),
                Part::Seconds(n) => (secs, n),
                Part::Part(n) => {
                    out.push(l.point);
                    (frac, n)
                }
                _ => {
                    out.push_str(match *p {
                        Part::Month(3) => dates::month_short(d.month, t),
                        Part::Month(5) => {
                            let m = dates::month_name(d.month, t);
                            &m[..m.chars().next().map_or(0, char::len_utf8)]
                        }
                        Part::Month(_) => dates::month_name(d.month, t),
                        Part::Day(3) if t == Tongue::English => {
                            &dates::day_name(dates::weekday(day), t)[..3]
                        }
                        Part::Day(_) => dates::day_name(dates::weekday(day), t),
                        Part::Half(long) => match (h < 12, long, t) {
                            (true, _, Tongue::Arabic) => "ص",
                            (false, _, Tongue::Arabic) => "م",
                            (true, true, _) => "AM",
                            (false, true, _) => "PM",
                            (true, false, _) => "A",
                            (false, false, _) => "P",
                        },
                        Part::Text(a, b) => &self.text[a as usize..b as usize],
                        _ => "",
                    });
                    continue;
                }
            };
            let _ = write!(out, "{v:0w$}", w = usize::from(n));
        }
        Some(out)
    }
}

/// The digits of `v` rounded to `digits` of them, and the power of ten of
/// the first.
fn digits(v: f64, digits: usize) -> (String, i32) {
    let s = format!("{:.14e}", v.abs());
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let mut e = e.parse().unwrap_or(0);
    let mut d: Vec<u8> = m.bytes().filter(|c| *c != b'.').collect();
    // From the digits a person reads: a five goes up.
    if digits < d.len() {
        let up = d[digits] >= b'5';
        d.truncate(digits);
        if up {
            let nines = d.iter().rev().take_while(|c| **c == b'9').count();
            d.truncate(digits - nines);
            match d.last_mut() {
                Some(c) => *c += 1,
                None => {
                    d.push(b'1');
                    e += 1;
                }
            }
        }
    }
    while d.len() > 1 && d.last() == Some(&b'0') {
        d.pop();
    }
    (d.into_iter().map(char::from).collect(), e)
}

fn with_power(d: &str, e: i32, l: Local, out: &mut String) {
    out.push_str(&d[..1]);
    if d.len() > 1 {
        out.push(l.point);
        out.push_str(&d[1..]);
    }
    let _ = write!(out, "E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
}

fn without_power(d: &str, e: i32, l: Local, out: &mut String) {
    if e < 0 {
        out.push('0');
        out.push(l.point);
        (1..-e).for_each(|_| out.push('0'));
        out.push_str(d);
    } else {
        let n = e as usize + 1;
        for i in 0..n {
            out.push(d.as_bytes().get(i).map_or('0', |b| *b as char));
        }
        if d.len() > n {
            out.push(l.point);
            out.push_str(&d[n..]);
        }
    }
}

/// A number with all the 15 digits that count: in the formula bar, and
/// joined to a text.
pub fn plain(v: f64, l: Local) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let mut out = String::from(if v < 0.0 { "-" } else { "" });
    let (d, e) = digits(v, 15);
    if (-9..21).contains(&e) {
        without_power(&d, e, l, &mut out);
    } else {
        with_power(&d, e, l, &mut out);
    }
    out
}

/// A number in a cell without a format: at most 11 letters.
pub fn general(v: f64, l: Local) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let mut out = String::from(if v < 0.0 { "-" } else { "" });
    let (_, e) = digits(v, 15);
    if (-4..11).contains(&e) {
        // As many digits as there is room for beside the point.
        let room = if e >= 0 { 10 } else { 10 + e };
        let (d, e) = if e == 10 {
            digits(v, 11)
        } else {
            digits(v, room as usize)
        };
        if e < 11 {
            without_power(&d, e, l, &mut out);
            return out;
        }
    }
    let (d, e) = digits(v, 6);
    with_power(&d, e, l, &mut out);
    out
}

/// The codes files know by a number.
pub fn standard(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 => "#,##0;-#,##0",
        7 | 8 => "#,##0.00;-#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => DATE,
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "dd/mm/yyyy h:mm",
        37 => "#,##0;(#,##0)",
        38 => "#,##0;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        41 | 42 => "#,##0;-#,##0;\"-\"",
        43 | 44 => "#,##0.00;-#,##0.00;\"-\"",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

pub const DATE: &str = "dd/mm/yyyy";

/// `code` with that many digits after the point.
pub fn with_decimals(code: &str, n: usize) -> String {
    let end = format!("{}{}", if n > 0 { "." } else { "" }, "0".repeat(n));
    let code = if code.eq_ignore_ascii_case("general") {
        "0"
    } else {
        code
    };
    let mut out = String::new();
    let (mut quoted, mut done, mut skip) = (false, false, false);
    let mut chars = code.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if quoted || skip {
            skip = false;
            quoted ^= c == '"' && quoted;
            out.push(c);
            continue;
        }
        match c {
            '"' => quoted = true,
            '\\' => skip = true,
            ';' => done = false,
            '.' if !done => {
                while chars
                    .next_if(|(_, c)| matches!(c, '0' | '#' | '?'))
                    .is_some()
                {}
                out.push_str(&end);
                done = true;
                continue;
            }
            // The last place before the point.
            '0' if !done && !code[i + 1..].starts_with(['0', '#', '?', ',', '.']) => {
                out.push('0');
                out.push_str(&end);
                done = true;
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AR: Local = Local {
        point: ',',
        group: ' ',
        tongue: Tongue::Arabic,
    };
    const EN: Local = Local {
        point: '.',
        group: ',',
        tongue: Tongue::English,
    };

    #[test]
    fn numbers_follow_their_codes() {
        // Checked against LibreOffice (tests/known.rs compares the rest).
        for (code, v, want) in [
            ("0", 2.5, "3"),
            ("0.00", 2.675, "2.68"),
            ("#,##0.00", 1234567.891, "1,234,567.89"),
            ("#,##0.00", -0.001, "0.00"),
            ("#,##0", 999.5, "1,000"),
            ("#,##0", 0.0, "0"),
            ("#", 0.0, ""),
            ("#.##", 12.5, "12.5"),
            ("0000", 42.0, "0042"),
            ("0,000", 42.0, "0,042"),
            ("0.0#", 3.0, "3.0"),
            ("0%", 0.256, "26%"),
            ("0.0%", 0.2564, "25.6%"),
            ("0.00E+00", 12345.0, "1.23E+04"),
            ("##0.0E+0", 12345.0, "12.3E+3"),
            ("0.00E+00", 0.000999999, "1.00E-03"),
            ("#,##0,", 1234567.0, "1,235"),
            ("0.0,,\" M\"", 12500000.0, "12.5 M"),
            ("#,##0.00\\ \"DA\"", -1500.0, "-1,500.00 DA"),
            ("#,##0;(#,##0)", -1500.0, "(1,500)"),
            ("0;-0;\"none\"", 0.0, "none"),
            ("[>=100]\"big\";\"small\"", 100.0, "big"),
            ("[>=100]\"big\";\"small\"", 99.0, "small"),
            ("00-00-00", 123456.0, "12-34-56"),
            ("# ?/?", 1.5, "1 1/2"),
            ("# ??/??", 0.3125, "5/16"),
            ("General", 1234.5, "1234.5"),
            ("[$DA-40C] 0", 5.0, "DA 5"),
        ] {
            let got = Format::new(code).number(v, EN).unwrap().text;
            assert_eq!(got, want, "{code} of {v}");
        }
        let f = Format::new("#,##0.00 [$د.ج-1401]");
        assert_eq!(f.number(1234567.891, AR).unwrap().text, "1 234 567,89 د.ج");
        assert_eq!(
            Format::new("0;[Red]-0").number(-3.0, EN).unwrap().color,
            Some(0xc0_1c28)
        );
    }

    #[test]
    fn dates_follow_their_codes() {
        let v = 46_383.604_212_962_96; // 2026-12-27 14:30:04
        for (code, l, want) in [
            ("dd/mm/yyyy", EN, "27/12/2026"),
            ("d-mmm-yy", EN, "27-Dec-26"),
            ("dddd d mmmm yyyy", AR, "الأحد 27 ديسمبر 2026"),
            ("[$-40C]dddd d mmmm", EN, "dimanche 27 décembre"),
            ("h:mm", EN, "14:30"),
            ("hh:mm:ss", EN, "14:30:04"),
            ("h:mm AM/PM", EN, "2:30 PM"),
            ("mm:ss", EN, "30:04"),
            ("dd/mm/yyyy h:mm", EN, "27/12/2026 14:30"),
            ("[h]:mm", EN, "1113206:30"),
            ("mm:ss.0", EN, "30:04.0"),
        ] {
            assert_eq!(Format::new(code).number(v, l).unwrap().text, want, "{code}");
        }
        assert_eq!(Format::new("[h]:mm").number(1.5, EN).unwrap().text, "36:00");
        assert_eq!(Format::new("dd/mm/yyyy").number(-1.0, EN), None);
        assert_eq!(Format::new("dd/mm/yyyy").number(1e12, EN), None);
        assert!(Format::new("[h]:mm").has_time() && !Format::new("yyyy").has_time());
    }

    #[test]
    fn numbers_without_a_format() {
        for (v, want) in [
            (0.0, "0"),
            (1.0 / 3.0, "0.333333333"),
            (0.1 + 0.2, "0.3"),
            (1234567.891, "1234567.891"),
            (12345678901.0, "12345678901"),
            (123456789012.0, "1.23457E+11"),
            (99999999999.6, "1E+11"),
            (0.0001234, "0.0001234"),
            (0.00001234, "1.234E-05"),
            (-2.0 / 3.0, "-0.666666667"),
            (1234567890.5, "1234567891"),
            (1e300, "1E+300"),
        ] {
            assert_eq!(general(v, EN), want);
        }
        for (v, want) in [
            (1.0 / 3.0, "0.333333333333333"),
            (0.1 + 0.2, "0.3"),
            (123456789012345680.0, "123456789012346000"),
            (1e21, "1E+21"),
            (1e-10, "1E-10"),
            (0.00001, "0.00001"),
        ] {
            assert_eq!(plain(v, EN), want);
        }
    }

    #[test]
    fn codes_as_people_type_them() {
        let t = |c: &str, v: f64| Format::typed(c).number(v, AR).unwrap().text;
        assert_eq!(t("# ##0,00", 1234.5), "1 234,50");
        assert_eq!(t("0,0", 1.25), "1,3");
        assert_eq!(t("#,##0", 1234.5), "1 235");
        assert_eq!(t("jj/mm/aaaa", 46_383.0), "27/12/2026");
        assert_eq!(with_decimals("#,##0.00 \"D.A\"", 0), "#,##0 \"D.A\"");
        assert_eq!(with_decimals("#,##0", 3), "#,##0.000");
        assert_eq!(with_decimals("0%", 1), "0.0%");
        assert_eq!(with_decimals("General", 2), "0.00");
        assert_eq!(with_decimals("0.0;-0.0", 2), "0.00;-0.00");
        assert_eq!(Format::new("@").text("a").text, "a");
        assert_eq!(Format::new("0;0;0;\"<\"@\">\"").text("a").text, "<a>");
        // Any code at all is one.
        for c in [
            "", "[", "\"", "\\", "_", "*", "[$", "E+", "0E+", ".", "//", "[h", ";;;;;",
        ] {
            let f = Format::new(c);
            for v in [0.0, -1.5, 1e300, 1e-300] {
                let _ = f.number(v, EN);
            }
            let _ = f.text("x");
        }
    }
}
