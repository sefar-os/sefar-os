// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Where the text is on the page: its lines broken into rows as wide as the
//! page, and the places in them. Only lines that changed are broken again.

use super::doc::{Doc, Pos};
use alloc::string::String;
use alloc::vec::Vec;
use sefar_sdk::gui::{self, Style, breaks, caret_at, caret_x, is_rtl};

pub const STYLE: Style = Style::Body;

/// One row of the page: a part of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    /// Its place among the rows of its line.
    pub part: usize,
    pub from: usize,
    pub to: usize,
}

#[derive(Default)]
pub struct Page {
    width: i32,
    /// For every line, where its rows after the first begin.
    ends: Vec<Vec<usize>>,
}

impl Page {
    /// Bring it in step with the text and the page's width.
    pub fn fit(&mut self, d: &mut Doc, width: i32) {
        let changed = d.take_changed();
        if width != self.width || self.ends.is_empty() {
            self.width = width;
            self.ends = d.lines().iter().map(|l| breaks(STYLE, l, width)).collect();
            return;
        }
        for (first, old, new) in &changed {
            // Not measured yet: a later change may have moved them.
            let fresh = core::iter::repeat_n(alloc::vec![usize::MAX], *new);
            self.ends.splice(*first..first + old, fresh);
        }
        if changed.is_empty() {
            return;
        }
        for (l, e) in d.lines().iter().zip(&mut self.ends) {
            if e.first() == Some(&usize::MAX) {
                *e = breaks(STYLE, l, width);
            }
        }
    }

    /// Another text: everything is measured again.
    pub fn reset(&mut self) {
        self.ends.clear();
    }

    pub fn rows(&self) -> usize {
        self.ends.iter().map(|e| e.len() + 1).sum()
    }

    /// The rows from the `first` on, at most `count`.
    pub fn visible(&self, d: &Doc, first: usize, count: usize) -> Vec<Row> {
        let mut skip = first;
        let mut out = Vec::new();
        for (line, e) in self.ends.iter().enumerate() {
            if skip > e.len() {
                skip -= e.len() + 1;
                continue;
            }
            for part in skip..=e.len() {
                if out.len() == count {
                    return out;
                }
                out.push(self.row(d, line, part));
            }
            skip = 0;
        }
        out
    }

    fn row(&self, d: &Doc, line: usize, part: usize) -> Row {
        let e = &self.ends[line];
        Row {
            line,
            part,
            from: part.checked_sub(1).map_or(0, |i| e[i]),
            to: e.get(part).copied().unwrap_or(d.line(line).len()),
        }
    }

    fn row_at(&self, d: &Doc, n: usize) -> Row {
        let last = self.rows().saturating_sub(1);
        self.visible(d, n.min(last), 1)
            .first()
            .copied()
            .unwrap_or(Row {
                line: 0,
                part: 0,
                from: 0,
                to: 0,
            })
    }

    /// The row a place is in: its number on the page, and the row.
    pub fn row_of(&self, d: &Doc, p: Pos) -> (usize, Row) {
        let e = &self.ends[p.line];
        let part = e.partition_point(|&b| b <= p.at);
        let before: usize = self.ends[..p.line].iter().map(|e| e.len() + 1).sum();
        (before + part, self.row(d, p.line, part))
    }

    /// From the page's left edge, the x of a place in its row.
    pub fn x_of(&self, d: &Doc, row: &Row, at: usize) -> i32 {
        let t = Text::of(d, row);
        t.left(self.width) + caret_x(STYLE, &t.shown, t.to_shown(at))
    }

    /// The place in `row` nearest to `x`.
    pub fn at_x(&self, d: &Doc, row: &Row, x: i32) -> Pos {
        let t = Text::of(d, row);
        let at = caret_at(STYLE, &t.shown, x - t.left(self.width));
        let mut at = row.from + at.saturating_sub(t.mark);
        // The end of a broken row is the start of the next one.
        if at >= row.to && row.to < d.line(row.line).len() {
            let s = &d.line(row.line)[row.from..row.to];
            at = row.from + s.char_indices().next_back().map_or(0, |(i, _)| i);
        }
        Pos { line: row.line, at }
    }

    /// `n` rows up (negative) or down from `p`, at `x`.
    pub fn move_rows(&self, d: &Doc, p: Pos, n: isize, x: i32) -> Pos {
        let (now, _) = self.row_of(d, p);
        let last = self.rows() as isize - 1;
        let to = now as isize + n;
        if to < 0 {
            return Pos::default();
        }
        if to > last {
            let line = d.lines().len() - 1;
            return Pos {
                line,
                at: d.line(line).len(),
            };
        }
        self.at_x(d, &self.row_at(d, to as usize), x)
    }

    /// The first or last place of the row `p` is in.
    pub fn row_end(&self, d: &Doc, p: Pos, end: bool) -> Pos {
        let (_, row) = self.row_of(d, p);
        let at = if !end {
            row.from
        } else if row.to < d.line(row.line).len() {
            let s = &d.line(row.line)[row.from..row.to];
            row.from + s.char_indices().next_back().map_or(0, |(i, _)| i)
        } else {
            row.to
        };
        Pos { line: row.line, at }
    }
}

/// A row's text as it is drawn: a line goes one way in all its rows, so a
/// row that would go the other way begins with a mark that says so.
pub struct Text {
    pub shown: String,
    pub rtl: bool,
    /// The mark's bytes.
    mark: usize,
    from: usize,
}

impl Text {
    pub fn of(d: &Doc, row: &Row) -> Text {
        let line = d.line(row.line);
        let rtl = is_rtl(line);
        let part = &line[row.from..row.to];
        let mark = match (row.part > 0 && is_rtl(part) != rtl, rtl) {
            (true, true) => "\u{200F}",
            (true, false) => "\u{200E}",
            _ => "",
        };
        Text {
            shown: String::from(mark) + part,
            rtl,
            mark: mark.len(),
            from: row.from,
        }
    }

    /// Where it begins on a page of this width.
    pub fn left(&self, width: i32) -> i32 {
        if self.rtl {
            // The spaces a row was broken at hang over the left edge.
            width - gui::label_width(STYLE, &self.shown)
        } else {
            0
        }
    }

    pub fn to_shown(&self, at: usize) -> usize {
        self.mark + at.clamp(self.from, self.from + self.shown.len() - self.mark) - self.from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Tassili n'Ajjer trip\n\nفي الصباح نصعد مع الدليل Sefar plateau إلى هضبة سفار، والمشي سبع ساعات طويلة.\na\tb ccccccccccccccccccccccccccccccccccccccccccccccccccccc\n";

    #[test]
    fn every_place_is_found_again() {
        for width in [60, 150, 400, 2000] {
            let mut d = Doc::new(TEXT);
            let mut p = Page::default();
            p.fit(&mut d, width);
            let rows = p.visible(&d, 0, usize::MAX);
            assert_eq!(rows.len(), p.rows());
            // The rows hold the whole text once.
            for (i, l) in d.lines().iter().enumerate() {
                let parts: String = rows
                    .iter()
                    .filter(|r| r.line == i)
                    .map(|r| &l[r.from..r.to])
                    .collect();
                assert_eq!(&parts, l);
            }
            let mut at = Pos::default();
            loop {
                let (n, row) = p.row_of(&d, at);
                assert_eq!(rows[n], row);
                let x = p.x_of(&d, &row, at.at);
                assert!(x >= -8 && x <= width + 12, "{at:?} {x} {width}");
                let next = d.step(at, true, false);
                if next == at {
                    break;
                }
                assert!(next > at);
                at = next;
            }
        }
    }

    #[test]
    fn edits_measure_only_what_they_change() {
        let mut d = Doc::new(TEXT);
        let mut p = Page::default();
        p.fit(&mut d, 150);
        d.select(Pos { line: 0, at: 3 }, Pos { line: 2, at: 0 });
        d.insert("one\ntwo three four five six seven eight nine ten\n");
        d.undo();
        d.redo();
        d.erase(false, false);
        p.fit(&mut d, 150);
        let mut fresh = Page::default();
        fresh.fit(&mut d, 150);
        assert_eq!(p.ends, fresh.ends);
    }

    #[test]
    fn up_and_down_keep_to_the_page() {
        let mut d = Doc::new(TEXT);
        let mut p = Page::default();
        p.fit(&mut d, 150);
        let mut at = Pos::default();
        for _ in 0..40 {
            at = p.move_rows(&d, at, 1, 70);
            let (_, row) = p.row_of(&d, at);
            assert!(at.at >= row.from);
        }
        assert_eq!(at.line, d.lines().len() - 1);
        at = p.move_rows(&d, at, -100, 70);
        assert_eq!(at, Pos::default());
        let end = p.row_end(&d, Pos { line: 2, at: 0 }, true);
        assert_eq!(p.row_of(&d, end).1.part, 0);
    }
}
