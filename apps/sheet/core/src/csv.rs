// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Rows of text with a mark between the values: `.csv` files, and what other
//! programs copy.

use crate::book::Book;
use crate::dates::Tongue;
use crate::format;
use crate::refs::{Area, COLS, ROWS, at};
use crate::sheet::Value;
use alloc::string::String;
use alloc::vec::Vec;

/// Which text a cell gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Texts {
    /// As it shows.
    Shown,
    /// Numbers with all their digits.
    Full,
}

/// Read rows; none if there are more than a sheet holds.
pub fn read(s: &str, mark: char) -> Option<Vec<Vec<String>>> {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let mut rows = Vec::new();
    let (mut row, mut now) = (Vec::new(), String::new());
    let mut chars = s.chars().peekable();
    let (mut quoted, mut start, mut any) = (false, true, false);
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            match c {
                '"' if chars.next_if_eq(&'"').is_some() => now.push('"'),
                '"' => quoted = false,
                '\r' if chars.peek() == Some(&'\n') => {}
                c => now.push(c),
            }
            continue;
        }
        match c {
            '"' if start => {
                quoted = true;
                start = false;
            }
            c if c == mark => {
                row.push(core::mem::take(&mut now));
                start = true;
            }
            '\r' | '\n' => {
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
                row.push(core::mem::take(&mut now));
                rows.push(core::mem::take(&mut row));
                (start, any) = (true, false);
            }
            c => {
                now.push(c);
                start = false;
            }
        }
        if row.len() > COLS as usize || rows.len() > ROWS as usize {
            return None;
        }
    }
    if any {
        row.push(now);
        rows.push(row);
    }
    (rows.len() <= ROWS as usize).then_some(rows)
}

/// A file of rows as a book. What looks like a formula stays a text: a
/// table that comes from elsewhere does not work anything out.
pub fn open(s: &str, name: &str, tongue: Tongue, now: f64) -> Option<Book> {
    let rows = read(s, mark(s))?;
    let mut b = Book::new("S1", tongue);
    b.now = now;
    let name: String = name.chars().take(31).collect();
    if b.check_name(&name, Some(0)).is_ok() {
        b.sheets[0].name = name;
    }
    b.fill_rows(&rows)?;
    Some(b)
}

/// The mark a file uses: the one that stands as often in every line.
pub fn mark(s: &str) -> char {
    let count = |mark: char| {
        let lines = s.lines().filter(|l| !l.trim().is_empty()).take(20);
        let mut least = usize::MAX;
        for l in lines {
            let (mut quoted, mut n) = (false, 0);
            for c in l.chars() {
                quoted ^= c == '"';
                n += usize::from(c == mark && !quoted);
            }
            least = least.min(n);
        }
        if least == usize::MAX { 0 } else { least }
    };
    // Between equals the first; a comma is also a point here.
    let mut best = (';', count(';'));
    for m in ['\t', ',', '|'] {
        let n = count(m);
        if n > best.1 {
            best = (m, n);
        }
    }
    if best.1 == 0 { ';' } else { best.0 }
}

fn push(out: &mut String, t: &str, mark: char) {
    if t.contains([mark, '"', '\n', '\r']) || t.starts_with(' ') || t.ends_with(' ') {
        out.push('"');
        out.push_str(&t.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(t);
    }
}

/// The cells of `a` as rows of text.
pub fn write_area(b: &Book, s: usize, a: Area, mark: char, texts: Texts) -> String {
    let mut out = String::new();
    // Rows and columns that show nothing are not told of.
    let sheet = &b.sheets[s];
    for r in a.r0..=a.r1 {
        for c in a.c0..=a.c1 {
            if c > a.c0 {
                out.push(mark);
            }
            let p = at(r, c);
            let text = match (texts, sheet.value(p)) {
                (_, Value::Empty) => continue,
                (Texts::Full, Value::Num(n)) => {
                    let f = b.looks.format(b.look(s, p).format);
                    if f.is_date() {
                        b.typed_value(s, p)
                    } else {
                        format::plain(n, b.local)
                    }
                }
                _ => b.seen(s, p).map(|s| s.text).unwrap_or_default(),
            };
            push(&mut out, &text, mark);
        }
        out.push_str(if texts == Texts::Full { "\r\n" } else { "\n" });
    }
    out
}

/// The whole sheet as a file: `;` between the values, as programs in
/// Algeria and France write them, with the mark that says it is UTF-8. None
/// if it would be too large: every empty cell before the last is in it.
pub fn write(b: &Book, s: usize) -> Option<String> {
    let mut out = String::from("\u{feff}");
    if let Some(a) = b.sheets[s].used() {
        if a.count() > 10_000_000 {
            return None;
        }
        out.push_str(&write_area(b, s, a, ';', Texts::Full));
    }
    Some(out)
}
