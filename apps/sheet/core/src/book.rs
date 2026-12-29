// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The whole book: its sheets, and working out again what a change asks for.
//!
//! The cells with formulas stand in one list, each after all those it read.
//! A change marks its cells; one walk through the list marks every cell that
//! needs a marked one; those are worked out, and stand at the list's end in
//! the order they were done.

use crate::calc::{Calc, NAMES_IN_NAMES, Scratch, Text, Val};
use crate::dates::{self, Tongue};
use crate::edit::Step;
use crate::format::{self, Local, Shown};
use crate::formula::{self, Formulas, Names, Node, Ref, Way, area_at};
use crate::input;
use crate::kept::{self, File, Found};
use crate::look::{Look, Looks};
use crate::refs::{Area, At};
use crate::sheet::{Cell, Error, Mark, Sheet, Value};
use crate::store::Texts;
use crate::table::{self, Table};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// A cell of a book, by its sheet's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub sheet: u16,
    pub at: At,
}

impl Spot {
    pub const fn new(sheet: u16, at: At) -> Spot {
        Spot { sheet, at }
    }
}

/// A name for cells, or for any formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Defined {
    pub name: String,
    /// The only sheet that knows it; 0: all do.
    pub sheet: u16,
    /// Its places are seen from the first cell.
    pub formula: u32,
    /// What else a file says of it.
    pub rest: String,
}

/// Changed cells of one sheet: all are in the area.
struct Touched {
    sheet: u16,
    area: Area,
}

pub struct Book {
    /// In the order of their tabs; never none.
    pub sheets: Vec<Sheet>,
    pub texts: Texts,
    pub formulas: Formulas,
    pub looks: Looks,
    pub names: Vec<Defined>,
    /// Texts written in several ways, as the file has them.
    pub written: BTreeMap<u32, String>,
    /// What else the file held.
    pub file: File,
    /// The tab in front.
    pub active: usize,
    /// The time, as a number of days; set by the app.
    pub now: f64,
    pub local: Local,
    /// French names of functions are shown.
    pub french: bool,
    pub(crate) next: u16,
    order: Vec<Spot>,
    touched: Vec<Touched>,
    /// The last row any sheet uses.
    last: u32,
    scratch: Scratch,
    /// Rings of cells that need each other, found the last time.
    pub circles: Vec<Vec<Spot>>,
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
    pub(crate) step: Option<Step>,
    pub(crate) clip: Option<crate::edit::Clip>,
    /// Goes up with every change.
    pub changes: u64,
}

impl Names for Book {
    fn sheet(&self, name: &str) -> Option<u16> {
        self.named(name).map(|i| self.sheets[i].id)
    }

    fn sheet_name(&self, id: u16) -> Option<&str> {
        self.place(id).map(|i| self.sheets[i].name.as_str())
    }

    fn table(&self, text: &str, here: At) -> Option<(Ref, Ref)> {
        table::cells(&self.file.tables, text, here)
    }
}

/// The names of a book alone, while its texts are written to.
pub(crate) struct SheetNames<'a>(pub &'a [Sheet], pub &'a [Table]);

impl Names for SheetNames<'_> {
    fn sheet(&self, name: &str) -> Option<u16> {
        let same = |s: &&Sheet| crate::calc::same_text(&s.name, name);
        self.0.iter().find(same).map(|s| s.id)
    }

    fn sheet_name(&self, id: u16) -> Option<&str> {
        self.0.iter().find(|s| s.id == id).map(|s| s.name.as_str())
    }

    fn table(&self, text: &str, here: At) -> Option<(Ref, Ref)> {
        table::cells(self.1, text, here)
    }
}

/// How a cell is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub text: String,
    pub color: Option<u32>,
    /// It is a number: it stands at the end, and is never cut short.
    pub number: bool,
    /// It has no way to show; the cell is filled with `#`.
    pub never: bool,
}

impl Book {
    /// A book with one empty sheet.
    pub fn new(name: &str, tongue: Tongue) -> Book {
        Book {
            sheets: vec![Sheet::new(1, name)],
            texts: Texts::default(),
            formulas: Formulas::default(),
            looks: Looks::default(),
            names: Vec::new(),
            written: BTreeMap::new(),
            file: File::default(),
            active: 0,
            now: dates::number(2026, 1, 1) as f64,
            local: Local::here(tongue),
            french: false,
            next: 2,
            order: Vec::new(),
            touched: Vec::new(),
            last: 0,
            scratch: Scratch::default(),
            circles: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            step: None,
            clip: None,
            changes: 0,
        }
    }

    /// The numbers by chance start from here.
    pub fn stir(&mut self, seed: u64) {
        self.scratch.seed.set(seed | 1);
    }

    /// The sheet's place among the tabs.
    pub fn place(&self, id: u16) -> Option<usize> {
        self.sheets.iter().position(|s| s.id == id)
    }

    pub fn named(&self, name: &str) -> Option<usize> {
        let same = |s: &Sheet| crate::calc::same_text(&s.name, name);
        self.sheets.iter().position(same)
    }

    /// The name as sheet `own` knows it.
    pub fn defined(&self, name: &str, own: u16) -> Option<&Defined> {
        let of = |sheet: u16| {
            let same = |d: &&Defined| d.sheet == sheet && crate::calc::same_text(&d.name, name);
            self.names.iter().find(same)
        };
        of(own).or_else(|| of(0))
    }

    /// The cells a name stands for: their sheet's number and place.
    pub fn named_cells(&self, name: &str, own: u16) -> Option<(u16, Area)> {
        let [i] = self.formulas.get(self.defined(name, own)?.formula) else {
            return None;
        };
        let (a, b) = match i.node {
            Node::Ref(a) => (a, a),
            Node::Area(a, b) => (a, b),
            _ => return None,
        };
        let sheet = if a.sheet == 0 { own } else { a.sheet };
        self.place(sheet)?;
        Some((sheet, area_at(&a, &b, crate::refs::at(0, 0))?))
    }

    /// Whether some of a formula is beyond this program.
    fn is_strange(&self, formula: u32, own: u16, deep: u32) -> bool {
        self.formulas.is_strange(formula)
            || self.formulas.get(formula).iter().any(|i| match i.node {
                Node::Name(t) => self.defined(self.texts.get(t), own).is_none_or(|d| {
                    deep >= NAMES_IN_NAMES || self.is_strange(d.formula, own, deep + 1)
                }),
                _ => false,
            })
    }

    /// What the file holds that is not shown, and is kept.
    pub fn not_shown(&self) -> Vec<Found> {
        let there = |f: &&Found| f.sheet == 0 || self.place(f.sheet).is_some();
        self.file.found.iter().filter(there).cloned().collect()
    }

    /// See what the cells make of the tables of the file now.
    pub(crate) fn see_tables(&mut self) {
        let mut tables = core::mem::take(&mut self.file.tables);
        for t in &mut tables {
            t.look_again(self.place(t.sheet).map(|s| &self.sheets[s]), &self.texts);
        }
        self.file.tables = tables;
    }

    /// Tables of the file whose cells make none any more: they are only
    /// cells when it is saved.
    pub fn lost_tables(&self) -> Vec<&str> {
        let lost = |t: &&Table| t.now.is_none() && self.place(t.sheet).is_some();
        let all = self.file.tables.iter().filter(lost);
        all.map(|t| t.name.as_str()).collect()
    }

    /// How formulas are typed and shown.
    pub fn way(&self) -> Way {
        let way = if self.local.point == ',' {
            Way::HERE
        } else {
            Way::FILE
        };
        Way {
            french: self.french,
            marks: false,
            ..way
        }
    }

    pub fn year(&self) -> i64 {
        dates::date(self.now as i64).map_or(2026, |d| d.year)
    }

    /// The last row that may hold something.
    pub fn last_row(&self) -> u32 {
        self.last
    }

    pub fn look(&self, s: usize, a: At) -> &Look {
        self.looks.get(self.sheets[s].look(a))
    }

    // ---- what is shown

    /// How the cell shows, or nothing if it is empty.
    pub fn seen(&self, s: usize, a: At) -> Option<Seen> {
        let sheet = &self.sheets[s];
        let c = sheet.get(a);
        let look = self
            .looks
            .get(if c.look != 0 { c.look } else { sheet.look(a) });
        self.show(c.value, look.format)
    }

    pub fn show(&self, v: Value, code: u16) -> Option<Seen> {
        let f = self.looks.format(code);
        let plain = |text: &str| Seen {
            text: text.into(),
            color: None,
            number: false,
            never: false,
        };
        Some(match v {
            Value::Empty => return None,
            Value::Bool(b) => plain(if b { "TRUE" } else { "FALSE" }),
            Value::Error(e) => plain(e.text()),
            Value::Text(t) => {
                let Shown { text, color } = f.text(self.texts.get(t));
                Seen {
                    color,
                    ..plain(&text)
                }
            }
            Value::Num(n) => match f.number(n, self.local) {
                Some(Shown { text, color }) => Seen {
                    text,
                    color,
                    number: true,
                    never: false,
                },
                None => Seen {
                    number: true,
                    never: true,
                    ..plain("")
                },
            },
        })
    }

    /// What the formula bar has for the cell: what would be typed for it.
    pub fn typed(&self, s: usize, a: At) -> String {
        let c = self.sheets[s].get(a);
        if c.formula != 0 {
            let f = self.formula(c.formula, a, self.way());
            // One for many cells has its mark outside: `{=A1:A3*2}`.
            return match f.strip_prefix('{') {
                Some(f) => ["{=", f].concat(),
                None => ["=", &f].concat(),
            };
        }
        self.typed_value(s, a)
    }

    /// The cell's value, as it would be typed.
    pub fn typed_value(&self, s: usize, a: At) -> String {
        let c = self.sheets[s].get(a);
        let look = self.looks.get(if c.look != 0 {
            c.look
        } else {
            self.sheets[s].look(a)
        });
        let f = self.looks.format(look.format);
        match c.value {
            Value::Empty => String::new(),
            Value::Bool(b) => if b { "TRUE" } else { "FALSE" }.into(),
            Value::Error(e) => e.text().into(),
            Value::Text(t) => {
                let t = self.texts.get(t);
                let as_text = f.is_text()
                    || matches!(input::read(t, self.year()), input::Typed::Text(ref r) if r == t);
                if as_text {
                    t.into()
                } else {
                    alloc::format!("'{t}")
                }
            }
            Value::Num(n) => self.typed_number(n, f),
        }
    }

    fn typed_number(&self, n: f64, f: &format::Format) -> String {
        let l = self.local;
        let show = |code: &str| format::Format::new(code).number(n, l).map(|s| s.text);
        if f.is_date() && n >= 0.0 {
            let (h, m, s, _) = dates::time(n);
            let clock = if s != 0 { "h:mm:ss" } else { "h:mm" };
            let code = match (f.has_day() && n >= 1.0, h + m + s > 0) {
                (true, false) => String::from(format::DATE),
                (true, true) => alloc::format!("{} {clock}", format::DATE),
                (false, _) if n < 1.0 => clock.into(),
                (false, _) if s != 0 => "[h]:mm:ss".into(),
                _ => "[h]:mm".into(),
            };
            if let Some(t) = show(&code)
                && input::as_number(&t, self.year()).is_some_and(|v| crate::num::same(v, n))
            {
                return t;
            }
        }
        if f.is_percent() {
            let mut t = format::plain(crate::num::round(n * 100.0, 12, crate::num::Way::Near), l);
            t.push('%');
            return t;
        }
        format::plain(n, l)
    }

    /// Formula number `id` as the cell `here` has it, without its `=`.
    pub fn formula(&self, id: u32, here: At, way: Way) -> String {
        formula::write(self.formulas.get(id), here, way, self, &self.texts)
    }

    // ---- working out

    /// These cells of the sheet have changed.
    pub(crate) fn touch(&mut self, s: usize, a: At) {
        let sheet = &mut self.sheets[s];
        sheet.mark(a, Mark::Touched, true);
        let one = Area::one(a);
        match self.touched.iter_mut().find(|t| t.sheet == sheet.id) {
            Some(t) => t.area = t.area.with(&one),
            None => self.touched.push(Touched {
                sheet: sheet.id,
                area: one,
            }),
        }
    }

    /// Put a cell there, and note what needs working out.
    pub(crate) fn put(&mut self, s: usize, a: At, c: Cell) {
        let was = self.sheets[s].get(a);
        self.sheets[s].set(a, c);
        if was.formula != c.formula || was.value != c.value {
            self.touch(s, a);
        }
        if c.formula != 0 && self.sheets[s].mark(a, Mark::Listed, true) {
            self.order.push(Spot::new(self.sheets[s].id, a));
        }
    }

    /// Every formula is to be worked out again: cells have moved, or come
    /// from a file.
    pub fn work_all(&mut self) {
        self.touched.clear();
        self.order.clear();
        let mut order = Vec::new();
        for s in &mut self.sheets {
            for m in [Mark::Touched, Mark::Waits, Mark::Busy, Mark::Listed] {
                s.clear_marks(m);
            }
            let id = s.id;
            s.each_by_row(Area::ALL, |p, c| {
                if c.formula != 0 {
                    order.push(Spot::new(id, p));
                }
            });
        }
        // Those beyond this program stay as they are.
        let (mut strange, mut todo) = (Vec::new(), Vec::with_capacity(order.len()));
        for p in order {
            if let Some(s) = self.place(p.sheet) {
                let c = self.sheets[s].get(p.at);
                let keep = c.value != Value::Empty && self.is_strange(c.formula, p.sheet, 0);
                self.sheets[s].mark(p.at, Mark::Listed, true);
                self.sheets[s].mark(p.at, Mark::Waits, !keep);
                if keep { &mut strange } else { &mut todo }.push(p);
            }
        }
        self.order = strange;
        self.work(todo);
    }

    /// Work out what the cells touched ask for.
    pub fn work_out(&mut self) {
        let order = core::mem::take(&mut self.order);
        let (mut keep, mut todo) = (Vec::with_capacity(order.len()), Vec::new());
        // Formulas beside each other are of the same sheet: found once.
        let mut last = (0, None);
        for p in order {
            if last.0 != p.sheet {
                last = (p.sheet, self.place(p.sheet));
            }
            let Some(s) = last.1 else {
                continue;
            };
            let c = self.sheets[s].get(p.at);
            if c.formula == 0 {
                self.sheets[s].mark(p.at, Mark::Listed, false);
                continue;
            }
            // What is in a ring may be out of it by a cell read later.
            let again = self.sheets[s].has_mark(p.at, Mark::Touched)
                || c.value == Value::Error(Error::Circle)
                || self.formulas.is_restless(c.formula)
                || self.needs_touched(c.formula, p, 0);
            if again {
                self.touch(s, p.at);
                self.sheets[s].mark(p.at, Mark::Waits, true);
                todo.push(p);
            } else {
                keep.push(p);
            }
        }
        self.order = keep;
        self.work(todo);
        for t in core::mem::take(&mut self.touched) {
            if let Some(s) = self.place(t.sheet) {
                self.sheets[s].clear_marks(Mark::Touched);
            }
        }
    }

    fn needs_touched(&self, formula: u32, p: Spot, deep: u32) -> bool {
        let check = |sheet: u16, a: Area| {
            let id = if sheet == 0 { p.sheet } else { sheet };
            self.touched.iter().any(|t| {
                t.sheet == id
                    && t.area.meet(&a).is_some_and(|a| {
                        self.place(id)
                            .is_some_and(|s| self.sheets[s].any_mark(a, Mark::Touched))
                    })
            })
        };
        self.formulas.get(formula).iter().any(|i| match &i.node {
            Node::Ref(r) => r.at(p.at).is_some_and(|a| check(r.sheet, Area::one(a))),
            Node::Area(a, b) => area_at(a, b, p.at).is_some_and(|x| check(a.sheet, x)),
            Node::Name(t) => self.defined(self.texts.get(*t), p.sheet).is_some_and(|d| {
                let f = d.formula;
                deep < NAMES_IN_NAMES
                    && (self.formulas.is_restless(f) || self.needs_touched(f, p, deep + 1))
            }),
            // One that could not be read: by the cells its text names.
            Node::Raw(t) => {
                let now = crate::save::Places::new(self, self.place(p.sheet));
                let mut found = false;
                kept::each_cells(self.texts.get(*t), &mut |sheet, a| {
                    let id = match sheet {
                        None => Some(p.sheet),
                        Some(n) => now.sheet(n).map(|s| self.sheets[s].id),
                    };
                    let a = kept::Now::place(&now, sheet, a);
                    found |= id.zip(a).is_some_and(|(id, a)| check(id, a));
                });
                found
            }
            _ => false,
        })
    }

    /// Work these out; each goes to the end of the order.
    fn work(&mut self, todo: Vec<Spot>) {
        self.circles.clear();
        self.last = self.sheets.iter().map(Sheet::end).max().unwrap_or(0);
        let mut stack: Vec<Spot> = Vec::new();
        for first in todo {
            stack.push(first);
            while let Some(&p) = stack.last() {
                let Some(s) = self.place(p.sheet) else {
                    stack.pop();
                    continue;
                };
                if !self.sheets[s].has_mark(p.at, Mark::Waits) {
                    stack.pop();
                    continue;
                }
                self.sheets[s].mark(p.at, Mark::Busy, true);
                let c = self.sheets[s].get(p.at);
                let items = self.formulas.get(c.formula);
                let mut calc = Calc::new(self, s, p.at, items, &self.scratch);
                let v = calc.run();
                let missing = calc.missing;
                if missing.is_empty() {
                    self.finish(s, p, v);
                    stack.pop();
                    continue;
                }
                let busy = |m: &&Spot| {
                    self.place(m.sheet)
                        .is_some_and(|s| self.sheets[s].has_mark(m.at, Mark::Busy))
                };
                match missing.iter().find(busy).copied() {
                    None => stack.extend(missing),
                    Some(m) => {
                        // From the cell it needs up to itself: a ring.
                        let from = stack.iter().rposition(|x| *x == m).unwrap_or(0);
                        let mut ring = stack.split_off(from);
                        ring.retain(|p| busy(&p));
                        if self.circles.len() < 64 {
                            self.circles.push(ring.clone());
                        }
                        for p in ring.into_iter().rev() {
                            if let Some(s) = self.place(p.sheet)
                                && self.sheets[s].has_mark(p.at, Mark::Waits)
                            {
                                self.finish(s, p, Val::Error(Error::Circle));
                            }
                        }
                    }
                }
            }
        }
    }

    fn finish(&mut self, s: usize, p: Spot, v: Val) {
        let v = match v {
            Val::Num(n) => Value::Num(if n == 0.0 { 0.0 } else { n }),
            Val::Bool(b) => Value::Bool(b),
            Val::Text(Text::Kept(t)) => Value::Text(t),
            Val::Text(Text::New(t)) => Value::Text(self.texts.add(&t)),
            Val::Error(e) => Value::Error(e),
            _ => Value::Num(0.0),
        };
        let sheet = &mut self.sheets[s];
        sheet.mark(p.at, Mark::Waits, false);
        sheet.mark(p.at, Mark::Busy, false);
        sheet.set_value(p.at, v);
        self.order.push(p);
    }

    /// Whether anything in the book changes by itself (`TODAY`).
    pub fn is_restless(&self) -> bool {
        self.order.iter().any(|p| {
            self.place(p.sheet)
                .is_some_and(|s| self.formulas.is_restless(self.sheets[s].get(p.at).formula))
        })
    }

    /// Forget texts and formulas nothing uses any more, when there may be
    /// many.
    pub(crate) fn tidy(&mut self) {
        if !self.texts.is_full() && !self.formulas.is_full() {
            return;
        }
        let mut formulas = vec![false; self.formulas.count() + 1];
        let mut texts = vec![false; self.texts.count()];
        let mut see = |c: &Cell| {
            formulas[c.formula as usize] = true;
            if let Value::Text(t) = c.value {
                texts[t as usize] = true;
            }
        };
        for s in &self.sheets {
            s.each(Area::ALL, |_, c| see(&c));
        }
        for s in self.undo.iter().chain(&self.redo).chain(&self.step) {
            s.each_cell(&mut see);
        }
        if let Some(c) = &self.clip {
            c.cells.iter().for_each(|c| see(&c.1));
        }
        for d in self.names.iter().chain(self.old_names()) {
            formulas[d.formula as usize] = true;
        }
        for (id, used) in formulas.iter().enumerate().skip(1) {
            if !used {
                continue;
            }
            for i in self.formulas.get(id as u32) {
                if let Node::Text(t)
                | Node::Name(t)
                | Node::Unknown(t, _)
                | Node::Raw(t)
                | Node::Told(t) = i.node
                {
                    texts[t as usize] = true;
                }
            }
        }
        self.formulas.keep(&formulas);
        self.texts.keep(&texts);
        self.written.retain(|t, _| texts[*t as usize]);
    }
}
