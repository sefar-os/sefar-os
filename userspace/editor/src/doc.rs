// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The text being edited: its lines, the caret and the selection, and what
//! was done to it, to be undone. Nothing here draws.

use alloc::string::String;
use alloc::vec::Vec;
use sefar_sdk::gui::field::{word_after, word_at, word_before};

/// The largest file it opens, in bytes.
pub const MOST: usize = 4 << 20;
/// How much of what was done is kept, in bytes of text.
const MOST_UNDO: usize = 16 << 20;

/// A place between two characters: the line, and bytes into it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}

/// Why a file is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    TooLarge,
    NotText,
}

/// One replacement, enough to take it back.
struct Change {
    from: Pos,
    old: String,
    new: String,
    /// The caret and the selection's other end before it.
    before: (Pos, Pos),
    /// Typing that the next letter may join.
    open: bool,
}

pub struct Doc {
    /// The lines without their ends; always one at least.
    lines: Vec<String>,
    /// Every line ended with "\r\n", and will again.
    crlf: bool,
    /// The file began with a byte order mark, and will again.
    mark: bool,
    caret: Pos,
    anchor: Pos,
    done: Vec<Change>,
    undone: Vec<Change>,
    /// How many changes were done when it was last saved; None: that state
    /// cannot be reached again.
    saved: Option<usize>,
    /// The first line changed since `take_changed`, and how many lines the
    /// old and new parts have.
    changed: Vec<(usize, usize, usize)>,
}

impl Default for Doc {
    fn default() -> Doc {
        Doc::new("")
    }
}

impl Doc {
    pub fn read(data: &[u8]) -> Result<Doc, Refused> {
        if data.len() > MOST {
            return Err(Refused::TooLarge);
        }
        let text = core::str::from_utf8(data).map_err(|_| Refused::NotText)?;
        if text.contains('\0') {
            return Err(Refused::NotText);
        }
        Ok(Doc::new(text))
    }

    pub fn new(text: &str) -> Doc {
        let (mark, text) = match text.strip_prefix('\u{FEFF}') {
            Some(t) => (true, t),
            None => (false, text),
        };
        let ends = text.matches('\n').count();
        // Mixed ends stay as they are: the '\r' is then a part of its line.
        let crlf = ends > 0 && text.matches("\r\n").count() == ends;
        let lines = text
            .split('\n')
            .map(|l| match l.strip_suffix('\r') {
                Some(l) if crlf => l.into(),
                _ => l.into(),
            })
            .collect();
        Doc {
            lines,
            crlf,
            mark,
            caret: Pos::default(),
            anchor: Pos::default(),
            done: Vec::new(),
            undone: Vec::new(),
            saved: Some(0),
            changed: Vec::new(),
        }
    }

    /// The bytes of the file.
    pub fn bytes(&self) -> Vec<u8> {
        let end: &[u8] = if self.crlf { b"\r\n" } else { b"\n" };
        let mut out = Vec::with_capacity(self.len() + 3);
        if self.mark {
            out.extend_from_slice("\u{FEFF}".as_bytes());
        }
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(end);
            }
            out.extend_from_slice(l.as_bytes());
        }
        out
    }

    fn len(&self) -> usize {
        let end = if self.crlf { 2 } else { 1 };
        self.lines.iter().map(|l| l.len() + end).sum()
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn line(&self, i: usize) -> &str {
        self.lines.get(i).map_or("", |l| l)
    }

    pub fn caret(&self) -> Pos {
        self.caret
    }

    /// First and end of the selection; the same twice: none.
    pub fn selection(&self) -> (Pos, Pos) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn selected(&self) -> Option<String> {
        let (a, b) = self.selection();
        (a < b).then(|| self.between(a, b))
    }

    /// How many characters are selected.
    pub fn selected_count(&self) -> usize {
        let (a, b) = self.selection();
        if a.line == b.line {
            return self.line(a.line)[a.at..b.at].chars().count();
        }
        let middle: usize = self.lines[a.line + 1..b.line]
            .iter()
            .map(|l| l.chars().count() + 1)
            .sum();
        self.line(a.line)[a.at..].chars().count()
            + 1
            + middle
            + self.line(b.line)[..b.at].chars().count()
    }

    fn between(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            return self.line(a.line)[a.at..b.at].into();
        }
        let mut s = String::from(&self.line(a.line)[a.at..]);
        for l in &self.lines[a.line + 1..b.line] {
            s.push('\n');
            s.push_str(l);
        }
        s.push('\n');
        s + &self.line(b.line)[..b.at]
    }

    /// `p`, moved to the nearest place before it that exists.
    fn real(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        let l = self.line(line);
        let mut at = p.at.min(l.len());
        while !l.is_char_boundary(at) {
            at -= 1;
        }
        Pos { line, at }
    }

    pub fn place(&mut self, p: Pos, select: bool) {
        self.caret = self.real(p);
        if !select {
            self.anchor = self.caret;
        }
        self.close();
    }

    pub fn select(&mut self, a: Pos, b: Pos) {
        self.place(a, false);
        self.place(b, true);
    }

    pub fn select_all(&mut self) {
        let last = self.lines.len() - 1;
        let end = Pos {
            line: last,
            at: self.line(last).len(),
        };
        self.select(Pos::default(), end);
    }

    pub fn select_word(&mut self, p: Pos) {
        let p = self.real(p);
        let (a, b) = word_at(self.line(p.line), p.at);
        let at = |at| Pos { line: p.line, at };
        self.select(at(a), at(b));
    }

    /// The whole line, with its end if it has one.
    pub fn select_line(&mut self, line: usize) {
        let a = self.real(Pos { line, at: 0 });
        let b = if a.line + 1 < self.lines.len() {
            Pos {
                line: a.line + 1,
                at: 0,
            }
        } else {
            Pos {
                line: a.line,
                at: self.line(a.line).len(),
            }
        };
        self.select(a, b);
    }

    /// The place one character (or word) after or before `p`.
    pub fn step(&self, p: Pos, forward: bool, word: bool) -> Pos {
        let l = self.line(p.line);
        let is_mark = |c: char| matches!(c as u32, 0x64B..=0x65F | 0x670);
        if forward {
            if p.at == l.len() {
                return if p.line + 1 < self.lines.len() {
                    Pos {
                        line: p.line + 1,
                        at: 0,
                    }
                } else {
                    p
                };
            }
            let at = if word {
                word_after(l, p.at)
            } else {
                let mut rest = l[p.at..].chars();
                rest.next();
                l.len() - rest.as_str().trim_start_matches(is_mark).len()
            };
            return Pos { line: p.line, at };
        }
        if p.at == 0 {
            return match p.line.checked_sub(1) {
                Some(line) => Pos {
                    line,
                    at: self.line(line).len(),
                },
                None => p,
            };
        }
        if word {
            return Pos {
                line: p.line,
                at: word_before(l, p.at),
            };
        }
        // A letter and its vowel marks are one step.
        let mut head = l[..p.at].char_indices().rev();
        let at = head
            .clone()
            .find(|(_, c)| !is_mark(*c))
            .or_else(|| head.next_back())
            .map_or(0, |(i, _)| i);
        Pos { line: p.line, at }
    }

    /// Type or paste: takes the selection's place. False: it would be
    /// larger than the editor opens.
    pub fn insert(&mut self, text: &str) -> bool {
        let clean = clean(text);
        if self.len() + clean.len() > MOST {
            return false;
        }
        let (a, b) = self.selection();
        self.change(a, b, clean);
        true
    }

    /// Backspace, or Delete with `forward`.
    pub fn erase(&mut self, forward: bool, word: bool) {
        let (mut a, mut b) = self.selection();
        if a == b {
            if !forward && !word && a.at > 0 {
                // One mark at a time, as they were typed.
                let l = &self.line(a.line)[..a.at];
                a.at = l.char_indices().next_back().map_or(0, |(i, _)| i);
            } else {
                let p = self.step(a, forward, word);
                (a, b) = (a.min(p), b.max(p));
            }
        }
        if a != b {
            self.change(a, b, String::new());
        }
    }

    /// Put `new` in the place of what is between `a` and `b`, to be undone.
    fn change(&mut self, a: Pos, b: Pos, new: String) {
        let old = self.between(a, b);
        if old.is_empty() && new.is_empty() {
            return;
        }
        let before = (self.caret, self.anchor);
        self.undone.clear();
        if self.saved.is_some_and(|n| n > self.done.len()) {
            self.saved = None;
        }
        let end = self.replace(a, b, &new);
        self.caret = end;
        self.anchor = end;
        // Letters typed one after the other are undone together, a word at
        // a time; so are those erased one by one.
        let one = |s: &str| s.chars().count() == 1 && s != "\n";
        let saved_here = self.saved == Some(self.done.len());
        let joins = self.done.last_mut().filter(|c| c.open && !saved_here);
        if let Some(c) = joins {
            let typed = old.is_empty() && one(&new) && c.old.is_empty();
            let place = c.from.line == a.line && a.at == c.from.at + c.new.len();
            let new_word = !new.starts_with(' ') && c.new.ends_with(' ');
            if typed && place && !new_word {
                c.new += &new;
                return;
            }
            let erased = new.is_empty() && one(&old) && c.new.is_empty();
            if erased && c.from.line == a.line && b == c.from {
                c.old.insert_str(0, &old);
                c.from = a;
                return;
            }
        }
        let open = one(&new) && old.is_empty() || one(&old) && new.is_empty();
        self.done.push(Change {
            from: a,
            old,
            new,
            before,
            open,
        });
        self.trim();
    }

    /// Forget the oldest changes when they take too much.
    fn trim(&mut self) {
        let size = |c: &Change| c.old.len() + c.new.len() + 64;
        let mut total: usize = self.done.iter().map(size).sum();
        let mut drop = 0;
        while total > MOST_UNDO && drop + 1 < self.done.len() {
            total -= size(&self.done[drop]);
            drop += 1;
        }
        self.done.drain(..drop);
        self.saved = self.saved.and_then(|n| n.checked_sub(drop));
    }

    /// The next letter typed starts a change of its own.
    fn close(&mut self) {
        if let Some(c) = self.done.last_mut() {
            c.open = false;
        }
    }

    /// The text itself, without a word about undoing. Returns the end of
    /// what was put there.
    fn replace(&mut self, a: Pos, b: Pos, new: &str) -> Pos {
        let tail = String::from(&self.line(b.line)[b.at..]);
        let mut parts = new.split('\n');
        let first = parts.next().unwrap_or("");
        let mut lines: Vec<String> = Vec::new();
        let head = &mut self.lines[a.line];
        head.truncate(a.at);
        head.push_str(first);
        lines.extend(parts.map(String::from));
        let added = lines.len();
        let last = lines.last_mut().unwrap_or(head);
        let end = Pos {
            line: a.line + added,
            at: last.len(),
        };
        last.push_str(&tail);
        self.lines.splice(a.line + 1..=b.line, lines);
        self.changed.push((a.line, b.line - a.line + 1, added + 1));
        end
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn undo(&mut self) {
        let Some(mut c) = self.done.pop() else {
            return;
        };
        let end = end_of(c.from, &c.new);
        self.replace(c.from, end, &c.old);
        (self.caret, self.anchor) = c.before;
        c.open = false;
        self.undone.push(c);
        self.close();
    }

    pub fn redo(&mut self) {
        let Some(c) = self.undone.pop() else {
            return;
        };
        let end = end_of(c.from, &c.old);
        self.caret = self.replace(c.from, end, &c.new);
        self.anchor = self.caret;
        self.done.push(c);
    }

    /// Is there anything that was not saved?
    pub fn is_changed(&self) -> bool {
        self.saved != Some(self.done.len())
    }

    /// Where it stands now, to give to `saved` when it is on the disk.
    pub fn state(&mut self) -> usize {
        self.close();
        self.done.len()
    }

    pub fn saved(&mut self, state: usize) {
        self.saved = Some(state);
    }

    /// The parts replaced since the last call: first line, how many lines
    /// it had, how many it has.
    pub fn take_changed(&mut self) -> Vec<(usize, usize, usize)> {
        core::mem::take(&mut self.changed)
    }

    /// The next (or previous) place of `what`, from the selection on and
    /// round the end. Capitals and small letters are alike.
    pub fn find(&self, what: &str, from: Pos, forward: bool) -> Option<(Pos, Pos)> {
        let what = folded(what);
        if what.is_empty() {
            return None;
        }
        let n = self.lines.len();
        let from = self.real(from);
        for k in 0..=n {
            let line = if forward {
                (from.line + k) % n
            } else {
                (from.line + n - k % n) % n
            };
            let l = self.line(line);
            let starts = hits(l, &what);
            // The line it begins in is looked at twice: after, then before.
            let ok = |a: usize| match (k, forward) {
                (0, true) => a >= from.at,
                (0, false) => a < from.at,
                _ => true,
            };
            let mut starts = starts.filter(|h| ok(h.0));
            let hit = if forward {
                starts.next()
            } else {
                starts.last()
            };
            if let Some((a, b)) = hit {
                return Some((Pos { line, at: a }, Pos { line, at: b }));
            }
        }
        None
    }
}

/// Every place of `what` (folded) in `line`: first byte and end.
pub fn hits<'a>(line: &'a str, what: &'a [char]) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut next = 0;
    line.char_indices().filter_map(move |(i, _)| {
        if i < next || what.is_empty() {
            return None;
        }
        let mut rest = line[i..].char_indices();
        for w in what {
            if fold(rest.next()?.1) != *w {
                return None;
            }
        }
        next = i + rest.next().map_or(line.len() - i, |(n, _)| n);
        Some((i, next))
    })
}

pub fn folded(s: &str) -> Vec<char> {
    s.chars().map(fold).collect()
}

/// The small letter of a capital, if that is one letter.
fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// Where `text` ends when it is put at `from`.
fn end_of(from: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(i) => Pos {
            line: from.line + text.matches('\n').count(),
            at: text.len() - i - 1,
        },
        None => Pos {
            line: from.line,
            at: from.at + text.len(),
        },
    }
}

/// Text to put in: one kind of line end, and no control characters.
fn clean(s: &str) -> String {
    s.replace("\r\n", "\n")
        .chars()
        .map(|c| if c == '\r' { '\n' } else { c })
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(d: &Doc) -> String {
        String::from_utf8(d.bytes()).unwrap()
    }

    fn pos(line: usize, at: usize) -> Pos {
        Pos { line, at }
    }

    #[test]
    fn a_file_comes_back_as_it_was() {
        for s in [
            "",
            "one",
            "one\n",
            "a\r\nb\r\n",
            "mixed\r\nends\nhere\r\n",
            "\u{FEFF}marked\n",
            "سفار\n\n\tplateau\r",
        ] {
            assert_eq!(text(&Doc::read(s.as_bytes()).unwrap()), s);
        }
        assert_eq!(Doc::read(&[0xff, 0xfe]).err(), Some(Refused::NotText));
        assert_eq!(Doc::read(b"a\0b").err(), Some(Refused::NotText));
        let large = alloc::vec![b'a'; MOST + 1];
        assert_eq!(Doc::read(&large).err(), Some(Refused::TooLarge));
        assert!(!Doc::new(core::str::from_utf8(&large[1..]).unwrap()).insert("b"));
    }

    #[test]
    fn windows_line_ends_are_kept_when_typing() {
        let mut d = Doc::new("a\r\nb\r\n");
        d.place(pos(1, 1), false);
        d.insert("\nc\r\nd");
        assert_eq!(text(&d), "a\r\nb\r\nc\r\nd\r\n");
        assert_eq!(d.caret(), pos(3, 1));
    }

    #[test]
    fn every_change_can_be_undone_and_done_again() {
        let mut d = Doc::new("one\ntwo\nthree");
        let mut states = alloc::vec![text(&d)];
        d.select(pos(0, 1), pos(2, 2));
        d.insert("X\nY\nZ");
        states.push(text(&d));
        assert_eq!(states[1], "oX\nY\nZree");
        d.erase(false, false);
        d.place(pos(0, 0), false);
        states.push(text(&d));
        d.erase(true, true);
        states.push(text(&d));
        d.place(pos(1, 1), false);
        d.erase(true, false); // joins two lines
        states.push(text(&d));
        assert_eq!(states[4], "\nYree");
        for s in states.iter().rev().skip(1) {
            d.undo();
            assert_eq!(&text(&d), s);
        }
        assert!(!d.can_undo() && !d.is_changed());
        for s in &states[1..] {
            d.redo();
            assert_eq!(&text(&d), s);
        }
        assert!(!d.can_redo());
        d.undo();
        d.insert("new");
        assert!(!d.can_redo());
    }

    #[test]
    fn typing_is_undone_word_by_word() {
        let mut d = Doc::default();
        for c in "two words".chars() {
            let mut b = [0; 4];
            d.insert(c.encode_utf8(&mut b));
        }
        d.undo();
        assert_eq!(text(&d), "two ");
        d.undo();
        assert_eq!(text(&d), "");
        d.redo();
        d.redo();
        for _ in 0..5 {
            d.erase(false, false);
        }
        assert_eq!(text(&d), "two ");
        d.undo();
        assert_eq!(text(&d), "two words");
    }

    #[test]
    fn it_knows_what_was_saved() {
        let mut d = Doc::new("a");
        d.insert("b");
        let s = d.state();
        d.insert("c");
        d.saved(s);
        assert!(d.is_changed());
        d.undo();
        assert!(!d.is_changed());
        d.undo();
        assert!(d.is_changed());
        d.insert("x"); // the saved state is gone
        assert!(d.is_changed());
        d.insert("y");
        assert!(d.is_changed());
    }

    #[test]
    fn steps_cross_lines_and_marks() {
        let d = Doc::new("ab\nمُد");
        assert_eq!(d.step(pos(0, 2), true, false), pos(1, 0));
        assert_eq!(d.step(pos(1, 0), true, false), pos(1, 4));
        assert_eq!(d.step(pos(1, 4), false, false), pos(1, 0));
        assert_eq!(d.step(pos(1, 0), false, false), pos(0, 2));
        assert_eq!(d.step(pos(1, 6), true, false), pos(1, 6));
        assert_eq!(d.step(pos(0, 0), false, true), pos(0, 0));
    }

    #[test]
    fn finding_goes_round() {
        let d = Doc::new("Sefar plateau\nسفار sefar\nSEFAR");
        let at = |p, forward| d.find("sefar", p, forward).map(|h| h.0);
        assert_eq!(at(pos(0, 0), true), Some(pos(0, 0)));
        assert_eq!(at(pos(0, 1), true), Some(pos(1, 9)));
        assert_eq!(at(pos(2, 1), true), Some(pos(0, 0)));
        assert_eq!(at(pos(0, 0), false), Some(pos(2, 0)));
        assert_eq!(at(pos(1, 9), false), Some(pos(0, 0)));
        assert_eq!(
            d.find("سفار", pos(0, 0), true),
            Some((pos(1, 0), pos(1, 8)))
        );
        assert!(d.find("none", pos(0, 0), true).is_none() && d.find("", pos(0, 0), true).is_none());
        // The only one, from inside it.
        assert!(Doc::new("xax").find("a", pos(0, 2), true).is_some());
    }

    #[test]
    fn any_order_of_edits_can_be_undone() {
        let mut seed = 7u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n.max(1)
        };
        let mut d = Doc::new("first\nسطر ثان\n\nlast");
        let start = text(&d);
        let mut count = 0;
        for _ in 0..600 {
            let p = pos(next(5), next(12));
            let q = pos(next(5), next(12));
            match next(6) {
                0 => d.select(p, q),
                1 => d.place(p, false),
                2 => assert!(d.insert(["a", "\n", "لا", " ", "x\ny\nz"][next(5)])),
                3 => d.erase(next(2) == 0, next(2) == 0),
                4 => d.undo(),
                _ => d.redo(),
            }
            count += d.take_changed().len();
            let (a, b) = d.selection();
            assert!(d.line(a.line).is_char_boundary(a.at) && d.line(b.line).is_char_boundary(b.at));
            assert_eq!(
                d.selected().map_or(0, |s| s.chars().count()),
                d.selected_count()
            );
        }
        assert!(count > 100);
        while d.can_undo() {
            d.undo();
        }
        assert_eq!(text(&d), start);
    }
}
