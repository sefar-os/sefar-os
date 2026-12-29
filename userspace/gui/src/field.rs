// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! One line of text being typed: the caret, the selection, and what the
//! keys and the mouse do to them. Every text field of the desktop and of
//! the SDK is one of these, so they all behave alike.
//!
//! The clipboard is the caller's: `selected`, `cut` and `insert` are what
//! copying, cutting and pasting need. A password field (`secret`) gives
//! nothing to copy. `Canvas::field` draws one, `Field::at` finds the place
//! under the pointer.

use super::{Canvas, Rect, Style, text};
use alloc::borrow::Cow;
use alloc::string::String;
use core::cell::Cell;

/// What a password's characters are shown as.
const DOT: char = '•';
/// How a line break is shown.
const BREAK: &str = "\u{21B5}";

#[derive(Clone, Debug, Default)]
pub struct Field {
    text: String,
    /// Bytes from the start: the caret, and the selection's other end.
    caret: usize,
    anchor: usize,
    /// A password: shown as dots, never copied or cut.
    pub secret: bool,
    /// Laid out from the left whatever its letters are (a formula).
    pub ltr: bool,
    /// Line breaks are kept, and shown as `↵`: the field itself has one
    /// line.
    pub lines: bool,
    /// Pixels of the text that are left of the field: drawing keeps the
    /// caret in view.
    scroll: Cell<i32>,
}

impl Field {
    pub fn new(text: &str) -> Field {
        let mut f = Field::default();
        f.set(text);
        f
    }

    pub fn password() -> Field {
        Field {
            secret: true,
            ..Field::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Another text, the caret after it.
    pub fn set(&mut self, text: &str) {
        self.text = self.kept(text);
        self.caret = self.text.len();
        self.anchor = self.caret;
    }

    pub fn clear(&mut self) {
        self.set("");
    }

    /// The text, leaving the field empty.
    pub fn take(&mut self) -> String {
        let t = core::mem::take(&mut self.text);
        self.clear();
        t
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selection, first byte and end; the same twice: none.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    /// What Copy takes: nothing from a password.
    pub fn selected(&self) -> Option<&str> {
        let (a, b) = self.selection();
        (a < b && !self.secret).then(|| &self.text[a..b])
    }

    pub fn cut(&mut self) -> Option<String> {
        let t = self.selected().map(String::from)?;
        self.insert("");
        Some(t)
    }

    fn kept(&self, s: &str) -> String {
        if !self.lines {
            return one_line(s);
        }
        let s = s.replace("\r\n", "\n").replace(['\r', '\t'], " ");
        s.chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect()
    }

    /// Type or paste: takes the selection's place. Line breaks become
    /// spaces (unless `lines`), other control characters are left out.
    pub fn insert(&mut self, s: &str) {
        let s = self.kept(s);
        let (a, b) = self.selection();
        self.text.replace_range(a..b, &s);
        self.place(a + s.len(), false);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Put the caret at byte `at`; `select`: the selection stretches to it.
    pub fn place(&mut self, at: usize, select: bool) {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        self.caret = at;
        if !select {
            self.anchor = at;
        }
    }

    pub fn backspace(&mut self, word: bool) {
        self.erase(self.before(word));
    }

    pub fn delete(&mut self, word: bool) {
        self.erase(self.after(word));
    }

    /// Take out the selection, or what is between the caret and `to`.
    fn erase(&mut self, to: usize) {
        if self.caret == self.anchor {
            self.anchor = to;
        }
        self.insert("");
    }

    /// The Left or Right key: one character (or word) that way on the
    /// screen, which in Arabic text is the other way in the text.
    pub fn arrow(&mut self, right: bool, word: bool, select: bool) {
        let forward = right != (!self.ltr && super::is_rtl(&self.text));
        let (a, b) = self.selection();
        let to = match (a < b && !select, forward) {
            // Without Shift a selection ends at its edge.
            (true, true) => b,
            (true, false) => a,
            (false, true) => self.after(word),
            (false, false) => {
                let mut to = self.before(word);
                // A letter and its vowel marks are one step.
                while self.text[to..].starts_with(is_mark) && to > 0 {
                    let head = self.text[..to].char_indices();
                    to = head.last().map_or(0, |(i, _)| i);
                }
                to
            }
        };
        self.place(to, select);
    }

    pub fn home(&mut self, select: bool) {
        self.place(0, select);
    }

    pub fn end(&mut self, select: bool) {
        self.place(self.text.len(), select);
    }

    /// Select the word at byte `at` (a double click).
    pub fn select_word(&mut self, at: usize) {
        self.place(at, false);
        // A password's words are not shown, so all of it is one.
        if self.secret {
            return self.select_all();
        }
        let (a, b) = word_at(&self.text, self.caret);
        (self.anchor, self.caret) = (a, b);
    }

    /// The text as drawn: a password as dots, unless it is to be `plain`.
    fn drawn(&self, plain: bool) -> Cow<'_, str> {
        if self.secret && !plain {
            Cow::Owned(self.text.chars().map(|_| DOT).collect())
        } else if self.ltr || self.breaks(self.text.len()) > 0 {
            let start = if self.ltr { "\u{200E}" } else { "" };
            Cow::Owned([start, &self.text.replace('\n', BREAK)].concat())
        } else {
            Cow::Borrowed(&self.text)
        }
    }

    /// The line breaks before byte `at`.
    fn breaks(&self, at: usize) -> usize {
        self.text[..at].matches('\n').count()
    }

    /// Byte `at` of the text, in the text as drawn.
    fn to_drawn(&self, plain: bool, at: usize) -> usize {
        if self.secret && !plain {
            self.text[..at].chars().count() * DOT.len_utf8()
        } else if self.ltr || self.lines {
            at + usize::from(self.ltr) * 3 + self.breaks(at) * (BREAK.len() - 1)
        } else {
            at
        }
    }

    /// The place under `x` of a field drawn in `r` (see `Canvas::field`).
    pub fn at(&self, st: Style, r: Rect, plain: bool, x: i32) -> usize {
        let at = text::caret_at(st, &self.drawn(plain), x - r.x + self.scroll.get());
        if self.secret && !plain {
            let n = at / DOT.len_utf8();
            let mut chars = self.text.char_indices();
            return chars.nth(n).map_or(self.text.len(), |(i, _)| i);
        }
        if self.ltr || self.lines {
            let ends = self.text.char_indices().map(|c| c.0);
            let mut ends = ends.chain([self.text.len()]);
            return ends.find(|i| self.to_drawn(plain, *i) >= at).unwrap_or(0);
        }
        at
    }

    fn before(&self, word: bool) -> usize {
        let head = &self.text[..self.caret];
        if word && !self.secret {
            return word_before(&self.text, self.caret);
        }
        if word {
            return 0;
        }
        head.char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn after(&self, word: bool) -> usize {
        let tail = &self.text[self.caret..];
        if word && !self.secret {
            return word_after(&self.text, self.caret);
        }
        if word {
            return self.text.len();
        }
        // A letter with its vowel marks.
        let mut chars = tail.chars();
        chars.next();
        self.text.len() - chars.as_str().trim_start_matches(is_mark).len()
    }
}

/// How a field is drawn: the text, what is selected, and the caret (none
/// while the field has not the keyboard).
#[derive(Clone, Copy)]
pub struct FieldInk {
    pub text: u32,
    pub selected: u32,
    pub caret: Option<u32>,
    /// The text stands at the right end of its area (Arabic pages).
    pub right: bool,
}

impl Canvas {
    /// Draw `f` in `r` (its text's area: the frame round it is the
    /// caller's). `plain` shows a password's letters.
    pub fn field(&mut self, st: Style, r: Rect, f: &Field, plain: bool, ink: FieldInk) {
        self.field_parts(st, r, f, plain, ink, &[]);
    }

    /// The same, with parts of the text (first byte, end, in order, none
    /// over another) in colours of their own.
    pub fn field_parts(
        &mut self,
        st: Style,
        r: Rect,
        f: &Field,
        plain: bool,
        ink: FieldInk,
        parts: &[(usize, usize, u32)],
    ) {
        let text = f.drawn(plain);
        let caret = text::caret_x(st, &text, f.to_drawn(plain, f.caret));
        // Two pixels for the caret after the last letter.
        let room = (r.w - 2).max(1);
        let most = (text::width(st, &text) - room).max(0);
        let scroll = f
            .scroll
            .get()
            .clamp(caret - room, caret.max(0))
            .clamp(0, most);
        let width = text::width(st, &text);
        let scroll = if ink.right && width < room {
            width - room
        } else {
            scroll
        };
        f.scroll.set(scroll);
        let saved = self.clip;
        self.clip = r.intersect(&saved);
        let x = r.x - scroll;
        let (a, b) = f.selection();
        if a < b {
            let (a, b) = (f.to_drawn(plain, a), f.to_drawn(plain, b));
            for (sx, w) in text::spans(st, &text, a, b) {
                self.fill(Rect::new(x + sx, r.y, w, r.h), ink.selected);
            }
        }
        // In the middle of the letters.
        let y = r.y + (r.h - text::line_height(st)) / 2 + i32::from(st == Style::Body);
        self.label(st, x, y, &text, ink.text);
        for &(a, b, color) in parts {
            let clip = self.clip;
            for (sx, w) in text::spans(st, &text, f.to_drawn(plain, a), f.to_drawn(plain, b)) {
                // Over the same letters: their edges stay as smooth as the
                // two colours together make them.
                self.clip = Rect::new(x + sx, r.y, w, r.h).intersect(&clip);
                self.label(st, x, y, &text, color);
            }
            self.clip = clip;
        }
        if let Some(c) = ink.caret {
            self.fill(Rect::new(x + caret, r.y, 2, r.h), c);
        }
        self.clip = saved;
    }
}

/// Text fit for one line.
fn one_line(s: &str) -> String {
    s.trim_end_matches(['\r', '\n'])
        .replace("\r\n", " ")
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !c.is_control())
        .collect()
}

/// An Arabic vowel mark.
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x64B..=0x65F | 0x670)
}

/// A letter, digit or mark: what a word is made of.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || is_mark(c)
}

/// The start of the word before byte `at`.
pub fn word_before(s: &str, at: usize) -> usize {
    let head = s[..at].trim_end_matches(|c| !in_word(c));
    head.trim_end_matches(in_word).len()
}

/// The end of the word after byte `at`.
pub fn word_after(s: &str, at: usize) -> usize {
    let tail = s[at..].trim_start_matches(|c| !in_word(c));
    s.len() - tail.trim_start_matches(in_word).len()
}

/// The word around byte `at`, or the one character there.
pub fn word_at(s: &str, at: usize) -> (usize, usize) {
    let a = s[..at].trim_end_matches(in_word).len();
    let b = s.len() - s[at..].trim_start_matches(in_word).len();
    if a < b {
        return (a, b);
    }
    let next = s[at..].chars().next().map_or(0, char::len_utf8);
    (at, at + next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_takes_the_selections_place() {
        let mut f = Field::new("hello world");
        f.arrow(false, true, true);
        assert_eq!(f.selected(), Some("world"));
        f.insert("Sefar");
        assert_eq!((f.text(), f.caret()), ("hello Sefar", 11));
        f.select_all();
        assert_eq!(f.cut().as_deref(), Some("hello Sefar"));
        assert!(f.is_empty() && f.cut().is_none());
    }

    #[test]
    fn keys_in_arabic_go_the_way_they_point() {
        let mut f = Field::new("سلام");
        f.home(false);
        f.arrow(false, false, false); // Left: forward in Arabic
        assert_eq!(f.caret(), 2);
        f.arrow(true, false, false);
        assert_eq!(f.caret(), 0);
        f.backspace(false);
        assert_eq!(f.text(), "سلام");
        f.delete(false);
        assert_eq!(f.text(), "لام");
    }

    #[test]
    fn a_formula_goes_from_the_left() {
        let mut f = Field::new("=IF(A1;\"سلام\";0)");
        f.ltr = true;
        f.set("\"سلام\"&A1");
        f.home(false);
        f.arrow(true, false, false);
        assert_eq!(f.caret(), 1);
        let r = Rect::new(0, 0, 300, 20);
        for (at, _) in f.text().char_indices() {
            f.clone().place(at, false);
        }
        assert_eq!(f.at(Style::Body, r, false, 0), 0);
        assert_eq!(f.at(Style::Body, r, false, 299), f.text().len());
    }

    #[test]
    fn a_line_break_is_shown_in_the_line() {
        let r = Rect::new(0, 0, 300, 20);
        for ltr in [false, true] {
            let mut f = Field {
                lines: true,
                ltr,
                ..Field::default()
            };
            f.insert("ab\r\ncd\te\n");
            assert_eq!(f.text(), "ab\ncd e\n");
            for at in 0..=f.text().len() {
                f.place(at, false);
                let x = crate::text::caret_x(Style::Body, &f.drawn(false), f.to_drawn(false, at));
                assert_eq!(f.at(Style::Body, r, false, x), at);
            }
            f.place(3, false);
            f.backspace(false);
            assert_eq!(f.text(), "abcd e\n");
        }
    }

    #[test]
    fn a_letter_and_its_marks_are_one_step() {
        let mut f = Field::new("مُحَمَّد");
        let mut stops = alloc::vec![f.caret()];
        for _ in 0..4 {
            f.arrow(true, false, false);
            stops.push(f.caret());
        }
        assert_eq!(stops, [16, 14, 8, 4, 0]);
        for want in [4, 8, 14, 16] {
            f.arrow(false, false, false);
            assert_eq!(f.caret(), want);
        }
        // Backspace takes one mark at a time, as when it was typed.
        f.place(14, false);
        f.backspace(false);
        assert_eq!(f.text(), "م\u{64f}ح\u{64e}م\u{64e}د");
        // A mark after any other letter, or after none.
        for text in ["a\u{64e}", "\u{64e}", "漢\u{64e}\u{651}"] {
            let mut f = Field::new(text);
            f.arrow(super::super::is_rtl(text), false, false);
            assert_eq!(f.caret(), 0);
        }
    }

    #[test]
    fn a_selection_ends_at_its_edges() {
        let mut f = Field::new("abcd");
        f.place(1, false);
        f.place(3, true);
        let mut g = f.clone();
        f.arrow(false, false, false);
        g.arrow(true, false, false);
        assert_eq!((f.caret(), g.caret()), (1, 3));
    }

    #[test]
    fn a_password_is_never_copied() {
        let mut f = Field::password();
        f.insert("two words");
        f.select_all();
        assert!(f.selected().is_none() && f.cut().is_none());
        assert_eq!(f.text(), "two words");
        // Nor do the word keys tell where its words are.
        f.end(false);
        f.backspace(true);
        assert!(f.is_empty());
    }

    #[test]
    fn pasted_lines_become_one() {
        let mut f = Field::default();
        f.insert("a\r\nb\tc\u{1b}[0m\n");
        assert_eq!(f.text(), "a b c[0m");
    }

    #[test]
    fn the_caret_stays_in_view() {
        let ink = FieldInk {
            text: 1,
            selected: 2,
            caret: Some(3),
            right: false,
        };
        let mut s = Canvas::new(120, 30).unwrap();
        let r = Rect::new(10, 5, 100, 20);
        let shows = |s: &Canvas| {
            let row = &s.px[12 * 120..13 * 120];
            row.iter().position(|&p| p == 3)
        };
        for text in [
            "a long line of text that does not fit",
            "سطر طويل من النص لا يتسع هنا أبدا",
        ] {
            for secret in [false, true] {
                let mut f = Field::new(text);
                f.secret = secret;
                for at in [text.len(), 0, 20, text.len()] {
                    f.place(at, false);
                    s.fill(Rect::new(0, 0, 120, 30), 0);
                    s.field(Style::Body, r, &f, false, ink);
                    let x = shows(&s).expect("the caret is drawn") as i32;
                    assert!((10..110).contains(&x));
                    assert_eq!(f.at(Style::Body, r, false, x), f.caret());
                }
            }
        }
        // Nothing is drawn outside it, whatever its size.
        s.fill(Rect::new(0, 0, 120, 30), 0);
        let mut f = Field::new("wwwwwwwwwwwwwwwwwwwwwwwwww");
        f.select_all();
        s.field(Style::Body, r, &f, false, ink);
        assert!(
            s.px.iter()
                .enumerate()
                .all(|(i, &p)| p == 0 || r.contains(i as i32 % 120, i as i32 / 120))
        );
        for w in [0, 1, 2] {
            s.field(Style::Body, Rect::new(10, 5, w, 20), &f, false, ink);
        }
    }

    #[test]
    fn words() {
        let s = "one, سلام two";
        assert_eq!(word_at(s, 1), (0, 3));
        assert_eq!(word_at(s, 3), (0, 3));
        assert_eq!(word_at(s, 4), (4, 5));
        assert_eq!(word_after(s, 3), 13);
        assert_eq!(word_before(s, s.len()), 14);
        for at in (0..=s.len()).filter(|&i| s.is_char_boundary(i)) {
            let (a, b) = word_at(s, at);
            assert!(s.is_char_boundary(a) && s.is_char_boundary(b));
        }
    }
}
