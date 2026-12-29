// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Changing a book, and taking changes back.

use crate::book::{Book, Defined, SheetNames, Spot};
use crate::csv;
use crate::dates::{self, Tongue};
use crate::format;
use crate::formula::{self, Item, Node, Op, Ref, Way, Wrong, area_at, kids};
use crate::funcs::F;
use crate::input::{self, Typed};
use crate::kept::{self, Found, Move, What};
use crate::look::{Edge, Look, Side};
use crate::num;
use crate::refs::{Area, At, COLS, ROWS, at};
use crate::sheet::{Axis, Cell, Run, Sheet, Value};
use crate::store;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// The most cells one change may fill.
pub const MOST: u64 = 1_000_000;
/// The most cells kept to take changes back, and the most changes.
const KEPT: usize = 1_000_000;
const STEPS: usize = 200;

/// Why a change was not made. The book is as it was.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    Formula(Wrong),
    /// The formula would need itself, through these cells.
    Circle(Vec<Spot>),
    TooMany,
    /// Filled cells would fall off the sheet's end.
    Edge,
    /// A book has at least one sheet that is seen.
    LastSheet,
    /// Not a name a sheet can have.
    Name,
    /// Another sheet has the name.
    NameTaken,
    /// It would change a part of cells that are one.
    Merged,
    /// It would change a part of the cells one formula fills.
    Array,
}

/// What a sheet is besides its cells.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub name: String,
    pub rtl: bool,
    pub grid: bool,
    pub hidden: bool,
    pub color: Option<u32>,
    /// So many rows and columns stay when the others move.
    pub frozen: At,
}

/// What was, before a change.
pub(crate) enum Change {
    Cells(u16, Vec<(At, Cell)>),
    /// The columns (or, `down`, the rows).
    Axis(u16, bool, Axis),
    /// `n` lines were put in at `i`, or taken out.
    Lines {
        sheet: u16,
        down: bool,
        i: u32,
        n: u32,
        put: bool,
    },
    /// There was no sheet at this place.
    Added(usize),
    Removed(usize, Box<Sheet>),
    Moved(usize, usize),
    About(u16, About),
    Names(Vec<Defined>),
    Merges(u16, Vec<Area>),
}

#[derive(Default)]
pub(crate) struct Step {
    changes: Vec<Change>,
}

impl Step {
    pub fn each_cell(&self, f: &mut impl FnMut(&Cell)) {
        for c in &self.changes {
            match c {
                Change::Cells(_, v) => v.iter().for_each(|c| f(&c.1)),
                Change::Removed(_, s) => s.each(Area::ALL, |_, c| f(&c)),
                _ => {}
            }
        }
    }

    fn names(&self) -> impl Iterator<Item = &Defined> {
        self.changes
            .iter()
            .filter_map(|c| match c {
                Change::Names(v) => Some(v),
                _ => None,
            })
            .flatten()
    }

    fn weight(&self) -> usize {
        self.changes
            .iter()
            .map(|c| match c {
                Change::Cells(_, v) => v.len(),
                Change::Removed(_, s) => s.count(),
                _ => 1,
            })
            .sum()
    }
}

/// Cells taken to be put elsewhere.
pub(crate) struct Clip {
    sheet: u16,
    area: Area,
    /// Places are from the area's first cell.
    pub cells: Vec<(At, Cell)>,
    merges: Vec<Area>,
    cut: bool,
    /// The text other programs get, to know if it is still this.
    text: u64,
}

impl Book {
    /// Make one change, that is taken back as one.
    pub(crate) fn act<T>(
        &mut self,
        f: impl FnOnce(&mut Book) -> Result<T, Refused>,
    ) -> Result<T, Refused> {
        if self.step.is_some() {
            return f(self);
        }
        self.step = Some(Step::default());
        let mut r = f(self);
        let step = self.step.take().unwrap_or_default();
        if step.changes.is_empty() {
            return r;
        }
        if r.is_ok() {
            self.settle(&step);
            if let Some(ring) = self.new_circle(&step) {
                r = Err(Refused::Circle(ring));
            }
        }
        if r.is_err() {
            let back = self.back(step);
            self.settle(&back);
            return r;
        }
        self.see_tables();
        self.changes += 1;
        self.redo.clear();
        self.undo.push(step);
        let mut weight: usize = self.undo.iter().map(Step::weight).sum();
        while self.undo.len() > STEPS || weight > KEPT && self.undo.len() > 1 {
            weight -= self.undo.remove(0).weight();
        }
        self.tidy();
        r
    }

    /// Work out what a step asks for.
    fn settle(&mut self, s: &Step) {
        let small = |c: &Change| {
            !matches!(
                c,
                Change::Lines { .. } | Change::Added(_) | Change::Removed(..)
            )
        };
        if s.changes.iter().all(small) {
            self.work_out();
        } else {
            self.work_all();
        }
    }

    /// A ring that goes through a formula this step put there.
    fn new_circle(&self, s: &Step) -> Option<Vec<Spot>> {
        self.circles.iter().find_map(|ring| {
            let new = ring.iter().any(|p| {
                s.changes.iter().any(|c| match c {
                    Change::Cells(id, v) => {
                        *id == p.sheet
                            && v.iter().any(|(a, was)| {
                                *a == p.at
                                    && self.place(*id).is_some_and(|s| {
                                        self.sheets[s].get(*a).formula != was.formula
                                    })
                            })
                    }
                    _ => false,
                })
            });
            new.then(|| ring.clone())
        })
    }

    /// Undo a step; what comes back does it again.
    fn back(&mut self, s: Step) -> Step {
        let mut out = Step::default();
        for c in s.changes.into_iter().rev() {
            if let Some(c) = self.apply(c) {
                out.changes.push(c);
            }
        }
        out
    }

    /// Make it as it was, and tell what it now was.
    fn apply(&mut self, c: Change) -> Option<Change> {
        Some(match c {
            Change::Cells(id, v) => {
                let s = self.place(id)?;
                let mut now = Vec::with_capacity(v.len());
                for (a, c) in v.into_iter().rev() {
                    now.push((a, self.sheets[s].get(a)));
                    self.put(s, a, c);
                }
                Change::Cells(id, now)
            }
            Change::Axis(id, down, was) => {
                let s = self.place(id)?;
                let axis = axis(&mut self.sheets[s], down);
                Change::Axis(id, down, core::mem::replace(axis, was))
            }
            Change::Lines {
                sheet,
                down,
                i,
                n,
                put,
            } => {
                let s = self.place(sheet)?;
                self.shift(s, down, i, n, !put);
                Change::Lines {
                    sheet,
                    down,
                    i,
                    n,
                    put: !put,
                }
            }
            Change::Added(i) => Change::Removed(i, Box::new(self.sheets.remove(i))),
            Change::Removed(i, s) => {
                self.sheets.insert(i, *s);
                Change::Added(i)
            }
            Change::Moved(from, to) => {
                let s = self.sheets.remove(to);
                self.sheets.insert(from, s);
                Change::Moved(to, from)
            }
            Change::About(id, was) => {
                let s = self.place(id)?;
                let now = about(&self.sheets[s]);
                set_about(&mut self.sheets[s], was);
                Change::About(id, now)
            }
            Change::Names(was) => Change::Names(core::mem::replace(&mut self.names, was)),
            Change::Merges(id, was) => {
                let s = self.place(id)?;
                let now = core::mem::replace(&mut self.sheets[s].merges, was);
                Change::Merges(id, now)
            }
        })
    }

    /// The names there were before the changes that can be taken back.
    pub(crate) fn old_names(&self) -> impl Iterator<Item = &Defined> {
        let steps = self.undo.iter().chain(&self.redo).chain(&self.step);
        steps.flat_map(Step::names)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Take the last change back; the cells to show for it.
    pub fn undo(&mut self) -> Option<(u16, Area)> {
        let s = self.undo.pop()?;
        let s = self.back(s);
        self.settle(&s);
        self.see_tables();
        self.changes += 1;
        let place = self.where_is(&s);
        self.redo.push(s);
        Some(place)
    }

    pub fn redo(&mut self) -> Option<(u16, Area)> {
        let s = self.redo.pop()?;
        let s = self.back(s);
        self.settle(&s);
        self.see_tables();
        self.changes += 1;
        let place = self.where_is(&s);
        self.undo.push(s);
        Some(place)
    }

    /// Where a step's changes are.
    fn where_is(&self, s: &Step) -> (u16, Area) {
        let first = Area::one(at(0, 0));
        let of = |c: &Change| match c {
            Change::Cells(id, v) => {
                let mut all = v.iter().map(|c| Area::one(c.0));
                let a = all.next()?;
                Some((*id, all.fold(a, |a, b| a.with(&b))))
            }
            Change::Lines {
                sheet, down, i, n, ..
            } => Some((*sheet, lines(*down, *i, *n))),
            Change::Added(i) | Change::Moved(i, _) => self.sheets.get(*i).map(|s| (s.id, first)),
            Change::Merges(id, v) => {
                let now = &self.sheets[self.place(*id)?].merges;
                let new = |a: &&Area| !(v.contains(a) && now.contains(a));
                let a = v.iter().chain(now).find(new);
                Some((*id, a.copied().unwrap_or(first)))
            }
            Change::Axis(id, ..) | Change::About(id, _) => Some((*id, first)),
            Change::Removed(..) | Change::Names(_) => None,
        };
        let is_lines = |c: &&Change| matches!(c, Change::Lines { .. });
        let is_cells = |c: &&Change| matches!(c, Change::Cells(..));
        let best = s
            .changes
            .iter()
            .find(is_lines)
            .or(s.changes.iter().find(is_cells));
        best.and_then(of)
            .or_else(|| s.changes.iter().find_map(of))
            .filter(|p| self.place(p.0).is_some())
            .unwrap_or((self.sheets[0].id, first))
    }

    fn note(&mut self, c: Change) {
        if let Some(s) = &mut self.step {
            s.changes.push(c);
        }
    }

    /// Put cells there, keeping what they were.
    fn write(&mut self, s: usize, cells: impl IntoIterator<Item = (At, Cell)>) {
        let mut was = Vec::new();
        for (a, c) in cells {
            let old = self.sheets[s].get(a);
            if old != c {
                was.push((a, old));
                self.put(s, a, c);
            }
        }
        if !was.is_empty() {
            self.note(Change::Cells(self.sheets[s].id, was));
        }
    }

    // ---- cells that are one

    /// `a` with all of every merged cell it touches.
    pub fn whole_area(&self, s: usize, mut a: Area) -> Area {
        loop {
            let of = |a: &Area, m: &Area| a.meet(m).map_or(*a, |_| a.with(m));
            let all = self.sheets[s].merges.iter().fold(a, |a, m| of(&a, m));
            if all == a {
                return a;
            }
            a = all;
        }
    }

    /// Whether a change of `a` leaves no cells that are one, and none that
    /// one formula fills, in parts.
    fn check(&self, s: usize, a: Area) -> Result<(), Refused> {
        let cuts = |m: &Area| a.meet(m).is_some_and(|x| x != *m);
        if self.sheets[s].merges.iter().any(cuts) {
            return Err(Refused::Merged);
        }
        self.check_arrays(s, a)
    }

    fn check_arrays(&self, s: usize, a: Area) -> Result<(), Refused> {
        let cuts = |m: &Area| a.meet(m).is_some_and(|x| x != *m) && self.is_array(s, m.first());
        if self.sheets[s].own.arrays().any(|m| cuts(&m)) {
            return Err(Refused::Array);
        }
        Ok(())
    }

    /// Whether the cell's formula fills more than the cell.
    pub(crate) fn is_array(&self, s: usize, a: At) -> bool {
        self.is_part(self.sheets[s].get(a).formula)
    }

    fn set_merges(&mut self, s: usize, new: Vec<Area>) {
        if self.sheets[s].merges != new {
            let was = core::mem::replace(&mut self.sheets[s].merges, new);
            self.note(Change::Merges(self.sheets[s].id, was));
        }
    }

    /// Make `a` one cell. The first value in it stays; how many went.
    pub fn merge(&mut self, s: usize, a: Area) -> Result<usize, Refused> {
        if a.count() > MOST {
            return Err(Refused::TooMany);
        }
        if a.is_one() {
            return Ok(0);
        }
        self.check(s, a)?;
        self.act(|b| {
            let id = b.sheets[s].id;
            let mut full = b.sheets[s].list(a);
            full.retain(|c| !c.1.is_empty());
            full.sort_by_key(|c| (c.0.row, c.0.col));
            let from = full.first().copied();
            let (p, mut one) = from.unwrap_or((a.first(), b.sheets[s].get(a.first())));
            // It goes on needing the same cells.
            let (p, to) = (Spot::new(id, p), Spot::new(id, a.first()));
            let stay = |sheet: u16, a: Area| Some((sheet, a));
            if one.formula != 0
                && let Some(items) = moved(b.formulas.get(one.formula), p, to, &stay)
            {
                one.formula = b.formulas.add(&items);
            }
            if one.look == 0 {
                one.look = b.sheets[s].look(p.at);
            }
            let mut look = b.looks.get(one.look).clone();
            // A title over its columns stands in their middle.
            if look.side == Side::Usual && a.cols() > 1 {
                look.side = Side::Middle;
            }
            let mut new = Vec::new();
            for p in a.cells() {
                // Lines around it are those its cells have.
                let edges = b.looks.get(b.sheets[s].look(p)).edges;
                let look = Look {
                    edges,
                    ..look.clone()
                };
                let look = b.looks.add(&look);
                let c = if p == a.first() { one } else { Cell::default() };
                new.push((p, Cell { look, ..c }));
            }
            b.write(s, new);
            let mut all = b.sheets[s].merges.clone();
            all.retain(|m| m.meet(&a).is_none());
            all.push(a);
            b.set_merges(s, all);
            Ok(full.len().saturating_sub(1))
        })
    }

    /// Take apart every merged cell in `a`.
    pub fn unmerge(&mut self, s: usize, a: Area) {
        let _ = self.act(|b| {
            let mut all = b.sheets[s].merges.clone();
            all.retain(|m| m.meet(&a).is_none());
            b.set_merges(s, all);
            Ok(())
        });
    }

    // ---- typing

    /// What was typed for a cell.
    pub fn enter(&mut self, s: usize, a: At, text: &str) -> Result<(), Refused> {
        self.act(|b| b.enter_as(s, a, text, b.way()))
    }

    /// The same for several cells, as one change.
    pub fn enter_all(&mut self, s: usize, all: &[(At, String)]) -> Result<(), Refused> {
        self.act(|b| {
            let way = b.way();
            all.iter()
                .try_for_each(|(a, t)| b.enter_as(s, *a, t, way))?;
            // One place to go back to, not one for each cell.
            let mut was = Vec::new();
            if let Some(step) = &mut b.step {
                for c in core::mem::take(&mut step.changes) {
                    match c {
                        Change::Cells(_, v) => was.extend(v),
                        c => step.changes.push(c),
                    }
                }
            }
            if !was.is_empty() {
                b.note(Change::Cells(b.sheets[s].id, was));
            }
            Ok(())
        })
    }

    fn enter_as(&mut self, s: usize, a: At, text: &str, way: Way) -> Result<(), Refused> {
        // Of cells that are one, the first holds what is typed.
        let a = self.sheets[s].merged(a).map_or(a, |m| m.first());
        self.check_arrays(s, Area::one(a))?;
        let mut c = self.sheets[s].get(a);
        if c.look == 0 && c.is_empty() {
            c.look = self.sheets[s].line_look(a);
        }
        let look = self.looks.get(c.look).clone();
        let as_text = self.looks.format(look.format).is_text() && !text.is_empty();
        let typed = if as_text {
            Typed::Text(text.into())
        } else {
            input::read(text, self.year())
        };
        c.formula = 0;
        let mut code = None;
        c.value = match typed {
            Typed::Nothing => Value::Empty,
            Typed::Num(v, f) => {
                code = f;
                Value::Num(v)
            }
            Typed::Bool(b) => Value::Bool(b),
            Typed::Error(e) => Value::Error(e),
            Typed::Text(t) => {
                let t: String = t.chars().take(32_767).collect();
                Value::Text(self.texts.add(&t))
            }
            Typed::Formula(f) => {
                let names = SheetNames(&self.sheets, &self.file.tables);
                let here = formula::read(&f, a, way, &names, &mut self.texts);
                // As in files (`IF(A1>1.5,2,3)`), if it is not as here.
                let items = here.or_else(|e| {
                    formula::read(&f, a, Way::FILE, &names, &mut self.texts).map_err(|_| e)
                });
                let items = items.map_err(Refused::Formula)?;
                if look.format == 0 {
                    code = self.format_of(&items, items.len() - 1, s, a, 0);
                }
                c.formula = self.formulas.add(&items);
                Value::Empty
            }
        };
        if let Some(code) = code.filter(|_| look.format == 0) {
            let format = self.looks.add_format(&code);
            c.look = self.looks.add(&Look { format, ..look });
        } else if text.contains('\n') && c.formula == 0 && !look.wrap {
            // The lines of a text are seen only in a cell that has room.
            c.look = self.looks.add(&Look { wrap: true, ..look });
        }
        self.write(s, [(a, c)]);
        Ok(())
    }

    /// The format a formula's result is best shown in: of dates a date, of
    /// amounts an amount.
    fn format_of(&self, items: &[Item], i: usize, s: usize, here: At, deep: u32) -> Option<String> {
        if deep > 16 {
            return None;
        }
        let of = |i: usize| self.format_of(items, i, s, here, deep + 1);
        let of_cell = |sheet: u16, a: At| {
            let s = if sheet == 0 { s } else { self.place(sheet)? };
            let f = self.look(s, a).format;
            let format = self.looks.format(f);
            (f != 0 && !format.is_text()).then(|| self.looks.code(f).into())
        };
        let read = |c: &Option<String>| c.as_deref().map(format::Format::new);
        let kids = kids(items, i);
        match &items[i].node {
            Node::Ref(r) => of_cell(r.sheet, r.at(here)?),
            Node::Area(a, b) => of_cell(a.sheet, area_at(a, b, here)?.first()),
            Node::Paren | Node::Told(_) | Node::Neg | Node::Plus => of(i - 1),
            Node::Percent => Some("0%".into()),
            Node::Op(op) => {
                let (a, b) = (of(kids[0]), of(kids[1]));
                let (fa, fb) = (read(&a), read(&b));
                let date =
                    |f: &Option<format::Format>| f.as_ref().is_some_and(format::Format::is_date);
                let percent =
                    |f: &Option<format::Format>| f.as_ref().is_some_and(format::Format::is_percent);
                match op {
                    Op::Sub if date(&fa) && date(&fb) => {
                        // Two times make a time; two days a number of them.
                        fa.filter(|f| !f.has_day()).map(|_| "[h]:mm".into())
                    }
                    Op::Add | Op::Sub => a.or(b),
                    Op::Mul if date(&fa) || date(&fb) => None,
                    Op::Mul if percent(&fa) => b,
                    Op::Mul if percent(&fb) => a,
                    Op::Mul => a.or(b),
                    Op::Div if b.is_none() && !date(&fa) => a,
                    _ => None,
                }
            }
            Node::Call(f, _) => match f {
                F::Today | F::Date | F::EDate | F::EoMonth | F::DateValue => {
                    Some(format::DATE.into())
                }
                F::WorkDay | F::WorkDayIntl => Some(format::DATE.into()),
                F::Rate | F::Irr => Some("0.00%".into()),
                F::Now => Some(alloc::format!("{} h:mm", format::DATE)),
                F::Time | F::TimeValue => Some("h:mm".into()),
                F::Sum
                | F::Average
                | F::Min
                | F::Max
                | F::Median
                | F::Large
                | F::Small
                | F::Abs
                | F::Round
                | F::RoundUp
                | F::RoundDown
                | F::SumIfs
                | F::AverageIfs
                | F::IfError
                | F::MaxIfs
                | F::MinIfs
                | F::AverageA
                | F::Percentile
                | F::Quartile
                | F::Sln
                | F::IfNa => of(kids[0]),
                F::If | F::Ifs | F::Subtotal | F::Npv => of(*kids.get(1)?),
                F::Pmt | F::Pv | F::Fv | F::CumIPmt | F::CumPrinc | F::XLookup => of(*kids.get(2)?),
                F::IPmt | F::PPmt => of(*kids.get(3)?),
                F::SumIf | F::AverageIf => of(*kids.last()?),
                _ => None,
            },
            _ => None,
        }
    }

    // ---- cells

    pub fn clear(&mut self, s: usize, a: Area, looks: bool) -> Result<(), Refused> {
        self.check_arrays(s, a)?;
        self.act(|b| {
            let mut cells = b.sheets[s].list(a);
            for (_, c) in &mut cells {
                let look = if looks { 0 } else { c.look };
                *c = Cell {
                    look,
                    ..Cell::default()
                };
            }
            b.write(s, cells);
            if looks {
                b.line_looks(s, a, |_| 0);
            }
            Ok(())
        })
    }

    /// Change the looks of the whole rows or columns in `a`.
    fn line_looks(&mut self, s: usize, a: Area, f: impl Fn(u16) -> u16) {
        for (down, from, to, whole) in [
            (true, a.r0, a.r1, a.whole_rows()),
            (false, a.c0, a.c1, a.whole_cols()),
        ] {
            // The whole sheet: its columns are enough.
            if whole && !(down && a.whole_cols()) {
                self.lines_as(s, down, from, to, |r| r.look = f(r.look));
            }
        }
    }

    /// Change how every cell of `a` looks.
    pub fn restyle(&mut self, s: usize, a: Area, f: impl Fn(&mut Look)) -> Result<(), Refused> {
        self.restyle_each(s, a, |_, l| f(l))
    }

    fn restyle_each(
        &mut self,
        s: usize,
        a: Area,
        f: impl Fn(At, &mut Look),
    ) -> Result<(), Refused> {
        let whole = a.whole_cols() || a.whole_rows();
        if !whole && a.count() > MOST {
            return Err(Refused::TooMany);
        }
        self.act(|b| {
            let mut done: BTreeMap<u16, u16> = BTreeMap::new();
            if whole {
                // Cells with a look of their own, and the lines.
                let cells = b.sheets[s].list(a);
                let mut new = Vec::with_capacity(cells.len());
                for (p, c) in cells {
                    let mut l = b.looks.get(c.look).clone();
                    f(p, &mut l);
                    let look = b.looks.add(&l);
                    new.push((p, Cell { look, ..c }));
                }
                b.write(s, new);
                for r in [b.sheets[s].cols.clone(), b.sheets[s].rows.clone()] {
                    for r in r.runs() {
                        done.insert(r.look, 0);
                    }
                }
                done.insert(0, 0);
                for (id, new) in &mut done {
                    let mut l = b.looks.get(*id).clone();
                    f(a.first(), &mut l);
                    *new = b.looks.add(&l);
                }
                b.line_looks(s, a, |l| done.get(&l).copied().unwrap_or(l));
                return Ok(());
            }
            let mut new = Vec::new();
            for p in a.cells() {
                let mut c = b.sheets[s].get(p);
                if c.look == 0 {
                    c.look = b.sheets[s].look(p);
                }
                let mut l = b.looks.get(c.look).clone();
                f(p, &mut l);
                c.look = b.looks.add(&l);
                new.push((p, c));
            }
            b.write(s, new);
            Ok(())
        })
    }

    /// Lines at the edges of `a`: `all` of every cell, or only around;
    /// `None` takes them away.
    pub fn borders(
        &mut self,
        s: usize,
        a: Area,
        all: bool,
        edge: Option<Edge>,
    ) -> Result<(), Refused> {
        self.act(|b| {
            let Some(e) = edge else {
                // Those the neighbours have on this side too.
                b.restyle(s, a, |l| l.edges = Default::default())?;
                let sides = [
                    (a.c0 > 0 && !a.whole_rows()).then(|| (1, a.r0, a.c0 - 1, a.r1, a.c0 - 1)),
                    (a.c1 + 1 < COLS).then(|| (0, a.r0, a.c1 + 1, a.r1, a.c1 + 1)),
                    (a.r0 > 0 && !a.whole_cols()).then(|| (3, a.r0 - 1, a.c0, a.r0 - 1, a.c1)),
                    (a.r1 + 1 < ROWS).then(|| (2, a.r1 + 1, a.c0, a.r1 + 1, a.c1)),
                ];
                for (side, r0, c0, r1, c1) in sides.into_iter().flatten() {
                    let cells = b.sheets[s].list(Area::new(at(r0, c0), at(r1, c1)));
                    let mut new = Vec::new();
                    for (p, c) in cells {
                        let mut l = b.looks.get(c.look).clone();
                        l.edges[side] = Edge::default();
                        new.push((
                            p,
                            Cell {
                                look: b.looks.add(&l),
                                ..c
                            },
                        ));
                    }
                    b.write(s, new);
                }
                return Ok(());
            };
            b.restyle_each(s, a, |p, l| {
                let at_edge = [p.col == a.c0, p.col == a.c1, p.row == a.r0, p.row == a.r1];
                for (side, is) in at_edge.into_iter().enumerate() {
                    if all || is {
                        l.edges[side] = e;
                    }
                }
            })
        })
    }

    // ---- rows and columns

    fn lines_as(&mut self, s: usize, down: bool, from: u32, to: u32, f: impl Fn(&mut Run)) {
        let id = self.sheets[s].id;
        let axis = axis(&mut self.sheets[s], down);
        let was = axis.clone();
        axis.change(from, to, f);
        if *axis != was {
            self.note(Change::Axis(id, down, was));
        }
    }

    /// Give lines a size, or hide them, or show them.
    pub fn set_lines(&mut self, s: usize, down: bool, from: u32, to: u32, f: impl Fn(&mut Run)) {
        let _ = self.act(|b| {
            b.lines_as(s, down, from, to, f);
            Ok(())
        });
    }

    /// Make columns this wide, as part of the change before: the two are
    /// taken back together.
    pub fn widen(&mut self, s: usize, widths: &[(u32, u16)]) {
        let was = self.changes;
        let _ = self.act(|b| {
            for (c, w) in widths {
                b.lines_as(s, false, *c, *c, |r| r.size = *w);
            }
            Ok(())
        });
        if self.changes != was
            && self.undo.len() > 1
            && let Some(last) = self.undo.pop()
            && let Some(before) = self.undo.last_mut()
        {
            before.changes.extend(last.changes);
        }
    }

    /// Move the cells of lines, and nothing more.
    fn shift(&mut self, s: usize, down: bool, i: u32, n: u32, put: bool) {
        let most = if down { ROWS } else { COLS };
        let sheet = &mut self.sheets[s];
        if !sheet.own.root.is_empty() {
            sheet.own.moved(Move { down, i, n, put });
        }
        for (p, c) in sheet.take_all() {
            let line = if down { p.row } else { p.col };
            let to = match line {
                l if l < i => l,
                l if put => l + n,
                l if l < i + n => continue,
                l => l - n,
            };
            if to < most {
                let p = if down { at(to, p.col) } else { at(p.row, to) };
                sheet.set(p, c);
            }
        }
        let axis = axis(sheet, down);
        if put {
            axis.insert(i, n, most);
        } else {
            axis.delete(i, n);
        }
    }

    /// Put `n` empty rows (`down`) or columns in at `i`.
    pub fn insert_lines(&mut self, s: usize, down: bool, i: u32, n: u32) -> Result<(), Refused> {
        let most = if down { ROWS } else { COLS };
        if i + n > most {
            return Err(Refused::Edge);
        }
        // What is pushed off the end must be empty.
        let mut full = false;
        self.sheets[s].each(lines(down, most - n, n), |_, c| full |= !c.is_empty());
        if full {
            return Err(Refused::Edge);
        }
        let first = |a: &Area| if down { a.r0 } else { a.c0 };
        let last = |a: &Area| if down { a.r1 } else { a.c1 };
        for a in self.sheets[s].own.arrays() {
            if first(&a) < i && i <= last(&a) && self.is_array(s, a.first()) {
                return Err(Refused::Array);
            }
        }
        self.act(|b| {
            let id = b.sheets[s].id;
            b.move_merges(
                s,
                Move {
                    down,
                    i,
                    n,
                    put: true,
                },
            );
            b.rewrite_all(id, down, i, n, true);
            b.note(Change::Lines {
                sheet: id,
                down,
                i,
                n,
                put: true,
            });
            b.shift(s, down, i, n, true);
            // The new cells look as those before them.
            if i > 0 {
                let before: Vec<(At, Cell)> = b.sheets[s].list(lines(down, i - 1, 1));
                let mut new = Vec::new();
                for (p, c) in before.into_iter().filter(|c| c.1.look != 0) {
                    let look = c.look;
                    for k in 0..n {
                        let p = if down {
                            at(i + k, p.col)
                        } else {
                            at(p.row, i + k)
                        };
                        new.push((
                            p,
                            Cell {
                                look,
                                ..Cell::default()
                            },
                        ));
                    }
                }
                if (new.len() as u64) < MOST {
                    b.write(s, new);
                }
            }
            Ok(())
        })
    }

    /// Cells that are one are so still, larger or smaller.
    fn move_merges(&mut self, s: usize, m: Move) {
        let all = self.sheets[s].merges.iter();
        let new = all.filter_map(|a| kept::after(*a, m));
        let new = new.filter(|a| !a.is_one()).collect();
        self.set_merges(s, new);
    }

    pub fn delete_lines(&mut self, s: usize, down: bool, i: u32, n: u32) -> Result<(), Refused> {
        self.check_arrays(s, lines(down, i, n))?;
        self.act(|b| {
            let id = b.sheets[s].id;
            b.move_merges(
                s,
                Move {
                    down,
                    i,
                    n,
                    put: false,
                },
            );
            b.rewrite_all(id, down, i, n, false);
            let gone = b.sheets[s].list(lines(down, i, n));
            b.write(s, gone.into_iter().map(|(p, _)| (p, Cell::default())));
            let was = axis(&mut b.sheets[s], down).clone();
            b.note(Change::Axis(id, down, was));
            b.note(Change::Lines {
                sheet: id,
                down,
                i,
                n,
                put: false,
            });
            b.shift(s, down, i, n, false);
            Ok(())
        })
    }

    /// Give every formula of the book the places its cells will have once
    /// lines are put in or taken out. The cells have not moved yet.
    fn rewrite_all(&mut self, id: u16, down: bool, i: u32, n: u32, put: bool) {
        let line = |l: u32| {
            if put && l >= i {
                l + n
            } else if !put && l >= i + n {
                l - n
            } else {
                l
            }
        };
        let place = |sheet: u16, a: Area| {
            if sheet != id {
                return Some((sheet, a));
            }
            let a = kept::after(a, Move { down, i, n, put })?;
            Some((sheet, a))
        };
        self.move_names(&place);
        for s in 0..self.sheets.len() {
            let own = self.sheets[s].id;
            let mut new = Vec::new();
            for (p, c) in self.sheets[s].list(Area::ALL) {
                if c.formula == 0 {
                    continue;
                }
                let to = match own == id {
                    true if down => at(line(p.row), p.col),
                    true => at(p.row, line(p.col)),
                    false => p,
                };
                let (from, to) = (Spot::new(own, p), Spot::new(own, to));
                if let Some(items) = moved(self.formulas.get(c.formula), from, to, &place) {
                    let formula = self.formulas.add(&items);
                    new.push((p, Cell { formula, ..c }));
                }
            }
            self.write(s, new);
        }
    }

    /// The names of cells follow them.
    fn move_names(&mut self, place: &dyn Fn(u16, Area) -> Option<(u16, Area)>) {
        let was = self.names.clone();
        for i in 0..self.names.len() {
            // Always seen from the first cell.
            let here = Spot::new(self.names[i].sheet, at(0, 0));
            if let Some(items) = moved(self.formulas.get(self.names[i].formula), here, here, place)
            {
                self.names[i].formula = self.formulas.add(&items);
            }
        }
        if was != self.names {
            self.note(Change::Names(was));
        }
    }

    // ---- sheets

    /// Whether a sheet may be called so; `but` is the sheet itself.
    pub fn check_name(&self, name: &str, but: Option<usize>) -> Result<(), Refused> {
        let bad = |c: char| matches!(c, '\\' | '/' | '?' | '*' | '[' | ']' | ':') || c.is_control();
        if name.trim().is_empty()
            || name.chars().count() > 31
            || name.contains(bad)
            || name.starts_with('\'')
            || name.ends_with('\'')
        {
            return Err(Refused::Name);
        }
        match self.named(name) {
            Some(i) if Some(i) != but => Err(Refused::NameTaken),
            _ => Ok(()),
        }
    }

    /// `start` and the first number that makes it a new name.
    pub fn new_name(&self, start: &str) -> String {
        (1..)
            .map(|n| alloc::format!("{start}{n}"))
            .find(|n| self.named(n).is_none())
            .unwrap_or_default()
    }

    fn new_id(&mut self) -> Result<u16, Refused> {
        if self.sheets.len() >= 255 || self.next == u16::MAX {
            return Err(Refused::TooMany);
        }
        self.next += 1;
        Ok(self.next - 1)
    }

    pub fn add_sheet(&mut self, i: usize, name: &str) -> Result<(), Refused> {
        self.check_name(name, None)?;
        let id = self.new_id()?;
        self.act(|b| {
            let mut s = Sheet::new(id, name);
            s.rtl = b.sheets[i.min(b.sheets.len()).saturating_sub(1)].rtl;
            b.sheets.insert(i, s);
            b.note(Change::Added(i));
            Ok(())
        })
    }

    /// Another sheet like sheet `i`, after it.
    pub fn copy_sheet(&mut self, i: usize, name: &str) -> Result<(), Refused> {
        self.check_name(name, None)?;
        let id = self.new_id()?;
        self.act(|b| {
            let from = &b.sheets[i];
            let mut s = Sheet::new(id, name);
            (s.rows, s.cols) = (from.rows.clone(), from.cols.clone());
            (s.row, s.col) = (from.row, from.col);
            (s.rtl, s.grid, s.color) = (from.rtl, from.grid, from.color);
            from.each(Area::ALL, |p, c| s.set(p, c));
            (s.merges, s.frozen) = (from.merges.clone(), from.frozen);
            s.own = from.own.copy();
            b.copy_words(b.sheets[i].id, id);
            b.sheets.insert(i + 1, s);
            b.note(Change::Added(i + 1));
            Ok(())
        })
    }

    /// What a copy of a sheet has besides its cells: its own names, and what
    /// is not shown of it.
    fn copy_words(&mut self, from: u16, to: u16) {
        let was = self.names.clone();
        for mut d in was.iter().filter(|d| d.sheet == from).cloned() {
            let mut items = self.formulas.get(d.formula).to_vec();
            for i in &mut items {
                if let Node::Ref(a) | Node::Area(a, _) = &mut i.node
                    && a.sheet == from
                {
                    a.sheet = to;
                }
            }
            (d.sheet, d.formula) = (to, self.formulas.add(&items));
            self.names.push(d);
        }
        if was != self.names {
            self.note(Change::Names(was));
        }
        let kept = |f: &&Found| {
            f.sheet == from && matches!(f.what, What::Rule | What::Check | What::Closed)
        };
        let found: Vec<Found> = self.file.found.iter().filter(kept).cloned().collect();
        for f in found {
            self.file.note(f.what, to, f.count);
        }
    }

    pub fn remove_sheet(&mut self, i: usize) -> Result<(), Refused> {
        let others = self.sheets.iter().enumerate();
        if !others.into_iter().any(|(k, s)| k != i && !s.hidden) {
            return Err(Refused::LastSheet);
        }
        self.act(|b| {
            let s = b.sheets.remove(i);
            b.note(Change::Removed(i, Box::new(s)));
            Ok(())
        })
    }

    pub fn move_sheet(&mut self, from: usize, to: usize) {
        if from == to || to >= self.sheets.len() {
            return;
        }
        let _ = self.act(|b| {
            let s = b.sheets.remove(from);
            b.sheets.insert(to, s);
            b.note(Change::Moved(from, to));
            Ok(())
        });
    }

    pub fn about(&self, i: usize) -> About {
        about(&self.sheets[i])
    }

    /// Name a sheet, hide it, turn it…
    pub fn set_about(&mut self, i: usize, new: About) -> Result<(), Refused> {
        self.check_name(&new.name, Some(i))?;
        let shown = |(k, s): (usize, &Sheet)| k != i && !s.hidden;
        if new.hidden && !self.sheets.iter().enumerate().any(shown) {
            return Err(Refused::LastSheet);
        }
        self.act(|b| {
            let was = b.about(i);
            if was != new {
                b.note(Change::About(b.sheets[i].id, was));
                set_about(&mut b.sheets[i], new);
            }
            Ok(())
        })
    }

    // ---- taking and putting

    /// Take the cells of `a`; the text other programs get.
    pub fn copy(&mut self, s: usize, a: Area, cut: bool) -> Result<String, Refused> {
        // Of whole rows and columns only what is there.
        let end = self.sheets[s].used().map_or(a.first(), |u| u.last());
        let a = Area {
            r1: if a.whole_cols() {
                end.row.max(a.r0)
            } else {
                a.r1
            },
            c1: if a.whole_rows() {
                end.col.max(a.c0)
            } else {
                a.c1
            },
            ..a
        };
        if a.count() > MOST {
            return Err(Refused::TooMany);
        }
        let sheet = &self.sheets[s];
        let mut cells = Vec::new();
        for p in a.cells() {
            let mut c = sheet.get(p);
            if c.look == 0 && c.is_empty() {
                c.look = sheet.line_look(p);
            }
            if !c.is_nothing() {
                cells.push((at(p.row - a.r0, p.col - a.c0), c));
            }
        }
        let go = |m: &Area| Area::new(back(m.first(), a), back(m.last(), a));
        let merges = sheet.merges.iter().filter(|m| a.meet(m) == Some(**m));
        let merges = merges.map(go).collect();
        let text = csv::write_area(self, s, a, '\t', csv::Texts::Shown);
        self.clip = Some(Clip {
            sheet: sheet.id,
            area: a,
            cells,
            merges,
            cut,
            text: store::hash(text.as_bytes()),
        });
        Ok(text)
    }

    /// The cells last copied or cut, while they can be put somewhere.
    pub fn taken(&self) -> Option<(u16, Area, bool)> {
        self.clip.as_ref().map(|c| (c.sheet, c.area, c.cut))
    }

    pub fn forget_taken(&mut self) {
        self.clip = None;
    }

    /// Put the cells last taken, if `text` is still theirs, or else `text`
    /// itself at `to`. The area they fill.
    pub fn paste(&mut self, s: usize, to: Area, text: &str, values: bool) -> Result<Area, Refused> {
        let own = self
            .clip
            .as_ref()
            .is_some_and(|c| c.text == store::hash(text.as_bytes()));
        if !own {
            return self.paste_text(s, to.first(), text);
        }
        let Some(clip) = self.clip.take() else {
            return Ok(to);
        };
        if clip.cut && !values {
            let r = self.act(|b| b.put_cut(s, to.first(), &clip));
            if r.is_err() {
                self.clip = Some(clip);
            }
            return r;
        }
        let r = self.act(|b| b.put_clip(s, to, &clip, values));
        self.clip = Some(clip);
        r
    }

    /// Rows of a file, from the first cell; no formulas, and nothing to undo.
    pub(crate) fn fill_rows(&mut self, rows: &[Vec<String>]) -> Option<()> {
        for (r, row) in rows.iter().enumerate() {
            for (c, t) in row.iter().enumerate() {
                let as_text = t.starts_with(['=', '\'']);
                let t = if as_text { &alloc::format!("'{t}") } else { t };
                let p = at(r as u32, c as u32);
                self.enter_as(0, p, t, self.way()).ok()?;
            }
        }
        self.work_out();
        Some(())
    }

    fn paste_text(&mut self, s: usize, to: At, text: &str) -> Result<Area, Refused> {
        let rows = csv::read(text, '\t').ok_or(Refused::TooMany)?;
        let wide = rows.iter().map(Vec::len).max().unwrap_or(1).max(1) as u32;
        let end = at(to.row + (rows.len() as u32).max(1) - 1, to.col + wide - 1);
        if end.row >= ROWS || end.col >= COLS {
            return Err(Refused::Edge);
        }
        // One text goes into a merged cell; more would be in its parts.
        let there = Area::new(to, end);
        if !there.is_one()
            && self.sheets[s]
                .merges
                .iter()
                .any(|m| m.meet(&there).is_some())
        {
            return Err(Refused::Merged);
        }
        self.act(|b| {
            for (r, row) in rows.iter().enumerate() {
                for (c, t) in row.iter().enumerate() {
                    let p = at(to.row + r as u32, to.col + c as u32);
                    // A formula that is not one is a text.
                    if b.enter_as(s, p, t, b.way()).is_err() {
                        b.enter_as(s, p, &alloc::format!("'{t}"), b.way())?;
                    }
                }
            }
            Ok(Area::new(to, end))
        })
    }

    fn put_clip(&mut self, s: usize, to: Area, clip: &Clip, values: bool) -> Result<Area, Refused> {
        let (h, w) = (clip.area.rows(), clip.area.cols());
        // One cell goes into a merged cell, which stays one.
        let into = clip.area.is_one() && self.sheets[s].merges.contains(&to);
        let to = if into { Area::one(to.first()) } else { to };
        // Many times over, if the place chosen is so many times larger.
        let times = |to: u32, one: u32| if to.is_multiple_of(one) { to / one } else { 1 };
        let (down, across) = (times(to.rows(), h), times(to.cols(), w));
        let whole = to.whole_cols() || to.whole_rows();
        let (down, across) = if whole { (1, 1) } else { (down, across) };
        let (rows, cols) = (h * down, w * across);
        if to.r0 + rows > ROWS || to.c0 + cols > COLS {
            return Err(Refused::Edge);
        }
        if u64::from(rows) * u64::from(cols) > MOST {
            return Err(Refused::TooMany);
        }
        let all = Area::new(to.first(), at(to.r0 + rows - 1, to.c0 + cols - 1));
        if values || into {
            self.check_arrays(s, all)?;
        } else {
            self.check(s, all)?;
        }
        let mut cells: BTreeMap<(u32, u32), Cell> = BTreeMap::new();
        for (p, c) in self.sheets[s].list(all) {
            let look = if values { c.look } else { 0 };
            cells.insert(
                (p.row, p.col),
                Cell {
                    look,
                    ..Cell::default()
                },
            );
        }
        for r in 0..down {
            for k in 0..across {
                for (p, c) in &clip.cells {
                    let to = (to.r0 + r * h + p.row, to.c0 + k * w + p.col);
                    let new = if values {
                        let look = cells.get(&to).map_or(0, |c| c.look);
                        Cell {
                            formula: 0,
                            look,
                            ..*c
                        }
                    } else if self.is_part(c.formula) {
                        // What one formula fills is only values elsewhere.
                        Cell { formula: 0, ..*c }
                    } else {
                        *c
                    };
                    cells.insert(to, new);
                }
            }
        }
        if !values && !into {
            let mut merges = self.sheets[s].merges.clone();
            merges.retain(|m| m.meet(&all).is_none());
            for r in 0..down {
                for k in 0..across {
                    let go = |p: At| at(to.r0 + r * h + p.row, to.c0 + k * w + p.col);
                    let new = clip.merges.iter();
                    merges.extend(new.map(|m| Area::new(go(m.first()), go(m.last()))));
                }
            }
            self.set_merges(s, merges);
        }
        self.write(s, cells.into_iter().map(|((r, c), v)| (at(r, c), v)));
        Ok(all)
    }

    /// Whether a formula is one that fills many cells, or of one of those.
    fn is_part(&self, formula: u32) -> bool {
        let last = self.formulas.get(formula).last();
        last.is_some_and(|i| match i.node {
            Node::Unknown(t, _) | Node::Raw(t) => self.texts.get(t).starts_with('{'),
            _ => false,
        })
    }

    /// Cells that were cut: every formula that needs them follows them.
    fn put_cut(&mut self, s: usize, to: At, clip: &Clip) -> Result<Area, Refused> {
        let a = clip.area;
        if to.row + a.rows() > ROWS || to.col + a.cols() > COLS {
            return Err(Refused::Edge);
        }
        let there = Area::new(to, at(to.row + a.rows() - 1, to.col + a.cols() - 1));
        let Some(from) = self.place(clip.sheet) else {
            return Ok(there);
        };
        if self.sheets[from].own.arrays().any(|m| m.meet(&a).is_some()) {
            return Err(Refused::Array);
        }
        self.check(from, a)?;
        // Over a part of where they were they may go.
        let over = from == s && a.meet(&there).is_some();
        if over {
            self.check_arrays(s, there)?;
        } else {
            self.check(s, there)?;
        }
        let mut merges = self.sheets[from].merges.clone();
        merges.retain(|m| m.meet(&a).is_none());
        self.set_merges(from, merges);
        let mut merges = self.sheets[s].merges.clone();
        if merges
            .iter()
            .any(|m| m.meet(&there).is_some_and(|x| x != *m))
        {
            return Err(Refused::Merged);
        }
        merges.retain(|m| m.meet(&there).is_none());
        let go = |p: At| at(p.row + to.row, p.col + to.col);
        let moved_ones = clip.merges.iter();
        merges.extend(moved_ones.map(|m| Area::new(go(m.first()), go(m.last()))));
        self.set_merges(s, merges);
        let new = self.sheets[s].id;
        let place = |sheet: u16, x: Area| {
            let inside = sheet == clip.sheet && a.meet(&x) == Some(x);
            if !inside {
                return Some((sheet, x));
            }
            let go = |p: At| at(p.row - a.r0 + to.row, p.col - a.c0 + to.col);
            Some((new, Area::new(go(x.first()), go(x.last()))))
        };
        self.move_names(&place);
        let mut all = Vec::new(); // by sheet: the formulas that stay in place
        let mut cells = Vec::new();
        for k in 0..self.sheets.len() {
            let own = self.sheets[k].id;
            let mut stay = Vec::new();
            for (p, c) in self.sheets[k].list(Area::ALL) {
                let cut = k == from && a.has(p);
                let to = if cut {
                    Spot::new(new, at(p.row - a.r0 + to.row, p.col - a.c0 + to.col))
                } else {
                    Spot::new(own, p)
                };
                let mut c2 = c;
                if c.formula != 0
                    && let Some(items) =
                        moved(self.formulas.get(c.formula), Spot::new(own, p), to, &place)
                {
                    c2.formula = self.formulas.add(&items);
                }
                if cut {
                    cells.push((to.at, c2));
                } else if c2 != c {
                    stay.push((p, c2));
                }
            }
            all.push(stay);
        }
        for (k, v) in all.into_iter().enumerate() {
            self.write(k, v);
        }
        let gone = self.sheets[from].list(a);
        self.write(from, gone.into_iter().map(|(p, _)| (p, Cell::default())));
        let under = self.sheets[s].list(there);
        self.write(s, under.into_iter().map(|(p, _)| (p, Cell::default())));
        self.write(s, cells);
        Ok(there)
    }

    // ---- filling

    /// Go on with the cells of `from` into the rest of `to`, which is longer
    /// on one side: formulas as they are, and lists as they began.
    pub fn fill(&mut self, s: usize, from: Area, to: Area) -> Result<(), Refused> {
        if to.count() > MOST {
            return Err(Refused::TooMany);
        }
        let down = from.c0 == to.c0 && from.c1 == to.c1;
        let back = if down {
            to.r0 < from.r0
        } else {
            to.c0 < from.c0
        };
        let (len, across) = if down {
            (from.rows(), from.cols())
        } else {
            (from.cols(), from.rows())
        };
        let more = if down { to.rows() } else { to.cols() } - len;
        if self.sheets[s].merges.iter().any(|m| m.meet(&to).is_some()) {
            return Err(Refused::Merged);
        }
        let new = match (down, back) {
            _ if more == 0 => return Ok(()),
            (true, true) => Area {
                r1: from.r0 - 1,
                ..to
            },
            (true, false) => Area {
                r0: from.r1 + 1,
                ..to
            },
            (false, true) => Area {
                c1: from.c0 - 1,
                ..to
            },
            (false, false) => Area {
                c0: from.c1 + 1,
                ..to
            },
        };
        self.check_arrays(s, new)?;
        self.act(|b| {
            let mut new = Vec::new();
            for line in 0..across {
                let place = |i: i64| {
                    if down {
                        at((i64::from(from.r0) + i) as u32, from.c0 + line)
                    } else {
                        at(from.r0 + line, (i64::from(from.c0) + i) as u32)
                    }
                };
                let cells: Vec<Cell> = (0..len)
                    .map(|i| {
                        let p = place(i64::from(i));
                        let c = b.sheets[s].get(p);
                        let look = if c.look == 0 {
                            b.sheets[s].look(p)
                        } else {
                            c.look
                        };
                        Cell { look, ..c }
                    })
                    .collect();
                let series = b.series(&cells);
                for k in 0..i64::from(more) {
                    // Places after the last, or before the first.
                    let i = if back { -1 - k } else { i64::from(len) + k };
                    let mut source = cells[i.rem_euclid(i64::from(len)) as usize];
                    if b.is_part(source.formula) {
                        source.formula = 0;
                    }
                    let turn = i.div_euclid(i64::from(len));
                    let value = b.go_on(&series, i, source, turn);
                    new.push((place(i), Cell { value, ..source }));
                }
            }
            b.write(s, new);
            Ok(())
        })
    }

    fn series(&self, cells: &[Cell]) -> Series {
        let mut nums = Vec::new();
        for c in cells {
            match c.value {
                Value::Num(n) if c.formula == 0 => nums.push(n),
                _ => return Series::Each,
            }
        }
        let f = self.looks.format(self.looks.get(cells[0].look).format);
        let dates = f.is_date() && f.has_day();
        if let [n] = nums[..] {
            // One number is the same again; one day is followed by the next.
            return Series::Steps(n, if dates { 1.0 } else { 0.0 });
        }
        if dates {
            let day = |n: f64| dates::date(num::floor(n) as i64);
            let months = |a: f64, b: f64| {
                let (a, b) = (day(a)?, day(b)?);
                (a.day == b.day)
                    .then(|| (b.year - a.year) * 12 + i64::from(b.month) - i64::from(a.month))
            };
            let by = months(nums[0], nums[1]);
            if let Some(by) = by.filter(|by| *by != 0)
                && nums.windows(2).all(|w| months(w[0], w[1]) == Some(by))
            {
                return Series::Months(nums[0], by);
            }
        }
        let step = num::add(nums[1], -nums[0]);
        if nums
            .windows(2)
            .all(|w| num::same(num::add(w[1], -w[0]), step))
        {
            return Series::Steps(nums[0], step);
        }
        Series::Each
    }

    fn go_on(&mut self, s: &Series, i: i64, source: Cell, turn: i64) -> Value {
        match (s, source.value) {
            (Series::Steps(from, by), _) => Value::Num(num::add(*from, by * i as f64)),
            (Series::Months(from, by), _) => {
                let to = dates::months_on(num::floor(*from) as i64, by * i);
                to.map_or(Value::Num(*from), |d| Value::Num(d as f64))
            }
            (Series::Each, Value::Text(t)) if source.formula == 0 => {
                let new = next_text(self.texts.get(t), turn);
                new.map_or(Value::Text(t), |n| Value::Text(self.texts.add(&n)))
            }
            (_, v) => v,
        }
    }
}

enum Series {
    /// From a number, by so much.
    Steps(f64, f64),
    Months(f64, i64),
    /// Every cell by itself.
    Each,
}

/// `بند 1` goes on with `بند 2`, a month with the next, a day with the next.
fn next_text(t: &str, by: i64) -> Option<String> {
    let digits = t.bytes().rev().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits < 10 {
        let (start, n) = t.split_at(t.len() - digits);
        let n = n.parse::<i64>().ok()? + by;
        return Some(alloc::format!("{start}{:0digits$}", n.abs()));
    }
    let of = |n: i64, name: &dyn Fn(u32) -> &'static str, all: u32| {
        name((n + by).rem_euclid(i64::from(all)) as u32).into()
    };
    for tongue in [Tongue::Arabic, Tongue::French, Tongue::English] {
        for name in [
            dates::month_name as fn(u32, Tongue) -> &'static str,
            dates::month_short,
        ] {
            let name = |m: u32| name(m + 1, tongue);
            if let Some(m) = (0..12).find(|m| name(*m) == t) {
                return Some(of(i64::from(m), &name, 12));
            }
        }
        let name = |d: u32| dates::day_name(d, tongue);
        if let Some(d) = (0..7).find(|d| name(*d) == t) {
            return Some(of(i64::from(d), &name, 7));
        }
    }
    None
}

/// A place from the first cell of `a`.
fn back(p: At, a: Area) -> At {
    at(p.row - a.r0, p.col - a.c0)
}

fn axis(s: &mut Sheet, down: bool) -> &mut Axis {
    if down { &mut s.rows } else { &mut s.cols }
}

/// `n` whole rows or columns.
pub fn lines(down: bool, i: u32, n: u32) -> Area {
    if down {
        Area::new(at(i, 0), at(i + n - 1, COLS - 1))
    } else {
        Area::new(at(0, i), at(ROWS - 1, i + n - 1))
    }
}

fn about(s: &Sheet) -> About {
    About {
        name: s.name.clone(),
        rtl: s.rtl,
        grid: s.grid,
        hidden: s.hidden,
        color: s.color,
        frozen: s.frozen,
    }
}

fn set_about(s: &mut Sheet, a: About) {
    s.name = a.name;
    (s.rtl, s.grid, s.hidden, s.color) = (a.rtl, a.grid, a.hidden, a.color);
    s.frozen = a.frozen;
}

/// A formula that goes `from` a cell `to` another while the cells it means
/// go where `place` says; none if it stays as it is.
fn moved(
    items: &[Item],
    from: Spot,
    to: Spot,
    place: &dyn Fn(u16, Area) -> Option<(u16, Area)>,
) -> Option<Vec<Item>> {
    let mut out: Option<Vec<Item>> = None;
    for (i, item) in items.iter().enumerate() {
        let (a, b) = match &item.node {
            Node::Ref(a) => (a, a),
            Node::Area(a, b) => (a, b),
            _ => continue,
        };
        let id = if a.sheet == 0 { from.sheet } else { a.sheet };
        // One that points off the sheet stays an error.
        let gone = Node::Error(crate::sheet::Error::Ref);
        let new = match (a.at(from.at), b.at(from.at)) {
            (Some(p), Some(q)) => match place(id, Area::new(p, q)) {
                None => gone,
                Some((id, x)) => {
                    let sheet = if a.sheet == 0 && id == to.sheet {
                        0
                    } else {
                        id
                    };
                    // Each corner keeps its side.
                    let side = |first: bool, lo: u32, hi: u32| if first { lo } else { hi };
                    let (r, c) = (p.row <= q.row, p.col <= q.col);
                    let p2 = at(side(r, x.r0, x.r1), side(c, x.c0, x.c1));
                    let q2 = at(side(!r, x.r0, x.r1), side(!c, x.c0, x.c1));
                    let make = |o: &Ref, p: At| Ref::to(sheet, to.at, p, o.fixed_row, o.fixed_col);
                    match &item.node {
                        Node::Ref(o) => Node::Ref(make(o, p2)),
                        _ => Node::Area(make(a, p2), make(b, q2)),
                    }
                }
            },
            _ => gone,
        };
        if new != item.node {
            out.get_or_insert_with(|| items.to_vec())[i].node = new;
        }
    }
    out
}
