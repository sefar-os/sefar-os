// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Places: a cell, a rectangle of cells, and how they are written (`B12`).

use alloc::string::String;
use core::fmt::Write;

pub const ROWS: u32 = 1 << 20;
pub const COLS: u32 = 1 << 14;

/// A cell of one sheet; both from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    pub row: u32,
    pub col: u32,
}

pub const fn at(row: u32, col: u32) -> At {
    At { row, col }
}

/// The cells from one corner to the other, both among them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub r0: u32,
    pub c0: u32,
    pub r1: u32,
    pub c1: u32,
}

impl Area {
    pub fn new(a: At, b: At) -> Area {
        Area {
            r0: a.row.min(b.row),
            c0: a.col.min(b.col),
            r1: a.row.max(b.row),
            c1: a.col.max(b.col),
        }
    }

    pub const ALL: Area = Area {
        r0: 0,
        c0: 0,
        r1: ROWS - 1,
        c1: COLS - 1,
    };

    pub fn one(a: At) -> Area {
        Area::new(a, a)
    }

    pub fn first(&self) -> At {
        at(self.r0, self.c0)
    }

    pub fn last(&self) -> At {
        at(self.r1, self.c1)
    }

    pub fn has(&self, a: At) -> bool {
        (self.r0..=self.r1).contains(&a.row) && (self.c0..=self.c1).contains(&a.col)
    }

    pub fn rows(&self) -> u32 {
        self.r1 - self.r0 + 1
    }

    pub fn cols(&self) -> u32 {
        self.c1 - self.c0 + 1
    }

    pub fn count(&self) -> u64 {
        u64::from(self.rows()) * u64::from(self.cols())
    }

    pub fn is_one(&self) -> bool {
        self.count() == 1
    }

    /// Whole columns, from the first row to the last.
    pub fn whole_cols(&self) -> bool {
        self.r0 == 0 && self.r1 == ROWS - 1
    }

    pub fn whole_rows(&self) -> bool {
        self.c0 == 0 && self.c1 == COLS - 1
    }

    pub fn meet(&self, o: &Area) -> Option<Area> {
        let a = Area {
            r0: self.r0.max(o.r0),
            c0: self.c0.max(o.c0),
            r1: self.r1.min(o.r1),
            c1: self.c1.min(o.c1),
        };
        (a.r0 <= a.r1 && a.c0 <= a.c1).then_some(a)
    }

    /// The smallest that holds both.
    pub fn with(&self, o: &Area) -> Area {
        Area {
            r0: self.r0.min(o.r0),
            c0: self.c0.min(o.c0),
            r1: self.r1.max(o.r1),
            c1: self.c1.max(o.c1),
        }
    }

    /// Every cell, row by row.
    pub fn cells(self) -> impl Iterator<Item = At> {
        (self.r0..=self.r1).flat_map(move |r| (self.c0..=self.c1).map(move |c| at(r, c)))
    }
}

/// Column 0 is `A`, 26 is `AA`.
pub fn col_name(out: &mut String, col: u32) {
    let (mut n, mut b, mut i) = (col + 1, [0u8; 8], 8);
    while n > 0 {
        n -= 1;
        i -= 1;
        b[i] = b'A' + (n % 26) as u8;
        n /= 26;
    }
    out.extend(b[i..].iter().map(|&b| b as char));
}

pub fn name(a: At) -> String {
    let mut s = String::new();
    col_name(&mut s, a.col);
    let _ = write!(s, "{}", a.row + 1);
    s
}

/// `B2`, `B2:D5`, `B:D` or `2:5`.
pub fn area_name(a: Area) -> String {
    let mut s = String::new();
    if a.is_one() {
        return name(a.first());
    }
    if a.whole_cols() && !a.whole_rows() {
        col_name(&mut s, a.c0);
        s.push(':');
        col_name(&mut s, a.c1);
    } else if a.whole_rows() {
        let _ = write!(s, "{}:{}", a.r0 + 1, a.r1 + 1);
    } else {
        s = name(a.first());
        s.push(':');
        s.push_str(&name(a.last()));
    }
    s
}

/// A column's letters at the start of `s`: the column and their number.
pub fn read_col(s: &[u8]) -> Option<(u32, usize)> {
    let n = s.iter().take_while(|b| b.is_ascii_alphabetic()).count();
    if n == 0 || n > 3 {
        return None;
    }
    let v = s[..n].iter().fold(0u32, |v, b| {
        v * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1
    });
    (v <= COLS).then(|| (v - 1, n))
}

/// A row's number at the start of `s`: the row and its digits.
pub fn read_row(s: &[u8]) -> Option<(u32, usize)> {
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    if n == 0 || n > 7 || s[0] == b'0' {
        return None;
    }
    let v = s[..n]
        .iter()
        .fold(0u32, |v, b| v * 10 + u32::from(b - b'0'));
    (v <= ROWS).then(|| (v - 1, n))
}

/// `B12`, all of `s` (`$` allowed).
pub fn read(s: &str) -> Option<At> {
    let s = s.as_bytes();
    let skip = |i: usize| i + usize::from(s.get(i) == Some(&b'$'));
    let i = skip(0);
    let (col, n) = read_col(s.get(i..)?)?;
    let i = skip(i + n);
    let (row, n) = read_row(s.get(i..)?)?;
    (i + n == s.len()).then_some(at(row, col))
}

/// `B2`, `B2:D5`, `B:D` or `2:5`, all of `s`.
pub fn read_area(s: &str) -> Option<Area> {
    let Some((a, b)) = s.split_once(':') else {
        return read(s).map(Area::one);
    };
    if let (Some(a), Some(b)) = (read(a), read(b)) {
        return Some(Area::new(a, b));
    }
    let (a, b) = (
        a.trim_start_matches('$').as_bytes(),
        b.trim_start_matches('$').as_bytes(),
    );
    if let (Some((c0, n)), Some((c1, m))) = (read_col(a), read_col(b))
        && n == a.len()
        && m == b.len()
    {
        return Some(Area::new(at(0, c0), at(ROWS - 1, c1)));
    }
    let ((r0, n), (r1, m)) = (read_row(a)?, read_row(b)?);
    (n == a.len() && m == b.len()).then(|| Area::new(at(r0, 0), at(r1, COLS - 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_there_and_back() {
        for (s, r, c) in [
            ("A1", 0, 0),
            ("Z9", 8, 25),
            ("AA10", 9, 26),
            ("XFD1048576", ROWS - 1, COLS - 1),
        ] {
            assert_eq!(read(s), Some(at(r, c)));
            assert_eq!(name(at(r, c)), s);
        }
        for bad in ["", "A", "1", "A0", "XFE1", "A1048577", "A1B", "AAAA1"] {
            assert_eq!(read(bad), None, "{bad}");
        }
        for s in ["B2:D5", "B:D", "2:5", "C7"] {
            assert_eq!(area_name(read_area(s).unwrap()), s);
        }
        assert_eq!(read_area("$D$5:$B$2"), read_area("B2:D5"));
        for c in 0..COLS {
            let mut s = String::new();
            col_name(&mut s, c);
            assert_eq!(read_col(s.as_bytes()), Some((c, s.len())));
        }
    }
}
