// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The part of a sheet that is in view: where its cells stand, and how they
//! are drawn. Only what shows is ever looked at.

use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use sefar_sdk::gui::{breaks, label_width, line_height};
use sefar_sdk::{Align, Canvas, Rect, Style, Theme, Ui, blend};
use sheet_core::book::Book;
use sheet_core::format;
use sheet_core::look::{Height, Line as Stroke, Look, Side};
use sheet_core::num;
use sheet_core::refs::{self, Area, At, COLS, ROWS, at};
use sheet_core::sheet::{Axis, Value};

/// The columns' letters, over the cells.
pub const HEAD: i32 = 22;
/// From a cell's edge to what is in it.
const PAD: i32 = 7;

/// Where the person is in a sheet.
#[derive(Clone, Debug)]
pub struct View {
    /// The sheet's id.
    pub sheet: u16,
    /// The first row and column shown.
    pub top: u32,
    pub left: u32,
    /// The cell typed into, and the corner of the selection across from it.
    pub cur: At,
    pub far: At,
    pub sel: Area,
    /// Bring this cell into view.
    pub follow: Option<At>,
}

impl View {
    pub fn new(sheet: u16) -> View {
        let first = at(0, 0);
        View {
            sheet,
            top: 0,
            left: 0,
            cur: first,
            far: first,
            sel: Area::one(first),
            follow: None,
        }
    }

    pub fn go(&mut self, p: At) {
        self.select(Area::one(p));
    }

    pub fn select(&mut self, a: Area) {
        (self.cur, self.far, self.sel) = (a.first(), a.last(), a);
        self.follow = Some(a.first());
    }

    /// The selection from the cell typed into to `p`.
    pub fn stretch(&mut self, p: At) {
        let mut a = Area::new(self.cur, p);
        // Whole rows and columns stay whole.
        if self.sel.whole_cols() {
            (a.r0, a.r1) = (0, ROWS - 1);
        }
        if self.sel.whole_rows() {
            (a.c0, a.c1) = (0, COLS - 1);
        }
        (self.far, self.sel, self.follow) = (p, a, Some(p));
    }
}

/// A row or a column in view: its number, where it starts (from the first
/// cell shown) and its size.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub i: u32,
    pub at: i32,
    pub size: i32,
}

/// The heights of rows that nobody chose: what is in them says.
#[derive(Default)]
pub struct Heights {
    changes: u64,
    known: BTreeMap<(u16, u32), i32>,
}

impl Heights {
    pub fn forget(&mut self) {
        self.known.clear();
    }

    pub fn of(&mut self, b: &Book, s: usize, row: u32) -> i32 {
        let sheet = &b.sheets[s];
        let run = sheet.rows.get(row);
        if run.hidden {
            return 0;
        }
        let usual = match run.size {
            0 => sheet.row as i32,
            n => i32::from(n),
        };
        if run.chosen {
            return usual;
        }
        if self.changes != b.changes {
            self.changes = b.changes;
            self.known.clear();
        }
        *self.known.entry((sheet.id, row)).or_insert_with(|| {
            let mut most = usual;
            let cells = Area::new(at(row, 0), at(row, COLS - 1));
            sheet.each(cells, |p, c| {
                // Cells that are one over several rows have their own room.
                let one = sheet.merged(p);
                if c.is_empty() || one.is_some_and(|m| m.rows() > 1) {
                    return;
                }
                let l = b.looks.get(c.look);
                let tall = line_height(style(l));
                let n = if l.wrap {
                    let one = one.unwrap_or(Area::one(p));
                    let w = (one.c0..=one.c1).map(|c| sheet.cols.size(c, sheet.col) as i32);
                    let w = w.sum::<i32>() - 2 * PAD;
                    let text = b.seen(s, p).map(|s| s.text).unwrap_or_default();
                    lines(style(l), &text, w).len() as i32
                } else {
                    1
                };
                most = most.max(n * tall + if n > 1 || tall > 21 { 8 } else { 5 });
            });
            most.min(1500)
        })
    }
}

/// How the letters of a cell are drawn: the four sizes there are.
pub fn style(l: &Look) -> Style {
    match (l.step(), l.bold) {
        (0, _) => Style::Small,
        (1, false) => Style::Body,
        (1, true) => Style::Strong,
        (2, _) => Style::Heading,
        _ => Style::Title,
    }
}

/// `text` in lines no wider than `w`.
fn lines(st: Style, text: &str, w: i32) -> Vec<&str> {
    let mut out = Vec::new();
    for part in text.split('\n') {
        let mut from = 0;
        for to in breaks(st, part, w.max(8)).into_iter().chain([part.len()]) {
            out.push(part[from..to].trim_end());
            from = to;
        }
    }
    out
}

/// Several cells that are one, as far as they are in view.
struct One {
    area: Area,
    /// All of it, along the columns from the first one shown.
    from: i32,
    to: i32,
    /// All of it down the window, and its part in view.
    y: i32,
    h: i32,
    seen: Rect,
}

/// Where the cells in view stand in the window.
pub struct Grid {
    pub r: Rect,
    pub s: usize,
    pub rtl: bool,
    /// The width of the rows' numbers.
    pub side: i32,
    pub cols: Vec<Line>,
    pub rows: Vec<Line>,
    /// How many of the rows and of the columns stay when the others move.
    stay: (usize, usize),
    ones: Vec<One>,
    /// Those of the rows in view, a little before the first column too.
    near: Vec<Area>,
}

/// The line before `i` that is not hidden.
fn before(axis: &Axis, i: u32) -> Option<u32> {
    let mut i = i.checked_sub(1)?;
    loop {
        let r = axis.get(i);
        if !r.hidden {
            return Some(i);
        }
        i = r.from.checked_sub(1)?;
    }
}

fn after(axis: &Axis, i: u32, most: u32) -> Option<u32> {
    let mut i = i + 1;
    while i < most {
        let r = axis.get(i);
        if !r.hidden {
            return Some(i);
        }
        i = r.to + 1;
    }
    None
}

/// The line `by` steps from `i`, over those that are hidden.
pub fn step(axis: &Axis, i: u32, by: i64, most: u32) -> u32 {
    let mut i = i;
    for _ in 0..by.unsigned_abs().min(2000) {
        let next = if by < 0 {
            before(axis, i)
        } else {
            after(axis, i, most)
        };
        match next {
            Some(n) => i = n,
            None => break,
        }
    }
    i
}

/// The first line to show so that `want` is in view, if `first` was.
fn first_for(
    axis: &Axis,
    first: u32,
    want: u32,
    room: i32,
    mut size: impl FnMut(u32) -> i32,
) -> u32 {
    if want <= first {
        return want;
    }
    let (mut from, mut used) = (want, size(want));
    while from > first {
        let Some(p) = before(axis, from) else { break };
        used += size(p);
        if used > room {
            return from;
        }
        from = p;
    }
    first
}

/// The first `n` lines, which stay in view; none if they leave no room for
/// the others.
fn staying(axis: &Axis, n: u32, room: i32, mut size: impl FnMut(u32) -> i32) -> Vec<Line> {
    let (mut out, mut i, mut x) = (Vec::new(), 0, 0);
    while i < n {
        let run = axis.get(i);
        if run.hidden {
            i = run.to + 1;
            continue;
        }
        let size = size(i).max(1);
        out.push(Line { i, at: x, size });
        x += size;
        if x > room * 6 / 10 {
            return Vec::new();
        }
        i += 1;
    }
    out
}

/// Where lines `from..=to` start and end, with what is not in view of them,
/// and where the part in view does.
fn extent(
    axis: &Axis,
    v: &[Line],
    (from, to): (u32, u32),
    mut size: impl FnMut(u32) -> i32,
) -> Option<[i32; 4]> {
    let first = v.iter().find(|l| l.i >= from && l.i <= to)?;
    let last = v.iter().rev().find(|l| l.i <= to)?;
    let seen = (first.at, last.at + last.size);
    let (mut start, mut end) = seen;
    let mut i = first.i;
    for _ in 0..300 {
        let Some(p) = before(axis, i).filter(|p| *p >= from) else {
            break;
        };
        start -= size(p);
        i = p;
    }
    let mut i = last.i;
    if v.last().is_some_and(|l| l.i == i) {
        for _ in 0..300 {
            let Some(n) = after(axis, i, to + 1) else {
                break;
            };
            end += size(n);
            i = n;
        }
    }
    Some([start, end, seen.0, seen.1])
}

impl Grid {
    pub fn new(b: &Book, v: &mut View, h: &mut Heights, r: Rect) -> Grid {
        let s = b.place(v.sheet).unwrap_or(0);
        let sheet = &b.sheets[s];
        let width = |c: u32| sheet.cols.size(c, sheet.col) as i32;
        let tall = r.h - HEAD;
        let side = |last: u32| {
            let digits = refs::name(at(last, 0)).len() as i32 - 1;
            (digits * 8 + 14).max(44)
        };
        let guess = side(v.top + 99);
        let held = sheet.frozen;
        let mut rows = staying(&sheet.rows, held.row, tall, |i| h.of(b, s, i));
        let mut cols = staying(&sheet.cols, held.col, r.w - guess, width);
        let stay = (rows.len(), cols.len());
        let first = at(
            if stay.0 > 0 { held.row } else { 0 },
            if stay.1 > 0 { held.col } else { 0 },
        );
        let end = |v: &[Line]| v.last().map_or(0, |l| l.at + l.size);
        (v.top, v.left) = (v.top.max(first.row), v.left.max(first.col));
        if let Some(p) = v.follow.take() {
            // Not under the bars at the end.
            if p.row >= first.row {
                let room = tall - end(&rows) - 12;
                v.top = first_for(&sheet.rows, v.top, p.row, room, |i| h.of(b, s, i));
            }
            if p.col >= first.col {
                let room = r.w - guess - end(&cols) - 12;
                v.left = first_for(&sheet.cols, v.left, p.col, room, width);
            }
        }
        let walk = |axis: &Axis,
                    out: &mut Vec<Line>,
                    (least, first, most): (u32, u32, u32),
                    room: i32,
                    size: &mut dyn FnMut(u32) -> i32| {
            let (mut i, mut x) = (first, end(out));
            if axis.get(i).hidden {
                let near = after(axis, i, most).or(before(axis, i));
                match near.filter(|n| *n >= least) {
                    Some(n) => i = n,
                    None => return,
                }
            }
            while x < room {
                let size = size(i).max(1);
                out.push(Line { i, at: x, size });
                x += size;
                match after(axis, i, most) {
                    Some(n) => i = n,
                    None => break,
                }
            }
        };
        let from = (first.row, v.top, ROWS);
        walk(&sheet.rows, &mut rows, from, tall, &mut |i| h.of(b, s, i));
        let side = side(rows.last().map_or(0, |l| l.i));
        let from = (first.col, v.left, COLS);
        walk(&sheet.cols, &mut cols, from, r.w - side, &mut |i| width(i));
        let mut g = Grid {
            r,
            s,
            rtl: sheet.rtl,
            side,
            cols,
            rows,
            stay,
            ones: Vec::new(),
            near: Vec::new(),
        };
        g.join(b, h);
        g
    }

    /// Find the cells in view that are one.
    fn join(&mut self, b: &Book, h: &mut Heights) {
        let sheet = &b.sheets[self.s];
        let ends = |v: &[Line]| Some((v.first()?.i, v.last()?.i));
        let (Some(rows), Some(cols)) = (ends(&self.rows), ends(&self.cols)) else {
            return;
        };
        let near =
            |m: &&Area| m.r1 >= rows.0 && m.r0 <= rows.1 && m.c1 + 40 >= cols.0 && m.c0 <= cols.1;
        self.near = sheet.merges.iter().filter(near).copied().collect();
        for a in &self.near {
            let width = |c: u32| sheet.cols.size(c, sheet.col) as i32;
            let across = extent(&sheet.cols, &self.cols, (a.c0, a.c1), width);
            let tall = |i: u32| h.of(b, self.s, i);
            let down = extent(&sheet.rows, &self.rows, (a.r0, a.r1), tall);
            let (Some(x), Some(y)) = (across, down) else {
                continue;
            };
            let top = self.r.y + HEAD;
            let (left, w) = self.across(x[2], x[3] - x[2]);
            self.ones.push(One {
                area: *a,
                from: x[0],
                to: x[1],
                y: top + y[0],
                h: y[1] - y[0],
                seen: Rect::new(left, top + y[2], w, y[3] - y[2]),
            });
        }
    }

    /// Whether `p`, in view, is a part of cells that are one.
    fn is_joined(&self, p: At) -> bool {
        self.near.iter().any(|a| a.has(p))
    }

    /// The columns in view, in parts that do not follow each other: those
    /// that stay, and the others.
    fn spans(&self, b: &Book) -> Vec<core::ops::Range<usize>> {
        let n = self.stay.1;
        let cols = &b.sheets[self.s].cols;
        match self.cols.get(n) {
            Some(l) if n > 0 && before(cols, l.i) != Some(self.cols[n - 1].i) => {
                vec![0..n, n..self.cols.len()]
            }
            _ => core::iter::once(0..self.cols.len()).collect(),
        }
    }

    /// The cells, without the letters and numbers round them.
    pub fn cells(&self) -> Rect {
        let x = if self.rtl {
            self.r.x
        } else {
            self.r.x + self.side
        };
        Rect::new(
            x,
            self.r.y + HEAD,
            (self.r.w - self.side).max(0),
            (self.r.h - HEAD).max(0),
        )
    }

    /// Pixels `from` to `from + w` along the columns, in the window.
    fn across(&self, from: i32, w: i32) -> (i32, i32) {
        let c = self.cells();
        if self.rtl {
            (c.x + c.w - from - w, w)
        } else {
            (c.x + from, w)
        }
    }

    fn cell(&self, col: &Line, row: &Line) -> Rect {
        let (x, w) = self.across(col.at, col.size);
        Rect::new(x, self.r.y + HEAD + row.at, w, row.size)
    }

    /// The part of `a` in view; where it goes on, its edge is outside.
    pub fn rect(&self, a: Area) -> Option<Rect> {
        let part = |v: &[Line], from: u32, to: u32| {
            let first = v.iter().find(|l| l.i >= from && l.i <= to)?;
            let last = v.iter().rev().find(|l| l.i <= to)?;
            let start = if v[0].i > from { -9 } else { first.at };
            let far = v[v.len() - 1].i < to;
            Some((start, last.at + last.size + if far { 9 } else { 0 }))
        };
        let (x0, x1) = part(&self.cols, a.c0, a.c1)?;
        let (y0, y1) = part(&self.rows, a.r0, a.r1)?;
        let (x, w) = self.across(x0, x1 - x0);
        Some(Rect::new(x, self.r.y + HEAD + y0, w, y1 - y0))
    }

    /// The place in a row of columns (or, `down`, a column of rows) under a
    /// pixel of the window; the nearest one beside them.
    pub fn line_at(&self, down: bool, p: (i32, i32)) -> usize {
        let c = self.cells();
        let (v, x) = match (down, self.rtl) {
            (true, _) => (&self.rows, p.1 - c.y),
            (_, true) => (&self.cols, c.x + c.w - 1 - p.0),
            _ => (&self.cols, p.0 - c.x),
        };
        v.partition_point(|l| l.at + l.size <= x)
            .min(v.len().saturating_sub(1))
    }

    pub fn at(&self, p: (i32, i32)) -> At {
        let i = |down: bool| {
            let v = if down { &self.rows } else { &self.cols };
            v.get(self.line_at(down, p)).map_or(0, |l| l.i)
        };
        at(i(true), i(false))
    }

    /// The line whose far edge is under the mouse, in the heads: to be made
    /// wider.
    pub fn edge_at(&self, down: bool, p: (i32, i32)) -> Option<Line> {
        let c = self.cells();
        let x = match (down, self.rtl) {
            (true, _) => p.1 - c.y,
            (_, true) => c.x + c.w - p.0,
            _ => p.0 - c.x,
        };
        let v = if down { &self.rows } else { &self.cols };
        v.iter()
            .rev()
            .find(|l| (l.at + l.size - x).abs() <= 4)
            .copied()
    }

    /// The columns' letters, and the rows' numbers.
    pub fn heads(&self, down: bool) -> Rect {
        let c = self.cells();
        if down {
            let x = if self.rtl { c.x + c.w } else { self.r.x };
            Rect::new(x, c.y, self.side, c.h)
        } else {
            Rect::new(c.x, self.r.y, c.w, HEAD)
        }
    }

    pub fn corner(&self) -> Rect {
        Rect::new(self.heads(true).x, self.r.y, self.side, HEAD)
    }

    /// How many lines are wholly in view, of those that move.
    pub fn whole(&self, down: bool) -> usize {
        let c = self.cells();
        let (v, room) = if down {
            (&self.rows[self.stay.0..], c.h)
        } else {
            (&self.cols[self.stay.1..], c.w)
        };
        v.iter().filter(|l| l.at + l.size <= room).count().max(1)
    }
}

/// What is written over part of a row.
struct Piece {
    text: String,
    look: Look,
    ink: u32,
    /// Its room, from the first cell shown, and where in it.
    from: i32,
    to: i32,
    side: Align,
}

/// How light a colour is, to 255.
fn light(c: u32) -> i32 {
    let part = |s: u32| (c >> s & 0xff) as i32;
    (part(16) * 54 + part(8) * 183 + part(0) * 19) / 256
}

/// Text that can be read on `under`: a colour of a file may be meant for
/// another one.
fn readable(ink: u32, under: u32) -> u32 {
    let (mut ink, to) = (ink, if light(under) > 127 { 0 } else { 0xff_ffff });
    for _ in 0..4 {
        if (light(ink) - light(under)).abs() >= 85 {
            break;
        }
        ink = blend(ink, to, 90);
    }
    ink
}

/// The number shorter, in a cell too narrow for all its digits.
fn shorter(b: &Book, v: Value, st: Style, room: i32) -> Option<String> {
    let Value::Num(v) = v else { return None };
    let fits = |t: &String| label_width(st, t) <= room;
    let whole = (0..9).rev().find_map(|n| {
        let t = format::plain(num::round(v, n, num::Way::Near), b.local);
        (fits(&t) && (v == 0.0 || t != "0")).then_some(t)
    });
    // With a power of ten: 1,23E+13.
    whole.or_else(|| {
        ["0.0000E+00", "0.000E+00", "0.00E+00", "0.0E+00", "0E+00"]
            .iter()
            .find_map(|code| {
                let shown = format::Format::new(code).number(v, b.local)?;
                fits(&shown.text).then_some(shown.text)
            })
    })
}

/// The colour under cells in which a text was found.
const FOUND: (u32, u32) = (0xffb300, 105);

/// Draw the cells in view. `skip`: the one being typed into; `found`: those
/// in which a text was found, row by row.
pub fn draw(ui: &mut Ui, b: &Book, g: &Grid, skip: Option<At>, found: &[At]) {
    let t = *ui.theme();
    let c = ui.canvas();
    let cells = g.cells();
    c.reset_clip();
    c.clip = cells;
    c.fill(cells, t.bg);
    let spans = g.spans(b);
    for row in &g.rows {
        for span in &spans {
            if spans.len() > 1 {
                let (from, to) = (g.cols[span.start], g.cols[span.end - 1]);
                let (x, w) = g.across(from.at, to.at + to.size - from.at);
                c.clip = Rect::new(x, cells.y, w, cells.h).intersect(&cells);
            }
            let from = found.partition_point(|p| p.row < row.i);
            let to = found.partition_point(|p| p.row <= row.i);
            draw_row(c, &t, b, g, (row, span.clone()), skip, &found[from..to]);
        }
    }
    for one in &g.ones {
        c.clip = one.seen.intersect(&cells);
        let p = one.area.first();
        let is = found.binary_search_by_key(&(p.row, p.col), |p| (p.row, p.col));
        draw_one(c, &t, b, g, one, skip, is.is_ok());
    }
    c.clip = cells;
    edges(c, &t, b, g);
    c.reset_clip();
}

/// What a cell of width `size` shows; its place is to be found.
struct Seen {
    piece: Piece,
    /// It may go over the empty cells beside it, for so much.
    need: i32,
    is_text: bool,
}

fn seen(t: &Theme, b: &Book, g: &Grid, p: At, size: i32) -> Option<Seen> {
    let mut l = b.look(g.s, p).clone();
    let mut s = b.seen(g.s, p)?;
    let st = style(&l);
    let value = b.sheets[g.s].value(p);
    let side = match l.side {
        Side::Left => Align::Left,
        Side::Right => Align::Right,
        Side::Middle => Align::Center,
        // Numbers at the end, texts at the start, the rest between.
        Side::Usual => match value {
            Value::Num(_) if s.number => {
                if g.rtl {
                    Align::Left
                } else {
                    Align::Right
                }
            }
            Value::Bool(_) | Value::Error(_) => Align::Center,
            _ if g.rtl => Align::Right,
            _ => Align::Left,
        },
    };
    let wrap = l.wrap;
    let need = label_width(st, &s.text) + 2 * PAD + i32::from(l.indent) * 10;
    let is_text = matches!(value, Value::Text(_));
    if need > size && !l.wrap && !is_text {
        let room = size - 2 * PAD + 6;
        let general = b.looks.format(l.format).is_general();
        let short = if general {
            shorter(b, value, st, room)
        } else {
            None
        };
        // Other programs' letters are narrower: a number that has room there
        // is a little smaller here.
        let smaller = Look {
            size: [90, 90, 110, 140][l.step()],
            ..l.clone()
        };
        if let Some(t) = short {
            s.text = t;
        } else if label_width(style(&smaller), &s.text) <= room {
            l = smaller;
        } else {
            let n = (room / label_width(st, "#").max(1)).max(1);
            s.text = core::iter::repeat_n('#', n as usize).collect();
        }
    }
    if s.never {
        let n = (size - 2 * PAD) / label_width(st, "#").max(1);
        s.text = core::iter::repeat_n('#', n.max(1) as usize).collect();
    }
    let ink = match (s.color.or(l.color), l.fill) {
        (Some(ink), under) => readable(ink, under.unwrap_or(t.bg)),
        (None, Some(under)) if light(under) > 127 => 0x14181f,
        (None, Some(_)) => 0xf4f6fa,
        (None, None) => t.text,
    };
    Some(Seen {
        piece: Piece {
            text: s.text,
            ink,
            from: 0,
            to: size,
            side,
            look: l,
        },
        need: if wrap { 0 } else { need },
        is_text,
    })
}

/// The text drawn in a cell of a width, and its letters.
#[cfg(test)]
pub fn shown(t: &Theme, b: &Book, g: &Grid, p: At, size: i32) -> (String, Style) {
    let s = seen(t, b, g, p, size).expect("the cell shows nothing");
    (s.piece.text, style(&s.piece.look))
}

/// Several cells that are one, over the cells drawn.
fn draw_one(
    c: &mut Canvas,
    t: &Theme,
    b: &Book,
    g: &Grid,
    one: &One,
    skip: Option<At>,
    found: bool,
) {
    let p = one.area.first();
    let l = b.look(g.s, p);
    c.fill(one.seen, l.fill.unwrap_or(t.bg));
    if found {
        c.shade(one.seen, FOUND.0, FOUND.1);
    }
    let (x, w) = g.across(one.from, one.to - one.from);
    if b.sheets[g.s].grid {
        c.shade(Rect::new(x, one.y + one.h - 1, w, 1), t.text, 34);
        let end = if g.rtl { x } else { x + w - 1 };
        c.shade(Rect::new(end, one.y, 1, one.h - 1), t.text, 34);
    }
    if skip == Some(p) {
        return;
    }
    if let Some(s) = seen(t, b, g, p, w) {
        let piece = Piece {
            from: one.from,
            to: one.to,
            ..s.piece
        };
        write(c, &piece, g, one.y, one.h);
    }
}

/// The cells of `span` in a row.
fn draw_row(
    c: &mut Canvas,
    t: &Theme,
    b: &Book,
    g: &Grid,
    (row, span): (&Line, core::ops::Range<usize>),
    skip: Option<At>,
    found: &[At],
) {
    let sheet = &b.sheets[g.s];
    let y = g.r.y + HEAD + row.at;
    // Whether the line at the end of each column is drawn.
    let mut open = vec![true; g.cols.len()];
    let mut pieces: Vec<Piece> = Vec::new();
    // Whether a text beside `p` goes on over it.
    let empty = |p: At| sheet.get(p).is_empty() && skip != Some(p) && !g.is_joined(p);
    // A long text of a cell before the first one shown.
    let first = g.cols.get(span.start).map_or(0, |l| l.i);
    let least = match span.start {
        0 => 0,
        n => g.cols[n - 1].i + 1,
    };
    let start = g.cols.get(span.start).map_or(0, |l| l.at);
    let mut away = 0;
    for col in (first.saturating_sub(40).max(least)..first).rev() {
        away += sheet.cols.size(col, sheet.col) as i32;
        let p = at(row.i, col);
        if empty(p) {
            continue;
        }
        let l = b.look(g.s, p);
        let side = if g.rtl { Side::Right } else { Side::Left };
        if skip != Some(p)
            && !g.is_joined(p)
            && !l.wrap
            && (l.side == Side::Usual || l.side == side)
            && let Some(s) = b.seen(g.s, p).filter(|s| !s.number)
            && matches!(sheet.value(p), Value::Text(_))
        {
            let mut to = start + label_width(style(l), &s.text) + 2 * PAD - away;
            for k in span.clone() {
                let col = &g.cols[k];
                if to <= col.at {
                    break;
                }
                if !empty(at(row.i, col.i)) {
                    to = to.min(col.at);
                    break;
                }
                if to > col.at + col.size {
                    open[k] = false;
                }
            }
            if to > start {
                pieces.push(Piece {
                    ink: s.color.or(l.color).unwrap_or(t.text),
                    text: s.text,
                    look: l.clone(),
                    from: start - away,
                    to,
                    side: if g.rtl { Align::Right } else { Align::Left },
                });
            }
        }
        break;
    }
    for k in span.clone() {
        let col = &g.cols[k];
        let p = at(row.i, col.i);
        if g.is_joined(p) {
            continue;
        }
        if let Some(f) = b.look(g.s, p).fill {
            c.fill(g.cell(col, row), f);
        }
        if found.contains(&p) {
            c.shade(g.cell(col, row), FOUND.0, FOUND.1);
        }
        if skip == Some(p) {
            continue;
        }
        let Some(s) = seen(t, b, g, p, col.size) else {
            continue;
        };
        let (mut from, mut to) = (col.at, col.at + col.size);
        let over = s.need - col.size;
        if over > 0 && s.is_text {
            // Over the empty cells beside it.
            let empty = |k: usize| empty(at(row.i, g.cols[k].i));
            let at_start = (s.piece.side == Align::Left) != g.rtl;
            let (mut more, mut less) = match s.piece.side {
                Align::Center => (over / 2, over / 2),
                _ if at_start => (over, 0),
                _ => (0, over),
            };
            let mut j = k;
            while more > 0 && j + 1 < span.end && empty(j + 1) {
                open[j] = false;
                j += 1;
                more -= g.cols[j].size;
                to += g.cols[j].size;
            }
            let mut j = k;
            while less > 0 && j > span.start && empty(j - 1) {
                j -= 1;
                open[j] = false;
                less -= g.cols[j].size;
                from -= g.cols[j].size;
            }
        }
        pieces.push(Piece {
            from,
            to,
            ..s.piece
        });
    }
    if sheet.grid {
        for k in span {
            let r = g.cell(&g.cols[k], row);
            c.shade(Rect::new(r.x, r.y + r.h - 1, r.w, 1), t.text, 34);
            if open[k] {
                let x = if g.rtl { r.x } else { r.x + r.w - 1 };
                c.shade(Rect::new(x, r.y, 1, r.h - 1), t.text, 34);
            }
        }
    }
    for p in &pieces {
        write(c, p, g, y, row.size);
    }
}

/// The letters of a cell, in its row at `y`.
fn write(c: &mut Canvas, p: &Piece, g: &Grid, y: i32, h: i32) {
    let l = &p.look;
    let st = style(l);
    let (x, w) = g.across(p.from, p.to - p.from);
    let indent = i32::from(l.indent) * 10;
    let (left, right) = match p.side {
        Align::Right => (PAD, PAD + indent),
        Align::Center => (PAD, PAD),
        _ => (PAD + indent, PAD),
    };
    let room = w - left - right;
    let one = line_height(st);
    let all: Vec<Cow<str>> = if l.wrap {
        lines(st, &p.text, room)
            .into_iter()
            .map(Cow::Borrowed)
            .collect()
    } else if p.text.contains('\n') {
        vec![Cow::Owned(p.text.replace('\n', " "))]
    } else {
        vec![Cow::Borrowed(p.text.as_str())]
    };
    let tall = all.len() as i32 * one;
    let gap = if h > 30 { 3 } else { (h - one).max(0) / 2 };
    let mut top = match l.height {
        _ if tall >= h => y + if all.len() > 1 { 1 } else { (h - tall) / 2 },
        Height::Top => y + gap,
        Height::Middle => y + (h - tall) / 2,
        Height::Usual => y + h - tall - gap,
    };
    let was = c.clip;
    c.clip = Rect::new(x, y, w - 1, h - 1).intersect(&was);
    for line in &all {
        let wide = label_width(st, line);
        let at = match p.side {
            Align::Right => x + w - right - wide,
            Align::Center => x + (w - wide) / 2,
            _ => x + left,
        };
        if top + one > was.y && top < was.y + was.h {
            c.label(st, at, top, line, p.ink);
            if l.underline {
                c.fill(Rect::new(at, top + one * 7 / 8, wide, 1), p.ink);
            }
            if l.strike {
                c.fill(Rect::new(at, top + one * 9 / 16, wide, 1), p.ink);
            }
        }
        top += one;
    }
    c.clip = was;
}

/// The lines round cells.
fn edges(c: &mut Canvas, t: &Theme, b: &Book, g: &Grid) {
    for row in &g.rows {
        for col in &g.cols {
            let p = at(row.i, col.i);
            let l = b.look(g.s, p);
            if l.edges.iter().all(|e| e.line == Stroke::None) {
                continue;
            }
            // Cells that are one have lines only round all of them.
            let one = g.near.iter().find(|a| a.has(p));
            let inside = one.map_or([false; 4], |a| {
                [p.col > a.c0, p.col < a.c1, p.row > a.r0, p.row < a.r1]
            });
            let r = g.cell(col, row);
            // On the thin lines between cells, which are the last pixel of
            // the cell before.
            let (left, right) = (r.x - i32::from(!g.rtl), r.x + r.w - i32::from(!g.rtl));
            let (top, bottom) = (r.y - 1, r.y + r.h - 1);
            for (i, e) in l.edges.iter().enumerate().filter(|(i, _)| !inside[*i]) {
                let ink = e.color.map_or(t.text, |c| readable(c, t.bg));
                // The first two are at the start and at the end.
                let x = if (i == 0) != g.rtl { left } else { right };
                let down = i < 2;
                let (a, z) = if down { (top, bottom) } else { (left, right) };
                let mut put = |from: i32, to: i32, off: i32, thick: i32| {
                    let r = if down {
                        Rect::new(x + off, from, thick, to - from)
                    } else {
                        Rect::new(
                            from,
                            if i == 2 { top } else { bottom } + off,
                            to - from,
                            thick,
                        )
                    };
                    c.fill(r, ink);
                };
                match e.line {
                    Stroke::None => {}
                    Stroke::Thin => put(a, z + 1, 0, 1),
                    Stroke::Medium => put(a, z + 1, -1, 2),
                    Stroke::Thick => put(a - 1, z + 2, -1, 3),
                    Stroke::Double => {
                        put(a, z + 1, -1, 1);
                        put(a, z + 1, 1, 1);
                    }
                    Stroke::Dashed => {
                        let mut p = a;
                        while p < z {
                            put(p, (p + 4).min(z + 1), 0, 1);
                            p += 7;
                        }
                    }
                }
            }
        }
    }
}

/// The letters and numbers round the cells; those of `sel` are marked.
pub fn draw_heads(ui: &mut Ui, g: &Grid, sel: Area) {
    let t = *ui.theme();
    let marked = blend(t.card, t.accent, 60);
    for down in [false, true] {
        let area = g.heads(down);
        ui.canvas().reset_clip();
        ui.canvas().clip = area;
        ui.canvas().fill(area, t.card);
        let v = if down { &g.rows } else { &g.cols };
        let (from, to) = if down {
            (sel.r0, sel.r1)
        } else {
            (sel.c0, sel.c1)
        };
        for l in v {
            let r = if down {
                Rect::new(area.x, area.y + l.at, area.w, l.size)
            } else {
                let (x, w) = g.across(l.at, l.size);
                Rect::new(x, area.y, w, HEAD)
            };
            let on = (from..=to).contains(&l.i);
            if on {
                ui.canvas().fill(r, marked);
            }
            let x = if g.rtl { r.x } else { r.x + r.w - 1 };
            let c = ui.canvas();
            c.shade(Rect::new(r.x, r.y + r.h - 1, r.w, 1), t.text, 34);
            c.shade(Rect::new(x, r.y, 1, r.h - 1), t.text, 34);
            let mut name = String::new();
            if down {
                name.push_str(&refs::name(at(l.i, 0))[1..]);
            } else {
                refs::col_name(&mut name, l.i);
            }
            if label_width(Style::Small, &name) <= r.w && r.h >= 12 {
                let ink = if on { t.text } else { t.muted };
                ui.text_color(r, &name, Style::Small, Align::Center, ink);
            }
        }
    }
    let r = g.corner();
    let c = ui.canvas();
    c.reset_clip();
    c.fill(r, t.card);
    c.shade(Rect::new(r.x, r.y + r.h - 1, r.w, 1), t.text, 34);
    let x = if g.rtl { r.x } else { r.x + r.w - 1 };
    c.shade(Rect::new(x, r.y, 1, r.h - 1), t.text, 34);
}

/// The lines after which the cells move.
pub fn draw_held(ui: &mut Ui, g: &Grid) {
    let t = *ui.theme();
    let c = ui.canvas();
    let end = |v: &[Line], n: usize| n.checked_sub(1).map(|n| v[n].at + v[n].size);
    let all = g.cells();
    if let Some(y) = end(&g.rows, g.stay.0) {
        c.shade(Rect::new(g.r.x, all.y + y - 1, g.r.w, 1), t.text, 130);
    }
    if let Some(x) = end(&g.cols, g.stay.1) {
        let x = if g.rtl {
            all.x + all.w - x
        } else {
            all.x + x - 1
        };
        c.shade(Rect::new(x, g.r.y, 1, g.r.h), t.text, 130);
    }
}

/// A frame round `r`, `thick` inwards.
pub fn frame(c: &mut Canvas, r: Rect, ink: u32, thick: i32) {
    c.fill(Rect::new(r.x, r.y, r.w, thick), ink);
    c.fill(Rect::new(r.x, r.y + r.h - thick, r.w, thick), ink);
    c.fill(Rect::new(r.x, r.y, thick, r.h), ink);
    c.fill(Rect::new(r.x + r.w - thick, r.y, thick, r.h), ink);
}

/// The same in dashes.
pub fn dashes(c: &mut Canvas, r: Rect, ink: u32) {
    let mut x = 0;
    while x < r.w {
        let w = 6.min(r.w - x);
        c.fill(Rect::new(r.x + x, r.y, w, 2), ink);
        c.fill(Rect::new(r.x + x, r.y + r.h - 2, w, 2), ink);
        x += 10;
    }
    let mut y = 0;
    while y < r.h {
        let h = 6.min(r.h - y);
        c.fill(Rect::new(r.x, r.y + y, 2, h), ink);
        c.fill(Rect::new(r.x + r.w - 2, r.y + y, 2, h), ink);
        y += 10;
    }
}

/// The width that what is in column `col` needs.
pub fn fitting(b: &Book, s: usize, col: u32) -> i32 {
    let sheet = &b.sheets[s];
    let (mut most, mut left) = (0, 5000);
    sheet.each(Area::new(at(0, col), at(ROWS - 1, col)), |p, c| {
        if c.is_empty() || left == 0 || sheet.merged(p).is_some() {
            return;
        }
        left -= 1;
        if let Some(seen) = b.seen(s, p) {
            let l = b.looks.get(c.look);
            let w = seen
                .text
                .split('\n')
                .map(|t| label_width(style(l), t))
                .max();
            most = most.max(w.unwrap_or(0) + i32::from(l.indent) * 10);
        }
    });
    if most == 0 {
        sheet.col as i32
    } else {
        (most + 2 * PAD + 2).clamp(24, 700)
    }
}

/// Wider columns for the numbers in `a` that do not fit, where nobody chose
/// the width: a number cut short says nothing.
pub fn wider(b: &Book, s: usize, a: Area) -> Vec<(u32, u16)> {
    let sheet = &b.sheets[s];
    let mut need: BTreeMap<u32, i32> = BTreeMap::new();
    let mut left = 20_000;
    sheet.each(a, |p, c| {
        if left == 0 || !matches!(c.value, Value::Num(_)) || sheet.merged(p).is_some() {
            return;
        }
        left -= 1;
        if let Some(seen) = b.seen(s, p).filter(|s| !s.never) {
            let w = label_width(style(b.looks.get(c.look)), &seen.text) + 2 * PAD + 2;
            let most = need.entry(p.col).or_default();
            *most = (*most).max(w);
        }
    });
    let narrow = |(c, w): (u32, i32)| {
        let run = sheet.cols.get(c);
        let now = sheet.cols.size(c, sheet.col) as i32;
        (!run.chosen && !run.hidden && w > now).then_some((c, w.min(700) as u16))
    };
    need.into_iter().filter_map(narrow).collect()
}
