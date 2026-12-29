// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Typing into a cell: the text, the cells its formula names, putting names
//! of cells in with the mouse and the arrows, and completing the names of
//! functions.

use alloc::string::String;
use alloc::vec::Vec;
use sefar_sdk::Field;
use sheet_core::book::Book;
use sheet_core::formula::{self, Token, Word};
use sheet_core::funcs::{self, Func};
use sheet_core::refs::{self, Area, At, COLS, ROWS, at};

/// A cell being typed into.
pub struct Typing {
    /// The sheet (its id) and the cell.
    pub sheet: u16,
    pub at: At,
    pub text: Field,
    was: String,
    /// The arrows move the caret; otherwise they leave the cell.
    pub stay: bool,
    /// The name of cells put in last by pointing at them, in the text, and
    /// the cells: the first one and the one across.
    pointed: Option<(usize, usize)>,
    pub from: At,
    pub to: At,
    /// The function chosen in the list, and whether the list was sent away.
    pub on: usize,
    pub hidden: bool,
}

/// Cells named in a formula: where in the text, on which sheet (its place;
/// None: the formula's own), and which of the colours.
pub struct Named {
    pub from: usize,
    pub to: usize,
    pub sheet: Option<usize>,
    pub area: Area,
    pub color: usize,
}

impl Typing {
    /// Type into a cell that holds `was`; `start`: this takes its place.
    pub fn new(sheet: u16, at: At, was: String, start: Option<&str>) -> Typing {
        let mut text = Field::default();
        text.lines = true;
        text.set(start.unwrap_or(&was));
        Typing {
            sheet,
            at,
            text,
            was,
            stay: start.is_none(),
            pointed: None,
            from: at,
            to: at,
            on: 0,
            hidden: false,
        }
    }

    pub fn is_formula(&self) -> bool {
        self.text.text().starts_with('=')
    }

    pub fn is_changed(&self) -> bool {
        self.text.text() != self.was
    }

    /// The text was changed by hand.
    pub fn typed(&mut self) {
        (self.pointed, self.on, self.hidden) = (None, 0, false);
        self.text.ltr = self.is_formula();
    }

    /// The words of the formula, with places in the whole text.
    fn words(&self, b: &Book) -> Vec<Token> {
        let Some(f) = self.text.text().strip_prefix('=') else {
            return Vec::new();
        };
        let mut v = formula::words(f, b.way());
        for w in &mut v {
            (w.from, w.to) = (w.from + 1, w.to + 1);
        }
        v
    }

    pub fn named(&self, b: &Book) -> Vec<Named> {
        let mut out: Vec<Named> = Vec::new();
        let text = self.text.text();
        for w in self.words(b) {
            let Word::Cells(sheet, a, z) = w.word else {
                continue;
            };
            let sheet = match sheet {
                None => None,
                Some(end) => {
                    let name = &text[w.from..(end + 1).min(w.to)];
                    let name = match name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
                        Some(n) => n.replace("''", "'"),
                        None => name.into(),
                    };
                    match b.named(&name) {
                        Some(s) => Some(s),
                        None => continue,
                    }
                }
            };
            let z = z.unwrap_or(a);
            let first = at(a.row.map_or(0, |r| r.0), a.col.map_or(0, |c| c.0));
            let last = at(
                z.row.map_or(ROWS - 1, |r| r.0),
                z.col.map_or(COLS - 1, |c| c.0),
            );
            let area = Area::new(first, last);
            // The same cells have the same colour.
            let same = out.iter().find(|n| n.area == area && n.sheet == sheet);
            let next = out.iter().map(|n| n.color + 1).max().unwrap_or(0);
            out.push(Named {
                from: w.from,
                to: w.to,
                sheet,
                area,
                color: same.map_or(next, |n| n.color),
            });
        }
        out
    }

    /// Whether the name of cells pointed at can go where the caret is.
    pub fn can_point(&self) -> bool {
        if !self.is_formula() {
            return false;
        }
        let (a, caret) = self.text.selection();
        if self.pointed.is_some_and(|p| p.1 == caret) {
            return true;
        }
        let head = self.text.text()[..a].trim_end();
        let tail = &self.text.text()[caret..];
        head.ends_with(|c| "=(;:,+-*/^&<>×÷−".contains(c))
            && !tail.starts_with(|c: char| c.is_alphanumeric() || c == '$' || c == '\'')
            // Not in a text.
            && head.matches('"').count().is_multiple_of(2)
    }

    /// Put in the name of the cells from `from` to `to`, in the place of
    /// those pointed at before. `lines`: whole rows or columns.
    pub fn point(&mut self, b: &Book, shown: u16, from: At, to: At, lines: Option<bool>) {
        let mut area = Area::new(from, to);
        if let Some(down) = lines {
            if down {
                (area.c0, area.c1) = (0, COLS - 1);
            } else {
                (area.r0, area.r1) = (0, ROWS - 1);
            }
        }
        let mut name = String::new();
        if shown != self.sheet
            && let Some(s) = b.place(shown)
        {
            formula::write_sheet(&mut name, &b.sheets[s].name);
        }
        name.push_str(&refs::area_name(area));
        if let Some((a, z)) = self.pointed {
            self.text.place(a, false);
            self.text.place(z, true);
        }
        let a = self.text.selection().0;
        self.text.insert(&name);
        self.pointed = Some((a, a + name.len()));
        (self.from, self.to) = (from, to);
        (self.on, self.hidden) = (0, false);
    }

    pub fn is_pointing(&self) -> bool {
        self.pointed.is_some()
    }

    /// The name of cells the caret is in or beside.
    fn here(&self, b: &Book) -> Option<Token> {
        let caret = self.text.caret();
        let mut words = self.words(b).into_iter();
        words.find(|w| matches!(w.word, Word::Cells(..)) && (w.from..=w.to).contains(&caret))
    }

    pub fn can_fix(&self, b: &Book) -> bool {
        self.here(b).is_some()
    }

    /// Fix the name of cells at the caret for when the formula is copied:
    /// `A1`, `$A$1`, `A$1`, `$A1`, and `A1` again.
    pub fn fix(&mut self, b: &Book) {
        let Some(w) = self.here(b) else { return };
        let Word::Cells(sheet, a, z) = w.word else {
            return;
        };
        let start = sheet.map_or(w.from, |end| end + 2);
        let next = match (a.col.is_some_and(|c| c.1), a.row.is_some_and(|r| r.1)) {
            (false, false) => (true, true),
            // Whole columns or rows have only the one.
            _ if a.col.is_none() || a.row.is_none() => (false, false),
            (true, true) => (false, true),
            (false, true) => (true, false),
            (true, false) => (false, false),
        };
        let mut out = String::new();
        for (i, side) in [Some(a), z].into_iter().flatten().enumerate() {
            if i > 0 {
                out.push(':');
            }
            if let Some((c, _)) = side.col {
                out.push_str(if next.0 { "$" } else { "" });
                refs::col_name(&mut out, c);
            }
            if let Some((r, _)) = side.row {
                out.push_str(if next.1 { "$" } else { "" });
                out.push_str(&refs::name(at(r, 0))[1..]);
            }
        }
        self.text.place(start, false);
        self.text.place(w.to, true);
        self.text.insert(&out);
        self.typed();
    }

    /// The start of a function's name before the caret: where, and the
    /// functions it may be of.
    pub fn guesses(&self, b: &Book) -> Option<(usize, Vec<&'static Func>)> {
        if self.hidden || self.pointed.is_some() {
            return None;
        }
        let (caret, end) = self.text.selection();
        if caret != end {
            return None;
        }
        let w = self.words(b).into_iter().find(|w| w.to == caret)?;
        let text = self.text.text();
        let start = &text[w.from..w.to];
        let whole = ["TRUE", "FALSE", "VRAI", "FAUX"];
        if w.word != Word::Name
            || text[caret..].starts_with(|c: char| c.is_alphanumeric() || c == '(')
            || whole.iter().any(|n| n.eq_ignore_ascii_case(start))
        {
            return None;
        }
        let v = funcs::starting(start, b.french);
        (!v.is_empty()).then_some((w.from, v))
    }

    /// Finish the name of a function, with its bracket.
    pub fn complete(&mut self, b: &Book, f: &Func) {
        let Some((from, _)) = self.guesses(b) else {
            return;
        };
        let caret = self.text.caret();
        self.text.place(from, false);
        self.text.place(caret, true);
        self.text.insert(if b.french { f.fr } else { f.en });
        self.text.insert(if f.most == 0 { "()" } else { "(" });
        self.typed();
    }

    /// The function whose values are being typed.
    pub fn inside(&self, b: &Book) -> Option<&'static Func> {
        let text = self.text.text();
        let mut open: Vec<Option<&'static Func>> = Vec::new();
        let mut last: Option<Token> = None;
        for w in self.words(b) {
            if w.to > self.text.caret() {
                break;
            }
            match w.word {
                Word::Open => {
                    let name = last.filter(|l| l.word == Word::Name && l.to == w.from);
                    open.push(name.and_then(|l| funcs::find(&text[l.from..l.to])));
                }
                Word::Close => {
                    open.pop();
                }
                _ => {}
            }
            last = Some(w);
        }
        open.into_iter().rev().flatten().next()
    }
}
