// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! One sheet: its cells in blocks of 32 rows by 8 columns, and the sizes of
//! its rows and columns. A cell takes no memory of its own, so that filling
//! or clearing 100,000 of them stays quick.

use crate::refs::{Area, At, COLS, ROWS, at};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// What is wrong with a cell, as it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Null,
    Div0,
    Value,
    Ref,
    Name,
    Num,
    NotThere,
    /// The cell needs itself.
    Circle,
}

impl Error {
    pub const ALL: [Error; 8] = [
        Error::Null,
        Error::Div0,
        Error::Value,
        Error::Ref,
        Error::Name,
        Error::Num,
        Error::NotThere,
        Error::Circle,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Error::Null => "#NULL!",
            Error::Div0 => "#DIV/0!",
            Error::Value => "#VALUE!",
            Error::Ref => "#REF!",
            Error::Name => "#NAME?",
            Error::Num => "#NUM!",
            Error::NotThere => "#N/A",
            Error::Circle => "#CIRC!",
        }
    }

    pub fn read(s: &str) -> Option<Error> {
        Error::ALL
            .into_iter()
            .find(|e| e.text().eq_ignore_ascii_case(s))
    }
}

/// What a cell holds, or its formula came to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Num(f64),
    Bool(bool),
    /// By its number in the book's texts.
    Text(u32),
    Error(Error),
}

/// All there is in one cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    pub value: Value,
    /// Its formula, by number; 0: none.
    pub formula: u32,
    /// Its look, by number; 0: the plain one.
    pub look: u16,
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        self.value == Value::Empty && self.formula == 0
    }

    pub fn is_nothing(&self) -> bool {
        self.is_empty() && self.look == 0
    }
}

const HIGH: u32 = 32;
const WIDE: u32 = 8;
const SIZE: usize = (HIGH * WIDE) as usize;

/// A mark on some cells of a block.
pub type Marks = [u64; SIZE / 64];

/// The marks kept while the book is worked out again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Changed, or needs something that changed.
    Touched,
    /// Its formula is still to be worked out.
    Waits,
    /// It is being worked out.
    Busy,
    /// It is in the order of working out.
    Listed,
}

const MARKS: usize = 4;
const NONE: [Marks; MARKS] = [[0; SIZE / 64]; MARKS];

struct Block {
    kind: [u8; SIZE],
    look: [u16; SIZE],
    formula: [u32; SIZE],
    value: [u64; SIZE],
    /// Cells that are not nothing.
    used: u16,
    marks: [Marks; MARKS],
}

fn pack(v: Value) -> (u8, u64) {
    match v {
        Value::Empty => (0, 0),
        Value::Num(n) => (1, n.to_bits()),
        Value::Bool(b) => (2, u64::from(b)),
        Value::Text(t) => (3, u64::from(t)),
        Value::Error(e) => (4, e as u64),
    }
}

impl Block {
    fn new() -> Box<Block> {
        Box::new(Block {
            kind: [0; SIZE],
            look: [0; SIZE],
            formula: [0; SIZE],
            value: [0; SIZE],
            used: 0,
            marks: NONE,
        })
    }

    fn value(&self, i: usize) -> Value {
        let v = self.value[i];
        match self.kind[i] {
            0 => Value::Empty,
            1 => Value::Num(f64::from_bits(v)),
            2 => Value::Bool(v != 0),
            3 => Value::Text(v as u32),
            _ => Value::Error(Error::ALL[v as usize % 8]),
        }
    }

    fn cell(&self, i: usize) -> Cell {
        Cell {
            value: self.value(i),
            formula: self.formula[i],
            look: self.look[i],
        }
    }

    fn set(&mut self, i: usize, c: Cell) {
        let was = !self.cell(i).is_nothing();
        (self.kind[i], self.value[i]) = pack(c.value);
        self.formula[i] = c.formula;
        self.look[i] = c.look;
        self.used = self.used + u16::from(!c.is_nothing()) - u16::from(was);
    }
}

fn key(a: At) -> (u32, usize) {
    let k = ((a.row / HIGH) << 11) | (a.col / WIDE);
    (k, (a.row % HIGH * WIDE + a.col % WIDE) as usize)
}

/// Areas that share no cell: of two that do, the first.
pub fn apart(all: Vec<Area>) -> Vec<Area> {
    // By rows, so that only those near each other are compared.
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|i| (all[*i].r0, all[*i].c0));
    let mut out: Vec<Area> = Vec::with_capacity(all.len());
    let mut open: Vec<Area> = Vec::new();
    for i in order {
        let a = all[i];
        open.retain(|o| o.r1 >= a.r0);
        if open.iter().all(|o| o.meet(&a).is_none()) {
            open.push(a);
            out.push(a);
        }
    }
    out
}

fn corner(k: u32) -> At {
    at((k >> 11) * HIGH, (k & 0x7ff) * WIDE)
}

/// The sizes, looks and hiding of rows or of columns: what is not said here
/// is as usual.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Axis {
    runs: Vec<Run>,
}

/// Lines beside each other that are the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: u32,
    pub to: u32,
    /// Pixels; 0: the usual.
    pub size: u16,
    /// The look of cells that have none; 0: none.
    pub look: u16,
    pub hidden: bool,
    /// The size was chosen by a person, not by what is in it.
    pub chosen: bool,
    /// How deep it is in groups that can be folded, and whether the group
    /// beside it is.
    pub level: u8,
    pub folded: bool,
}

impl Run {
    fn plain(from: u32, to: u32) -> Run {
        Run {
            from,
            to,
            size: 0,
            look: 0,
            hidden: false,
            chosen: false,
            level: 0,
            folded: false,
        }
    }

    fn is_plain(&self) -> bool {
        *self == Run::plain(self.from, self.to)
    }

    fn like(&self, o: &Run) -> bool {
        Run {
            from: o.from,
            to: o.to,
            ..*self
        } == *o
    }
}

impl Sheet {
    /// The rows a filter hides are among these.
    pub fn filter(&self) -> Option<Area> {
        self.own.filter.and_then(|a| self.own.after(a))
    }

    /// The cells that are one with `a`.
    pub fn merged(&self, a: At) -> Option<Area> {
        self.merges.iter().find(|m| m.has(a)).copied()
    }
}

impl Axis {
    pub fn get(&self, i: u32) -> Run {
        let n = self.runs.partition_point(|r| r.to < i);
        match self.runs.get(n) {
            Some(r) if r.from <= i => *r,
            _ => Run::plain(i, i),
        }
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// Change the lines `from..=to`, each by its own state.
    pub fn change(&mut self, from: u32, to: u32, f: impl Fn(&mut Run)) {
        let mut out: Vec<Run> = Vec::with_capacity(self.runs.len() + 3);
        let mut push = |r: Run| {
            if r.from > r.to || r.is_plain() {
                return;
            }
            match out.last_mut() {
                Some(l) if l.to + 1 == r.from && l.like(&r) => l.to = r.to,
                _ => out.push(r),
            }
        };
        let changed = |a: u32, b: u32, r: &Run| {
            let mut n = Run {
                from: a,
                to: b,
                ..*r
            };
            f(&mut n);
            (n.from, n.to) = (a, b);
            n
        };
        let mut next = from; // the first line not changed yet
        for r in &self.runs {
            if r.to < from {
                push(*r);
                continue;
            }
            if r.from > to {
                if next <= to {
                    push(changed(next, to, &Run::plain(0, 0)));
                    next = to + 1;
                }
                push(*r);
                continue;
            }
            if r.from < from {
                push(Run { to: from - 1, ..*r });
            }
            if r.from > next {
                push(changed(next, r.from - 1, &Run::plain(0, 0)));
            }
            let (a, b) = (r.from.max(from), r.to.min(to));
            push(changed(a, b, r));
            next = b + 1;
            if r.to > to {
                push(Run { from: to + 1, ..*r });
            }
        }
        if next <= to {
            push(changed(next, to, &Run::plain(0, 0)));
        }
        self.runs = out;
    }

    /// Put `n` lines like the one before in at `i`; the last ones fall off.
    pub fn insert(&mut self, i: u32, n: u32, most: u32) {
        let before = if i > 0 {
            Run {
                hidden: false,
                folded: false,
                ..self.get(i - 1)
            }
        } else {
            Run::plain(0, 0)
        };
        let mut out = Axis::default();
        for r in &self.runs {
            if r.from < i {
                out.runs.push(Run {
                    to: r.to.min(i - 1),
                    ..*r
                });
            }
        }
        for r in &self.runs {
            if r.to >= i && r.from.max(i) + n < most {
                out.runs.push(Run {
                    from: r.from.max(i) + n,
                    to: (r.to + n).min(most - 1),
                    ..*r
                });
            }
        }
        out.change(i, (i + n).min(most) - 1, |r| {
            (r.size, r.look, r.chosen) = (before.size, before.look, before.chosen);
        });
        *self = out;
    }

    pub fn delete(&mut self, i: u32, n: u32) {
        let mut out = Axis::default();
        for r in &self.runs {
            if r.from < i {
                out.runs.push(Run {
                    to: r.to.min(i - 1),
                    ..*r
                });
            }
            if r.to >= i + n {
                out.runs.push(Run {
                    from: r.from.max(i + n) - n,
                    to: r.to - n,
                    ..*r
                });
            }
        }
        *self = out;
    }

    /// Where line `i` starts, in pixels, if a usual line has `usual`.
    pub fn start(&self, i: u32, usual: u32) -> i64 {
        let mut at = i64::from(i) * i64::from(usual);
        for r in self.runs.iter().take_while(|r| r.from < i) {
            let n = i64::from(r.to.min(i - 1) - r.from + 1);
            at += n * (i64::from(self.size_of(r, usual)) - i64::from(usual));
        }
        at
    }

    pub fn size(&self, i: u32, usual: u32) -> u32 {
        self.size_of(&self.get(i), usual)
    }

    fn size_of(&self, r: &Run, usual: u32) -> u32 {
        match (r.hidden, r.size) {
            (true, _) => 0,
            (_, 0) => usual,
            (_, s) => u32::from(s),
        }
    }

    /// The line at pixel `x`, and where it starts.
    pub fn at(&self, x: i64, usual: u32, most: u32) -> (u32, i64) {
        let x = x.max(0);
        let u = i64::from(usual.max(1));
        let (mut line, mut start) = (0u32, 0i64);
        for r in &self.runs {
            let plain = i64::from(r.from - line) * u;
            if x < start + plain {
                break;
            }
            start += plain;
            let size = i64::from(self.size_of(r, usual));
            let all = size * i64::from(r.to - r.from + 1);
            if x < start + all {
                let n = (x - start) / size;
                return (r.from + n as u32, start + n * size);
            }
            start += all;
            line = r.to + 1;
        }
        let n = ((x - start) / u).min(i64::from(most.saturating_sub(line + 1)));
        (line.min(most - 1) + n as u32, start + n * u)
    }
}

/// The usual sizes, in pixels.
pub const ROW: u32 = 26;
pub const COL: u32 = 96;

pub struct Sheet {
    /// Its number, which it keeps when it is moved or named anew.
    pub id: u16,
    pub name: String,
    blocks: BTreeMap<u32, Box<Block>>,
    pub rows: Axis,
    pub cols: Axis,
    /// The sizes of rows and columns that have none of their own.
    pub row: u32,
    pub col: u32,
    /// Column A is on the right.
    pub rtl: bool,
    pub grid: bool,
    pub hidden: bool,
    /// Its tab's colour.
    pub color: Option<u32>,
    /// Cells that are one.
    pub merges: Vec<Area>,
    /// The first rows and columns that always stay in sight.
    pub frozen: At,
    pub own: crate::kept::Own,
}

impl Sheet {
    pub fn new(id: u16, name: &str) -> Sheet {
        Sheet {
            id,
            name: name.into(),
            blocks: BTreeMap::new(),
            rows: Axis::default(),
            cols: Axis::default(),
            row: ROW,
            col: COL,
            rtl: false,
            grid: true,
            hidden: false,
            color: None,
            merges: Vec::new(),
            frozen: At { row: 0, col: 0 },
            own: crate::kept::Own::default(),
        }
    }

    pub fn get(&self, a: At) -> Cell {
        let (k, i) = key(a);
        self.blocks.get(&k).map_or(Cell::default(), |b| b.cell(i))
    }

    pub fn value(&self, a: At) -> Value {
        let (k, i) = key(a);
        self.blocks.get(&k).map_or(Value::Empty, |b| b.value(i))
    }

    /// The value, unless its formula is still to be worked out.
    pub fn known(&self, a: At) -> Option<Value> {
        let (k, i) = key(a);
        let Some(b) = self.blocks.get(&k) else {
            return Some(Value::Empty);
        };
        let waits = b.marks[Mark::Waits as usize][i / 64] >> (i % 64) & 1 != 0;
        (!waits).then(|| b.value(i))
    }

    /// No cell below this row holds anything.
    pub fn end(&self) -> u32 {
        self.blocks
            .last_key_value()
            .map_or(0, |(k, _)| corner(*k).row + HIGH - 1)
    }

    /// The look a cell shows: its own, or its row's or column's.
    pub fn look(&self, a: At) -> u16 {
        match self.get(a) {
            c if c.look != 0 || !c.is_empty() => c.look,
            _ => self.line_look(a),
        }
    }

    /// The look of cells there that have none.
    pub fn line_look(&self, a: At) -> u16 {
        match self.rows.get(a.row).look {
            0 => self.cols.get(a.col).look,
            l => l,
        }
    }

    pub fn set(&mut self, a: At, c: Cell) {
        let (k, i) = key(a);
        if c.is_nothing() {
            if let Some(b) = self.blocks.get_mut(&k) {
                b.set(i, c);
                if b.used == 0 && b.marks == NONE {
                    self.blocks.remove(&k);
                }
            }
            return;
        }
        self.blocks.entry(k).or_insert_with(Block::new).set(i, c);
    }

    pub fn set_value(&mut self, a: At, v: Value) {
        self.set(
            a,
            Cell {
                value: v,
                ..self.get(a)
            },
        );
    }

    pub fn has_mark(&self, a: At, m: Mark) -> bool {
        let (k, i) = key(a);
        let bit = 1 << (i % 64);
        self.blocks
            .get(&k)
            .is_some_and(|b| b.marks[m as usize][i / 64] & bit != 0)
    }

    /// Mark a cell, or take its mark away; whether that changed it.
    pub fn mark(&mut self, a: At, m: Mark, on: bool) -> bool {
        let (k, i) = key(a);
        if !on && !self.blocks.contains_key(&k) {
            return false;
        }
        let b = self.blocks.entry(k).or_insert_with(Block::new);
        let w = &mut b.marks[m as usize][i / 64];
        let was = *w;
        if on {
            *w |= 1 << (i % 64);
        } else {
            *w &= !(1 << (i % 64));
        }
        was != *w
    }

    /// Whether any cell of `a` has the mark.
    pub fn any_mark(&self, a: Area, m: Mark) -> bool {
        let mut found = false;
        self.each_block(a, |k, b| {
            let marks = &b.marks[m as usize];
            if marks.iter().any(|w| *w != 0) {
                found = in_block(k, a).any(|(_, i)| marks[i / 64] >> (i % 64) & 1 != 0);
            }
            found
        });
        found
    }

    /// The cells of `a` whose formulas are still to be worked out.
    pub fn waiting(&self, a: Area, mut f: impl FnMut(At)) {
        self.each_block(a, |k, b| {
            let waits = &b.marks[Mark::Waits as usize];
            if waits.iter().any(|w| *w != 0) {
                in_block(k, a)
                    .filter(|(_, i)| waits[i / 64] >> (i % 64) & 1 != 0)
                    .for_each(|(p, _)| f(p));
            }
            false
        });
    }

    pub fn clear_marks(&mut self, m: Mark) {
        for b in self.blocks.values_mut() {
            b.marks[m as usize] = [0; SIZE / 64];
        }
        // Blocks that were there only for their marks.
        if self.blocks.values().any(|b| b.used == 0 && b.marks == NONE) {
            self.blocks.retain(|_, b| b.used != 0 || b.marks != NONE);
        }
    }

    /// Every block that has cells of `a`, by rows, until `f` says to stop.
    fn each_block<'a>(&'a self, a: Area, mut f: impl FnMut(u32, &'a Block) -> bool) {
        let (b0, b1) = (a.c0 / WIDE, a.c1 / WIDE);
        let end = (a.r1 / HIGH) << 11 | b1;
        let mut from = (a.r0 / HIGH) << 11 | b0;
        while from <= end {
            // The blocks beside each other, then on to the next that is there.
            let row = from >> 11 << 11;
            for (&k, b) in self.blocks.range(from..=(row | b1)) {
                if f(k, b) {
                    return;
                }
            }
            let Some((&k, _)) = self.blocks.range((row | b1) + 1..).next() else {
                return;
            };
            let row = k >> 11 << 11;
            from = match k & 0x7ff {
                c if c > b1 => (row | b0) + (1 << 11),
                c => row | c.max(b0),
            };
        }
    }

    /// Every cell of `a` that is not nothing, with what is in it: block by
    /// block, which is not row by row.
    pub fn each(&self, a: Area, mut f: impl FnMut(At, Cell)) {
        self.each_block(a, |k, b| {
            if b.used > 0 {
                for (p, i) in in_block(k, a) {
                    if b.kind[i] != 0 || b.formula[i] != 0 || b.look[i] != 0 {
                        f(p, b.cell(i));
                    }
                }
            }
            false
        });
    }

    /// The values of `a` in no order, with whether each still waits to be
    /// worked out; until `f` says to stop.
    pub fn values(&self, a: Area, mut f: impl FnMut(At, Value, bool) -> bool) {
        self.each_block(a, |k, b| {
            if b.used == 0 {
                return false;
            }
            let waits = &b.marks[Mark::Waits as usize];
            for (p, i) in in_block(k, a) {
                if b.kind[i] != 0 || b.formula[i] != 0 {
                    let w = waits[i / 64] >> (i % 64) & 1 != 0;
                    if f(p, b.value(i), w) {
                        return true;
                    }
                }
            }
            false
        });
    }

    /// The same cells, row by row.
    pub fn each_by_row(&self, a: Area, mut f: impl FnMut(At, Cell)) {
        let mut row = a.r0 / HIGH;
        loop {
            let from = row << 11;
            let Some((&k, _)) = self.blocks.range(from..).next() else {
                return;
            };
            row = k >> 11;
            if row > a.r1 / HIGH {
                return;
            }
            let line: Vec<(u32, &Box<Block>)> = self
                .blocks
                .range((row << 11) | (a.c0 / WIDE)..=(row << 11) | (a.c1 / WIDE))
                .map(|(k, b)| (*k, b))
                .collect();
            for r in (row * HIGH).max(a.r0)..=(row * HIGH + HIGH - 1).min(a.r1) {
                for (k, b) in &line {
                    let c = corner(*k).col;
                    for col in c.max(a.c0)..=(c + WIDE - 1).min(a.c1) {
                        let cell = b.cell(key(at(r, col)).1);
                        if !cell.is_nothing() {
                            f(at(r, col), cell);
                        }
                    }
                }
            }
            row += 1;
        }
    }

    /// The cells of `a` that are not nothing.
    pub fn list(&self, a: Area) -> Vec<(At, Cell)> {
        let mut v = Vec::new();
        self.each(a, |p, c| v.push((p, c)));
        v
    }

    /// The smallest area with every cell that holds something, from A1.
    pub fn used(&self) -> Option<Area> {
        let mut all: Option<Area> = None;
        self.each(Area::ALL, |p, c| {
            if !c.is_empty() {
                let one = Area::one(p);
                all = Some(all.map_or(one, |a| a.with(&one)));
            }
        });
        all.map(|a| Area { r0: 0, c0: 0, ..a })
    }

    pub fn count(&self) -> usize {
        self.blocks.values().map(|b| usize::from(b.used)).sum()
    }

    /// Take every cell out.
    pub fn take_all(&mut self) -> Vec<(At, Cell)> {
        let v = self.list(Area::ALL);
        self.blocks.clear();
        v
    }

    /// Change every formula and look number in place.
    pub fn each_mut(&mut self, mut f: impl FnMut(At, &mut Cell)) {
        for (&k, b) in &mut self.blocks {
            let c = corner(k);
            for i in 0..SIZE {
                let mut cell = b.cell(i);
                if !cell.is_nothing() {
                    let was = cell;
                    f(
                        at(c.row + i as u32 / WIDE, c.col + i as u32 % WIDE),
                        &mut cell,
                    );
                    if cell != was {
                        b.set(i, cell);
                    }
                }
            }
        }
    }
}

/// The cells of block `k` that are in `a`, with their places in the block.
fn in_block(k: u32, a: Area) -> impl Iterator<Item = (At, usize)> {
    let c = corner(k);
    let (r0, r1) = (c.row.max(a.r0), (c.row + HIGH - 1).min(a.r1));
    let (c0, c1) = (c.col.max(a.c0), (c.col + WIDE - 1).min(a.c1));
    (r0..=r1).flat_map(move |r| (c0..=c1).map(move |c| (at(r, c), key(at(r, c)).1)))
}

const _: () = assert!(ROWS / HIGH <= 1 << 15 && COLS / WIDE <= 1 << 11);

/// `n` empty lists.
pub fn lists<T>(n: usize) -> Vec<Vec<T>> {
    let mut v = vec![];
    v.resize_with(n, Vec::new);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(v: f64) -> Cell {
        Cell {
            value: Value::Num(v),
            ..Cell::default()
        }
    }

    /// The same as a plain list of cells, whatever is done.
    #[test]
    fn blocks_hold_what_is_put_in_them() {
        let mut s = Sheet::new(1, "a");
        let mut plain: BTreeMap<(u32, u32), f64> = BTreeMap::new();
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(99);
            (seed >> 33) % n
        };
        for i in 0..6000 {
            let p = at(
                next(300) as u32 * [1, 3000][i % 2],
                next(60) as u32 * [1, 250][i % 2],
            );
            if next(3) == 0 {
                s.set(p, Cell::default());
                plain.remove(&(p.row, p.col));
            } else {
                s.set(p, n(i as f64));
                plain.insert((p.row, p.col), i as f64);
            }
        }
        assert_eq!(s.count(), plain.len());
        for _ in 0..300 {
            let a = Area::new(
                at(next(900_000) as u32, next(15_000) as u32),
                at(next(400) as u32, next(80) as u32),
            );
            let mut want: Vec<_> = plain
                .iter()
                .filter(|((r, c), _)| a.has(at(*r, *c)))
                .map(|((r, c), v)| (at(*r, *c), n(*v)))
                .collect();
            let mut got = Vec::new();
            s.each_by_row(a, |p, c| got.push((p, c)));
            assert_eq!(got, want);
            let mut any = s.list(a);
            any.sort_by_key(|c| c.0);
            want.sort_by_key(|c| c.0);
            assert_eq!(any, want);
        }
        let used = s.used().unwrap();
        assert_eq!(used.r1, plain.keys().map(|k| k.0).max().unwrap());
        assert_eq!(used.c1, plain.keys().map(|k| k.1).max().unwrap());
        for (r, c) in plain.keys() {
            s.set(at(*r, *c), Cell::default());
        }
        assert!(s.blocks.is_empty() && s.used().is_none());
    }

    #[test]
    fn marks_come_and_go() {
        let mut s = Sheet::new(1, "a");
        assert!(s.mark(at(40, 9), Mark::Waits, true) && !s.mark(at(40, 9), Mark::Waits, true));
        assert!(s.has_mark(at(40, 9), Mark::Waits) && !s.has_mark(at(40, 9), Mark::Busy));
        assert!(s.any_mark(Area::ALL, Mark::Waits));
        assert!(!s.any_mark(Area::new(at(0, 0), at(39, 100)), Mark::Waits));
        assert!(s.any_mark(Area::new(at(40, 9), at(50, 9)), Mark::Waits));
        s.clear_marks(Mark::Waits);
        assert!(s.blocks.is_empty());
    }

    /// Against a plain list of 200 lines.
    #[test]
    fn an_axis_keeps_its_lines() {
        let mut seed = 3u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(99);
            (seed >> 33) % n
        };
        for _ in 0..200 {
            let (mut a, mut plain) = (Axis::default(), vec![(0u16, false); 200]);
            for _ in 0..12 {
                let (x, y) = (next(200) as u32, next(200) as u32);
                let (x, y) = (x.min(y), x.max(y));
                match next(4) {
                    0 => {
                        let s = next(3) as u16 * 40;
                        a.change(x, y, |r| r.size = s);
                        (x..=y).for_each(|i| plain[i as usize].0 = s);
                    }
                    1 => {
                        let h = next(2) == 0;
                        a.change(x, y, |r| r.hidden = h);
                        (x..=y).for_each(|i| plain[i as usize].1 = h);
                    }
                    2 => {
                        let n = next(9) as u32 + 1;
                        a.insert(x, n, 200);
                        let like = if x > 0 { plain[x as usize - 1].0 } else { 0 };
                        (0..n).for_each(|_| plain.insert(x as usize, (like, false)));
                        plain.truncate(200);
                    }
                    _ => {
                        let n = (y - x).min(8) + 1;
                        a.delete(x, n);
                        plain.drain(x as usize..(x + n) as usize);
                        plain.resize(200, (0, false));
                    }
                }
                let size = |p: &(u16, bool)| match p {
                    (_, true) => 0,
                    (0, _) => 26,
                    (s, _) => i64::from(*s),
                };
                let mut start = 0;
                for (i, p) in plain.iter().enumerate() {
                    let r = a.get(i as u32);
                    assert_eq!((r.size, r.hidden), *p, "line {i}: {a:?}");
                    assert_eq!(a.start(i as u32, 26), start);
                    let s = size(p);
                    if s > 0 {
                        assert_eq!(a.at(start, 26, 200), (i as u32, start));
                        assert_eq!(a.at(start + s - 1, 26, 200), (i as u32, start));
                    }
                    start += s;
                }
            }
        }
    }
}
