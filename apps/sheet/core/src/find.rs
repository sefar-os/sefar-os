// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Finding a text in the cells of a sheet, and putting another in its place.
//! `أ` is found for `ا`, `é` for `e` and `A` for `a`, as a person would.

use crate::book::Book;
use crate::refs::{Area, At, COLS, at};
use crate::sheet::Value;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

/// A letter as it is compared; none: it says nothing by itself.
fn folded(c: char) -> Option<char> {
    Some(match c {
        // The marks over and under letters, the line that makes a word
        // longer, and what turns text round.
        '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{640}' | '\u{200e}' | '\u{200f}' => return None,
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ى' => 'ي',
        'ة' => 'ه',
        '٠'..='٩' => char::from(b'0' + (c as u32 - 0x660) as u8),
        '\u{a0}' | '\u{202f}' => ' ',
        c if c.is_ascii() => c.to_ascii_lowercase(),
        c => match c.to_lowercase().next().unwrap_or(c) {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            c => c,
        },
    })
}

/// A text that is looked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text(Vec<char>);

impl Text {
    pub fn new(s: &str) -> Text {
        Text(s.chars().filter_map(folded).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Where it is in `s` first, from byte `from` on.
    pub fn place(&self, s: &str, from: usize) -> Option<Range<usize>> {
        let first = *self.0.first()?;
        let rest = s.get(from..)?;
        for (i, c) in rest.char_indices() {
            if folded(c) != Some(first) {
                continue;
            }
            let mut left = self.0.iter();
            let mut want = left.next();
            for (k, c) in rest[i..].char_indices() {
                match folded(c) {
                    // The marks over the last letter are its own.
                    None => continue,
                    Some(c) if Some(&c) == want => want = left.next(),
                    Some(_) if want.is_none() => return Some(from + i..from + i + k),
                    Some(_) => break,
                }
            }
            if want.is_none() {
                return Some(from + i..s.len());
            }
        }
        None
    }

    pub fn is_in(&self, s: &str) -> bool {
        self.place(s, 0).is_some()
    }

    /// `s` with `new` in every place of it; none if it is not there.
    pub fn replaced(&self, s: &str, new: &str) -> Option<String> {
        let (mut out, mut done) = (String::new(), 0);
        while let Some(p) = self.place(s, done) {
            out.push_str(&s[done..p.start]);
            out.push_str(new);
            done = p.end;
        }
        if done == 0 {
            return None;
        }
        out.push_str(&s[done..]);
        Some(out)
    }
}

/// The cells of a sheet with a text in them, found a part at a time so that
/// a large sheet stops nothing.
#[derive(Default)]
pub struct Found {
    text: Text,
    /// The sheet's id, and the state of the book that was looked at.
    sheet: u16,
    changes: u64,
    /// Row by row.
    pub cells: Vec<At>,
    /// The row to go on from; none: all of it was seen.
    next: Option<u32>,
}

impl Found {
    /// Look for `text` in a sheet, from its start if anything is new.
    pub fn start(&mut self, b: &Book, sheet: u16, text: &str) {
        let text = Text::new(text);
        if (&text, sheet, b.changes) != (&self.text, self.sheet, self.changes) {
            *self = Found {
                next: (!text.is_empty()).then_some(0),
                text,
                sheet,
                changes: b.changes,
                cells: Vec::new(),
            };
        }
    }

    pub fn is_done(&self) -> bool {
        self.next.is_none()
    }

    /// Look through some rows more.
    pub fn go_on(&mut self, b: &Book) {
        let (Some(from), Some(s)) = (self.next, b.place(self.sheet)) else {
            self.next = None;
            return;
        };
        let sheet = &b.sheets[s];
        let last = sheet.used().map_or(0, |a| a.r1);
        let to = from.saturating_add(255).min(last);
        let (text, cells) = (&self.text, &mut self.cells);
        sheet.each_by_row(Area::new(at(from, 0), at(to, COLS - 1)), |p, c| {
            let is = match c.value {
                Value::Text(t) if c.formula == 0 => text.is_in(b.texts.get(t)),
                _ if c.is_empty() => false,
                // As it is shown, or as it was typed.
                _ => {
                    b.seen(s, p).is_some_and(|s| text.is_in(&s.text)) || text.is_in(&b.typed(s, p))
                }
            };
            if is {
                cells.push(p);
            }
        });
        self.next = (to < last).then_some(to + 1);
    }

    /// The place of the first cell after `p`, or before it.
    pub fn after(&self, p: At, back: bool) -> Option<usize> {
        let key = |a: &At| (a.row, a.col);
        if back {
            self.cells
                .partition_point(|a| key(a) < key(&p))
                .checked_sub(1)
        } else {
            let i = self.cells.partition_point(|a| key(a) <= key(&p));
            (i < self.cells.len()).then_some(i)
        }
    }

    /// The place of `p` itself.
    pub fn of(&self, p: At) -> Option<usize> {
        self.cells
            .binary_search_by_key(&(p.row, p.col), |a| (a.row, a.col))
            .ok()
    }
}

impl Book {
    /// What each of `cells` is to be typed again as, with `new` for `text`.
    pub fn retyped(&self, s: usize, cells: &[At], text: &Text, new: &str) -> Vec<(At, String)> {
        cells
            .iter()
            .filter_map(|p| Some((*p, text.replaced(&self.typed(s, *p), new)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::Tongue;
    use crate::refs;

    #[test]
    fn letters_are_found_as_a_person_reads_them() {
        let place = |t: &str, s: &str| Text::new(t).place(s, 0).map(|r| s[r].to_owned());
        assert_eq!(place("total", "Le TOTAL général"), Some("TOTAL".into()));
        assert_eq!(place("general", "Le total Général"), Some("Général".into()));
        assert_eq!(place("اجور", "كل الأُجُور هنا"), Some("أُجُور".into()));
        assert_eq!(place("مدرسه", "المدرسة"), Some("مدرسة".into()));
        assert_eq!(place("12", "سنة ١٢٣"), Some("١٢".into()));
        assert_eq!(place("aab", "aaab"), Some("aab".into()));
        assert_eq!(place("x", "ab"), None);
        assert_eq!(place("", "ab"), None);
        assert_eq!(place("ab", "a"), None);
        let new = |t: &str, s: &str, n: &str| Text::new(t).replaced(s, n);
        assert_eq!(new("a", "banana", "o").unwrap(), "bonono");
        assert_eq!(new("نقل", "نقل، نقْل", "سفر").unwrap(), "سفر، سفر");
        assert_eq!(new("q", "banana", "o"), None);
    }

    #[test]
    fn cells_are_found_and_typed_again() {
        let mut b = Book::new("S", Tongue::English);
        for (p, t) in [
            ("B1", "tax 5"),
            ("A3", "=SUM(B5:B6)"),
            ("B5", "15"),
            ("B6", "20"),
            ("C900", "Tax"),
        ] {
            b.enter(0, refs::read(p).unwrap(), t).unwrap();
        }
        let id = b.sheets[0].id;
        let mut f = Found::default();
        let mut all = |b: &Book, t: &str| {
            f.start(b, id, t);
            while !f.is_done() {
                f.go_on(b);
            }
            f.cells.iter().map(|p| refs::name(*p)).collect::<Vec<_>>()
        };
        assert_eq!(all(&b, "TAX"), ["B1", "C900"]);
        // In what is typed (`B5`), and in what is shown (`35`).
        assert_eq!(all(&b, "5"), ["B1", "A3", "B5"]);
        assert_eq!(all(&b, "35"), ["A3"]);
        assert!(all(&b, "").is_empty());
        let cells: Vec<At> = ["B1", "A3", "B5"]
            .iter()
            .map(|p| refs::read(p).unwrap())
            .collect();
        let new = b.retyped(0, &cells, &Text::new("5"), "6");
        b.enter_all(0, &new).unwrap();
        let typed = |p: &str| b.typed(0, refs::read(p).unwrap());
        assert_eq!(
            (typed("B1"), typed("A3")),
            ("tax 6".into(), "=SUM(B6:B6)".into())
        );
        b.undo();
        assert_eq!(b.typed(0, refs::read("B5").unwrap()), "15");
        f = Found::default();
        f.start(&b, id, "5");
        while !f.is_done() {
            f.go_on(&b);
        }
        let b1 = refs::read("B1").unwrap();
        assert_eq!(
            (f.of(b1), f.after(b1, false), f.after(b1, true)),
            (Some(0), Some(1), None)
        );
        assert_eq!(f.after(refs::read("Z99").unwrap(), true), Some(2));
    }
}
