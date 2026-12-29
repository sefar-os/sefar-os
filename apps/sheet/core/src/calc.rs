// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Working out one formula.

use crate::book::{Book, Spot};
use crate::dates;
use crate::format::{self, Format};
use crate::formula::{Item, Node, Op, area_at, kids};
use crate::funcs::{F, Takes};
use crate::input;
use crate::num::{self, Way};
use crate::refs::{Area, At, at};
use crate::sheet::{Error, Sheet, Value};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::cmp::Ordering;

#[derive(Clone, Debug)]
pub enum Text {
    /// One of the book's.
    Kept(u32),
    New(Rc<str>),
}

/// What a part of a formula comes to.
#[derive(Clone, Debug)]
pub enum Val {
    /// An empty cell.
    Blank,
    /// A value left out.
    Nothing,
    Num(f64),
    Bool(bool),
    Text(Text),
    Error(Error),
    /// Cells of the sheet at this place in the book.
    Area(usize, Area),
    Grid(Rc<Grid>),
}

#[derive(Debug)]
pub struct Grid {
    rows: u32,
    cols: u32,
    /// Row by row.
    cells: Vec<Val>,
}

type Res<T> = Result<T, Error>;

#[path = "more.rs"]
mod more;

/// The longest text a formula makes.
const LONGEST: usize = 32_767;

fn text(s: String) -> Val {
    if s.chars().count() > LONGEST {
        return Val::Error(Error::Value);
    }
    Val::Text(Text::New(s.into()))
}

fn number(v: f64) -> Val {
    if v.is_finite() {
        Val::Num(v)
    } else {
        Val::Error(Error::Num)
    }
}

fn done(r: Res<Val>) -> Val {
    r.unwrap_or_else(Val::Error)
}

/// Letters are the same whether large or small.
pub fn same_text(a: &str, b: &str) -> bool {
    a == b || {
        let low = |s| str::chars(s).flat_map(char::to_lowercase);
        low(a).eq(low(b))
    }
}

pub fn order_text(a: &str, b: &str) -> Ordering {
    let low = |s| str::chars(s).flat_map(char::to_lowercase);
    low(a).cmp(low(b))
}

pub struct Calc<'a> {
    book: &'a Book,
    here: At,
    /// The place of its sheet in the book.
    sheet: usize,
    items: &'a [Item],
    /// Cells it needs that still wait to be worked out themselves.
    pub missing: Vec<Spot>,
    scratch: &'a Scratch,
    /// How many names it is inside of.
    deep: u32,
}

/// How deep names may stand for other names.
pub const NAMES_IN_NAMES: u32 = 16;

/// So many cells one formula fills at most, to be worked out here: each of
/// them works out all of it.
pub const FILLED: u64 = 500;

/// The first cell of those that the formula of `here` fills, if it is one
/// that fills many and that this program can work out.
fn array_of(b: &Book, sheet: usize, here: At, items: &[Item]) -> Option<At> {
    let said = |items: &[Item]| match items.last()?.node {
        Node::Unknown(t, _) => b.texts.get(t).strip_prefix('{'),
        _ => None,
    };
    let from = match (said(items)?, &items[0].node) {
        ("}", Node::Ref(r)) => r.at(here)?,
        _ => here,
    };
    let first = said(b.formulas.get(b.sheets[sheet].get(from).formula))?;
    first.contains(" t=\"array\"").then_some(from)
}

/// What is kept from one formula to the next.
pub struct Scratch {
    /// Where the numbers by chance come from; never 0.
    pub seed: Cell<u64>,
    /// The last format `TEXT` was called with.
    format: RefCell<Option<(Rc<str>, Format)>>,
}

impl Default for Scratch {
    fn default() -> Scratch {
        Scratch {
            seed: Cell::new(0x9e37_79b9_7f4a_7c15),
            format: RefCell::new(None),
        }
    }
}

/// What a cell must meet: `">=10"`, `"أجور*"`.
enum Rule {
    Num(Op, f64),
    Bool(Op, bool),
    Error(Error),
    Text(Op, String),
    /// Only cells with nothing in them (`"="`).
    Empty,
    /// Nothing, or a text without letters.
    Bare,
    /// Anything.
    Full,
}

impl<'a> Calc<'a> {
    pub fn new(
        book: &'a Book,
        sheet: usize,
        here: At,
        items: &'a [Item],
        scratch: &'a Scratch,
    ) -> Calc<'a> {
        Calc {
            book,
            here,
            sheet,
            items,
            missing: Vec::new(),
            scratch,
            deep: 0,
        }
    }

    /// The whole formula, as one value.
    pub fn run(&mut self) -> Val {
        if self.items.is_empty() {
            return Val::Error(Error::Name);
        }
        let v = match self.filled() {
            Some(v) => v,
            None => self.eval(self.items.len() - 1, false),
        };
        match self.one(v) {
            Val::Blank | Val::Nothing => Val::Num(0.0),
            v => v,
        }
    }

    /// The cell's part of a formula that fills many cells: each of them works
    /// it out as the first one does, and takes its own value.
    fn filled(&mut self) -> Option<Val> {
        let from = array_of(self.book, self.sheet, self.here, self.items)?;
        let own = &self.book.sheets[self.sheet];
        let a = own.own.arrays().find(|a| a.first() == from)?;
        if !a.has(self.here) || a.count() > FILLED {
            return None;
        }
        let place = at(self.here.row - from.row, self.here.col - from.col);
        let items = self.book.formulas.get(own.get(from).formula);
        (self.items, self.here) = (&items[..items.len() - 1], from);
        let v = self.eval(self.items.len() - 1, true);
        if !self.missing.is_empty() {
            return Some(Val::Blank);
        }
        let (rows, cols) = Self::size(&v);
        // One row or one column is that of all of them.
        let p = at(
            if rows == 1 { 0 } else { place.row },
            if cols == 1 { 0 } else { place.col },
        );
        Some(if p.row < rows && p.col < cols {
            self.pick(&v, p)
        } else {
            Val::Error(Error::NotThere)
        })
    }

    // ---- cells

    fn sheet_at(&self, i: usize) -> &'a Sheet {
        let book: &'a Book = self.book;
        &book.sheets[i]
    }

    fn cell(&mut self, sheet: usize, a: At) -> Val {
        let s = self.sheet_at(sheet);
        match s.known(a) {
            Some(v) => val(v),
            None => {
                self.missing.push(Spot::new(s.id, a));
                Val::Blank
            }
        }
    }

    fn sheet_of(&self, id: u16) -> Option<usize> {
        if id == 0 {
            return Some(self.sheet);
        }
        self.book.place(id)
    }

    /// Rows after the last that any sheet uses are left out.
    fn clip(&self, a: Area) -> Area {
        let last = self.book.last_row();
        Area {
            r1: a.r1.min(last.max(a.r0)),
            ..a
        }
    }

    /// Every filled cell or value of `v`, until `f` says to stop.
    fn each(&mut self, v: &Val, mut f: impl FnMut(At, Val) -> bool) {
        match v {
            Val::Area(s, a) => {
                let sheet = self.sheet_at(*s);
                let missing = &mut self.missing;
                sheet.values(*a, |p, v, waits| {
                    if waits {
                        missing.push(Spot::new(sheet.id, p));
                        return false;
                    }
                    f(at(p.row - a.r0, p.col - a.c0), val(v))
                });
            }
            Val::Grid(g) => {
                for (i, v) in g.cells.iter().enumerate() {
                    let i = i as u32;
                    if f(at(i / g.cols, i % g.cols), v.clone()) {
                        return;
                    }
                }
            }
            v => {
                f(at(0, 0), v.clone());
            }
        }
    }

    fn size(v: &Val) -> (u32, u32) {
        match v {
            Val::Area(_, a) => (a.rows(), a.cols()),
            Val::Grid(g) => (g.rows, g.cols),
            _ => (1, 1),
        }
    }

    /// The value at a place in `v`, from 0.
    fn pick(&mut self, v: &Val, p: At) -> Val {
        match v {
            Val::Area(s, a) => {
                let there = at(a.r0 + p.row, a.c0 + p.col);
                if a.has(there) {
                    self.cell(*s, there)
                } else {
                    Val::Error(Error::NotThere)
                }
            }
            Val::Grid(g) => g
                .cells
                .get((p.row * g.cols + p.col) as usize)
                .filter(|_| p.col < g.cols)
                .cloned()
                .unwrap_or(Val::Error(Error::NotThere)),
            v => v.clone(),
        }
    }

    /// One value of what may be many: of an area, that beside the cell.
    fn one(&mut self, v: Val) -> Val {
        match v {
            Val::Area(s, a) => {
                let p = if a.is_one() {
                    a.first()
                } else if a.cols() == 1 && (a.r0..=a.r1).contains(&self.here.row) {
                    at(self.here.row, a.c0)
                } else if a.rows() == 1 && (a.c0..=a.c1).contains(&self.here.col) {
                    at(a.r0, self.here.col)
                } else {
                    return Val::Error(Error::Value);
                };
                self.cell(s, p)
            }
            Val::Grid(g) => g.cells.first().cloned().unwrap_or(Val::Blank),
            v => v,
        }
    }

    // ---- turning values into what is needed

    fn str(&self, t: &Text) -> Rc<str> {
        match t {
            Text::Kept(id) => self.book.texts.get(*id).into(),
            Text::New(s) => s.clone(),
        }
    }

    fn with_str<T>(&self, t: &Text, f: impl FnOnce(&str) -> T) -> T {
        match t {
            Text::Kept(id) => f(self.book.texts.get(*id)),
            Text::New(s) => f(s),
        }
    }

    pub fn to_num(&self, v: &Val) -> Res<f64> {
        match v {
            Val::Num(n) => Ok(*n),
            Val::Blank | Val::Nothing => Ok(0.0),
            Val::Bool(b) => Ok(f64::from(u8::from(*b))),
            Val::Text(t) => self
                .with_str(t, |s| input::as_number(s, self.book.year()))
                .ok_or(Error::Value),
            Val::Error(e) => Err(*e),
            Val::Area(..) | Val::Grid(_) => Err(Error::Value),
        }
    }

    pub fn to_text(&self, v: &Val) -> Res<Rc<str>> {
        Ok(match v {
            Val::Num(n) => format::plain(*n, self.book.local).into(),
            Val::Blank | Val::Nothing => "".into(),
            Val::Bool(true) => "TRUE".into(),
            Val::Bool(false) => "FALSE".into(),
            Val::Text(t) => self.str(t),
            Val::Error(e) => return Err(*e),
            Val::Area(..) | Val::Grid(_) => return Err(Error::Value),
        })
    }

    fn to_bool(&self, v: &Val) -> Res<bool> {
        match v {
            Val::Bool(b) => Ok(*b),
            Val::Num(n) => Ok(*n != 0.0),
            Val::Blank | Val::Nothing => Ok(false),
            Val::Error(e) => Err(*e),
            Val::Text(t) => self.with_str(t, |s| match s.to_uppercase().as_str() {
                "TRUE" | "VRAI" => Ok(true),
                "FALSE" | "FAUX" => Ok(false),
                _ => Err(Error::Value),
            }),
            Val::Area(..) | Val::Grid(_) => Err(Error::Value),
        }
    }

    fn to_int(&self, v: &Val) -> Res<i64> {
        let n = self.to_num(v)?;
        if n.abs() < 9e15 {
            Ok(num::floor(n) as i64)
        } else {
            Err(Error::Num)
        }
    }

    /// A date's number.
    fn to_day(&self, v: &Val) -> Res<i64> {
        let n = self.to_int(v)?;
        if (0..=dates::LAST).contains(&n) {
            Ok(n)
        } else {
            Err(Error::Num)
        }
    }

    // ---- the parts

    /// Part `i`. `many`: areas are worked on cell by cell.
    fn eval(&mut self, i: usize, many: bool) -> Val {
        // What stands to the left of an operator may go on for thousands of
        // parts (1+2+3+…): walked, not called.
        let mut ops = Vec::new();
        let mut left = i;
        while let Node::Op(op) = self.items[left].node {
            let right = left - 1;
            ops.push((op, right));
            left = right - usize::from(self.items[right].len);
        }
        let mut v = self.part(left, many);
        while let Some((op, right)) = ops.pop() {
            let b = self.eval(right, many);
            v = self.pair(v, b, many, |c, a, b| c.op(op, a, b));
        }
        v
    }

    /// What a name given to cells, or to a formula, comes to.
    fn name(&mut self, name: &str, many: bool) -> Val {
        let book: &'a Book = self.book;
        let own = book.sheets[self.sheet].id;
        let Some(d) = book.defined(name, own) else {
            return Val::Error(Error::Name);
        };
        let items = book.formulas.get(d.formula);
        if self.deep >= NAMES_IN_NAMES || items.is_empty() {
            return Val::Error(Error::Name);
        }
        // Its parts are worked out in this one's place.
        let was = core::mem::replace(&mut self.items, items);
        self.deep += 1;
        let v = self.eval(items.len() - 1, many);
        self.deep -= 1;
        self.items = was;
        v
    }

    fn part(&mut self, i: usize, many: bool) -> Val {
        match self.items[i].node {
            Node::Num(v) => Val::Num(v),
            Node::Text(t) => Val::Text(Text::Kept(t)),
            Node::Bool(b) => Val::Bool(b),
            Node::Error(e) => Val::Error(e),
            Node::Nothing => Val::Nothing,
            Node::Name(t) => {
                let book: &Book = self.book;
                self.name(book.texts.get(t), many)
            }
            Node::Unknown(..) | Node::Raw(_) => Val::Error(Error::Name),
            Node::Ref(r) => match (self.sheet_of(r.sheet), r.at(self.here)) {
                (Some(s), Some(p)) => Val::Area(s, Area::one(p)),
                _ => Val::Error(Error::Ref),
            },
            Node::Area(a, b) => match (self.sheet_of(a.sheet), area_at(&a, &b, self.here)) {
                (Some(s), Some(a)) => Val::Area(s, a),
                _ => Val::Error(Error::Ref),
            },
            Node::Paren | Node::Told(_) => self.eval(i - 1, many),
            Node::Plus => self.eval(i - 1, many),
            Node::Neg => {
                let v = self.eval(i - 1, many);
                self.pair(v, Val::Num(-1.0), many, |c, a, _| {
                    done(c.to_num(&a).map(|n| Val::Num(-n)))
                })
            }
            Node::Percent => {
                let v = self.eval(i - 1, many);
                self.pair(v, Val::Num(100.0), many, |c, a, _| {
                    done(c.to_num(&a).map(|n| Val::Num(n / 100.0)))
                })
            }
            Node::Op(_) => Val::Error(Error::Value), // seen to in `eval`
            Node::Call(f, _) => self.call(f, i, many),
        }
    }

    /// `f` of two values, or of each two when either is many.
    fn pair(&mut self, a: Val, b: Val, many: bool, f: impl Fn(&mut Self, Val, Val) -> Val) -> Val {
        let is_many = |v: &Val| Self::size(v) != (1, 1);
        if !many || !is_many(&a) && !is_many(&b) {
            let (a, b) = (self.one(a), self.one(b));
            return f(self, a, b);
        }
        self.broad(&[a, b], |c, v| {
            let b = v.pop().unwrap_or(Val::Blank);
            let a = v.pop().unwrap_or(Val::Blank);
            f(c, a, b)
        })
    }

    /// `f` for each place of the largest of `all`; one value, row or column
    /// goes with every other.
    fn broad(&mut self, all: &[Val], f: impl Fn(&mut Self, &mut Vec<Val>) -> Val) -> Val {
        let all: Vec<Val> = all
            .iter()
            .map(|v| match v {
                Val::Area(s, a) => Val::Area(*s, self.clip(*a)),
                v => v.clone(),
            })
            .collect();
        let rows = all.iter().map(|v| Self::size(v).0).max().unwrap_or(1);
        let cols = all.iter().map(|v| Self::size(v).1).max().unwrap_or(1);
        if u64::from(rows) * u64::from(cols) > 4_000_000 {
            return Val::Error(Error::Num);
        }
        let mut cells = Vec::with_capacity((rows * cols) as usize);
        let mut args = Vec::with_capacity(all.len());
        for r in 0..rows {
            for c in 0..cols {
                args.clear();
                for v in &all {
                    let (h, w) = Self::size(v);
                    let p = at(if h == 1 { 0 } else { r }, if w == 1 { 0 } else { c });
                    let v = if p.row < h && p.col < w {
                        self.pick(v, p)
                    } else {
                        Val::Error(Error::NotThere)
                    };
                    args.push(v);
                }
                cells.push(f(self, &mut args));
            }
        }
        Val::Grid(Rc::new(Grid { rows, cols, cells }))
    }

    fn op(&mut self, op: Op, a: Val, b: Val) -> Val {
        done((|| {
            Ok(match op {
                Op::Add => number(num::add(self.to_num(&a)?, self.to_num(&b)?)),
                Op::Sub => number(num::add(self.to_num(&a)?, -self.to_num(&b)?)),
                Op::Mul => number(self.to_num(&a)? * self.to_num(&b)?),
                Op::Div => {
                    let (a, b) = (self.to_num(&a)?, self.to_num(&b)?);
                    if b == 0.0 {
                        return Err(Error::Div0);
                    }
                    number(a / b)
                }
                Op::Pow => {
                    let (a, b) = (self.to_num(&a)?, self.to_num(&b)?);
                    if a == 0.0 && b <= 0.0 {
                        return Err(if b == 0.0 { Error::Num } else { Error::Div0 });
                    }
                    number(num::power(a, b))
                }
                Op::Join => {
                    let (a, b) = (self.to_text(&a)?, self.to_text(&b)?);
                    let mut s = String::with_capacity(a.len() + b.len());
                    s.push_str(&a);
                    s.push_str(&b);
                    text(s)
                }
                _ => {
                    if let Val::Error(e) = a {
                        return Err(e);
                    }
                    if let Val::Error(e) = b {
                        return Err(e);
                    }
                    let o = self.order(&a, &b);
                    Val::Bool(match op {
                        Op::Eq => o == Ordering::Equal,
                        Op::Ne => o != Ordering::Equal,
                        Op::Lt => o == Ordering::Less,
                        Op::Le => o != Ordering::Greater,
                        Op::Gt => o == Ordering::Greater,
                        _ => o != Ordering::Less,
                    })
                }
            })
        })())
    }

    /// Numbers before texts before true and false; an empty cell is as
    /// nothing of the other's kind.
    fn order(&self, a: &Val, b: &Val) -> Ordering {
        let kind = |v: &Val| match v {
            Val::Text(_) => 1,
            Val::Bool(_) => 2,
            Val::Blank | Val::Nothing => 3,
            _ => 0,
        };
        match (a, b) {
            (Val::Num(a), Val::Num(b)) => order_num(*a, *b),
            (Val::Bool(a), Val::Bool(b)) => a.cmp(b),
            (Val::Text(a), Val::Text(b)) => {
                self.with_str(a, |a| self.with_str(b, |b| order_text(a, b)))
            }
            (Val::Blank | Val::Nothing, Val::Blank | Val::Nothing) => Ordering::Equal,
            (Val::Blank | Val::Nothing, o) => match o {
                Val::Num(n) => order_num(0.0, *n),
                Val::Bool(b) => false.cmp(b),
                Val::Text(t) if self.with_str(t, str::is_empty) => Ordering::Equal,
                _ => Ordering::Less,
            },
            (o, Val::Blank | Val::Nothing) => self.order(&Val::Blank, o).reverse(),
            _ => kind(a).cmp(&kind(b)),
        }
    }

    // ---- functions

    fn call(&mut self, f: F, i: usize, many: bool) -> Val {
        let kids = kids(self.items, i);
        match f.info().takes {
            Takes::Itself => self.itself(f, &kids, many),
            Takes::Ones => {
                let mut args: Vec<Val> = kids.iter().map(|k| self.eval(*k, many)).collect();
                if many && args.iter().any(|v| Self::size(v) != (1, 1)) {
                    return self.broad(&args, |c, v| done(c.ones(f, v)));
                }
                for v in &mut args {
                    let was = core::mem::replace(v, Val::Blank);
                    *v = self.one(was);
                }
                done(self.ones(f, &args))
            }
            Takes::Areas => {
                let args: Vec<Val> = kids.iter().map(|k| self.eval(*k, true)).collect();
                // Every cell that waits comes first, even one the function
                // might not get to: a ring is one wherever the walk begins.
                for v in &args {
                    if let Val::Area(s, a) = v
                        && !matches!(f, F::Row | F::Column | F::Rows | F::Columns)
                    {
                        let sheet = self.sheet_at(*s);
                        let missing = &mut self.missing;
                        sheet.waiting(*a, |p| missing.push(Spot::new(sheet.id, p)));
                    }
                }
                if !self.missing.is_empty() {
                    return Val::Blank;
                }
                done(self.areas(f, &args))
            }
        }
    }

    fn itself(&mut self, f: F, kids: &[usize], many: bool) -> Val {
        if matches!(f, F::Ifs | F::Switch) {
            return self.cases(f, kids, many);
        }
        let before = self.missing.len();
        let first = self.eval(kids[0], many);
        if many && Self::size(&first) != (1, 1) {
            // Each cell by itself: everything is needed.
            let mut all = vec![first];
            for k in &kids[1..] {
                all.push(self.eval(*k, true));
            }
            return self.broad(&all, |c, v| {
                let first = v[0].clone();
                match c.which(f, &first, v.len()) {
                    Ok(Some(n)) => v[n].clone(),
                    Ok(None) => Val::Bool(false),
                    Err(e) => Val::Error(e),
                }
            });
        }
        let first = self.one(first);
        if self.missing.len() > before {
            return Val::Blank; // which of the others it needs is not known yet
        }
        match self.which(f, &first, kids.len()) {
            Ok(Some(0)) => first,
            Ok(Some(n)) => match self.eval(kids[n], many) {
                Val::Nothing => Val::Num(0.0),
                v => v,
            },
            Ok(None) => Val::Bool(false),
            Err(e) => Val::Error(e),
        }
    }

    /// Which of its values `f` comes to, given the first.
    fn which(&self, f: F, first: &Val, count: usize) -> Res<Option<usize>> {
        Ok(match f {
            F::If => {
                let n = if self.to_bool(first)? { 1 } else { 2 };
                (n < count).then_some(n)
            }
            F::IfError => Some(usize::from(matches!(first, Val::Error(_)))),
            F::IfNa => Some(usize::from(matches!(first, Val::Error(Error::NotThere)))),
            _ => {
                let n = self.to_int(first)?;
                let ok = n >= 1 && (n as usize) < count;
                Some(if ok {
                    n as usize
                } else {
                    return Err(Error::Value);
                })
            }
        })
    }

    /// Functions of single values.
    fn ones(&mut self, f: F, v: &[Val]) -> Res<Val> {
        // Those that look at what a value is take errors too.
        match f {
            F::IsBlank => return Ok(Val::Bool(matches!(v[0], Val::Blank))),
            F::IsNumber => return Ok(Val::Bool(matches!(v[0], Val::Num(_)))),
            F::IsText => return Ok(Val::Bool(matches!(v[0], Val::Text(_)))),
            F::IsNonText => return Ok(Val::Bool(!matches!(v[0], Val::Text(_)))),
            F::IsLogical => return Ok(Val::Bool(matches!(v[0], Val::Bool(_)))),
            F::IsError => return Ok(Val::Bool(matches!(v[0], Val::Error(_)))),
            F::IsNa => return Ok(Val::Bool(matches!(v[0], Val::Error(Error::NotThere)))),
            F::IsErr => {
                let e = matches!(v[0], Val::Error(e) if e != Error::NotThere);
                return Ok(Val::Bool(e));
            }
            _ => {}
        }
        if let Some(Val::Error(e)) = v.iter().find(|v| matches!(v, Val::Error(_))) {
            return Err(*e);
        }
        let n = |i: usize| self.to_num(&v[i]);
        let int = |i: usize| self.to_int(&v[i]);
        let s = |i: usize| self.to_text(&v[i]);
        let has = |i: usize| v.len() > i && !matches!(v[i], Val::Nothing);
        Ok(match f {
            F::Not => Val::Bool(!self.to_bool(&v[0])?),
            F::True => Val::Bool(true),
            F::False => Val::Bool(false),
            F::Round | F::RoundUp | F::RoundDown => {
                let way = match f {
                    F::Round => Way::Near,
                    F::RoundUp => Way::Up,
                    _ => Way::Down,
                };
                number(num::round(n(0)?, int(1)?.clamp(-400, 400) as i32, way))
            }
            F::Trunc => {
                let d = if has(1) { int(1)? } else { 0 };
                number(num::round(n(0)?, d.clamp(-400, 400) as i32, Way::Down))
            }
            F::Int => number(num::floor(n(0)?)),
            F::Ceiling | F::Floor | F::MRound => {
                let (x, step) = (n(0)?, n(1)?);
                if x == 0.0 || step == 0.0 {
                    return if f == F::Floor && step == 0.0 && x != 0.0 {
                        Err(Error::Div0)
                    } else {
                        Ok(Val::Num(0.0))
                    };
                }
                if x > 0.0 && step < 0.0 || f == F::MRound && x < 0.0 && step > 0.0 {
                    return Err(Error::Num);
                }
                let q = x / step;
                // Up means away from -infinity, unless both are below zero.
                let r = match f {
                    F::MRound => num::round(q, 0, Way::Near),
                    F::Ceiling if q > 0.0 => num::round(q, 0, Way::Up),
                    F::Ceiling => num::round(q, 0, Way::Down),
                    _ if q > 0.0 => num::round(q, 0, Way::Down),
                    _ => num::round(q, 0, Way::Up),
                };
                let digits = |v: f64| {
                    format::plain(v, FILE)
                        .split_once('.')
                        .map_or(0, |d| d.1.len())
                };
                number(num::round(r * step, digits(step).min(15) as i32, Way::Near))
            }
            F::Even | F::Odd => {
                let x = n(0)?;
                let a = num::round(x.abs(), 0, Way::Up);
                let odd = num::fmod(a, 2.0) != 0.0;
                let a = if f == F::Even {
                    a + f64::from(u8::from(odd))
                } else {
                    a + f64::from(u8::from(!odd))
                };
                number(if x < 0.0 { -a } else { a })
            }
            F::Abs => number(n(0)?.abs()),
            F::Sign => {
                let x = n(0)?;
                Val::Num(f64::from(i8::from(x > 0.0) - i8::from(x < 0.0)))
            }
            F::Mod => {
                let (a, b) = (n(0)?, n(1)?);
                if b == 0.0 {
                    return Err(Error::Div0);
                }
                number(num::modulo(a, b))
            }
            F::Quotient => {
                let (a, b) = (n(0)?, n(1)?);
                if b == 0.0 {
                    return Err(Error::Div0);
                }
                number(num::trunc(a / b))
            }
            F::Power => return Ok(self.op(Op::Pow, v[0].clone(), v[1].clone())),
            F::Sqrt => number(num::sqrt(n(0)?)),
            F::Exp => number(num::exp(n(0)?)),
            F::Ln => number(num::ln(n(0)?)),
            F::Log10 => number(num::log10(n(0)?)),
            F::Log => {
                let base = if has(1) { n(1)? } else { 10.0 };
                if base == 1.0 {
                    return Err(Error::Div0);
                }
                number(if base == 10.0 {
                    num::log10(n(0)?)
                } else {
                    num::log(n(0)?, base)
                })
            }
            F::Pi => Val::Num(num::PI),
            F::Sin => number(num::sin(n(0)?)),
            F::Cos => number(num::cos(n(0)?)),
            F::Tan => number(num::sin(n(0)?) / num::cos(n(0)?)),
            F::Asin => number(num::asin(n(0)?)),
            F::Acos => number(num::acos(n(0)?)),
            F::Atan => number(num::atan(n(0)?)),
            F::Atan2 => {
                let (x, y) = (n(0)?, n(1)?);
                if x == 0.0 && y == 0.0 {
                    return Err(Error::Div0);
                }
                number(num::atan2(y, x))
            }
            F::Radians => number(n(0)? * num::PI / 180.0),
            F::Degrees => number(n(0)? * 180.0 / num::PI),
            F::Rand => Val::Num(self.chance()),
            F::RandBetween => {
                let (a, b) = (-num::floor(-n(0)?), num::floor(n(1)?));
                if a > b {
                    return Err(Error::Num);
                }
                number(a + num::floor(self.chance() * (b - a + 1.0)))
            }
            F::Left | F::Right => {
                let s = s(0)?;
                let k = if has(1) { int(1)? } else { 1 };
                let k = usize::try_from(k).map_err(|_| Error::Value)?;
                let all = s.chars().count();
                let skip = if f == F::Left {
                    0
                } else {
                    all.saturating_sub(k)
                };
                text(s.chars().skip(skip).take(k).collect())
            }
            F::Mid => {
                let (from, k) = (int(1)?, int(2)?);
                if from < 1 || k < 0 {
                    return Err(Error::Value);
                }
                text(
                    s(0)?
                        .chars()
                        .skip(from as usize - 1)
                        .take(k as usize)
                        .collect(),
                )
            }
            F::Len => Val::Num(s(0)?.chars().count() as f64),
            F::Trim => {
                let s = s(0)?;
                let words: Vec<&str> = s.split(' ').filter(|w| !w.is_empty()).collect();
                text(words.join(" "))
            }
            F::Upper => text(s(0)?.to_uppercase()),
            F::Lower => text(s(0)?.to_lowercase()),
            F::Proper => {
                let (mut out, mut inside) = (String::new(), false);
                for c in s(0)?.chars() {
                    if inside {
                        out.extend(c.to_lowercase());
                    } else {
                        out.extend(c.to_uppercase());
                    }
                    inside = c.is_alphabetic();
                }
                text(out)
            }
            F::Concatenate => {
                let mut out = String::new();
                for i in 0..v.len() {
                    out.push_str(&s(i)?);
                }
                text(out)
            }
            F::Substitute => {
                let (t, old, new) = (s(0)?, s(1)?, s(2)?);
                if old.is_empty() {
                    return Ok(Val::Text(Text::New(t)));
                }
                if !has(3) {
                    return Ok(text(t.replace(&*old, &new)));
                }
                let which = int(3)?;
                if which < 1 {
                    return Err(Error::Value);
                }
                match t.match_indices(&*old).nth(which as usize - 1) {
                    None => Val::Text(Text::New(t)),
                    Some((i, _)) => {
                        let mut out = String::from(&t[..i]);
                        out.push_str(&new);
                        out.push_str(&t[i + old.len()..]);
                        text(out)
                    }
                }
            }
            F::Replace => {
                let (t, from, k, new) = (s(0)?, int(1)?, int(2)?, s(3)?);
                if from < 1 || k < 0 {
                    return Err(Error::Value);
                }
                let from = from as usize - 1;
                let mut out: String = t.chars().take(from).collect();
                out.push_str(&new);
                out.extend(t.chars().skip(from.saturating_add(k as usize)));
                text(out)
            }
            F::Find | F::Search => {
                let (what, t) = (s(0)?, s(1)?);
                let from = if has(2) { int(2)? } else { 1 };
                let all = t.chars().count();
                if from < 1 || from as usize > all + 1 {
                    return Err(Error::Value);
                }
                let from = from as usize - 1;
                let t: Vec<char> = t.chars().collect();
                let found = (from..=all).find(|i| {
                    let rest = &t[*i..];
                    if f == F::Find {
                        what.chars().count() <= rest.len()
                            && what.chars().zip(rest).all(|(a, b)| a == *b)
                    } else {
                        let mut p: Vec<char> = what.chars().collect();
                        p.push('*');
                        fits(&p, rest)
                    }
                });
                Val::Num(found.ok_or(Error::Value)? as f64 + 1.0)
            }
            F::Rept => {
                let (t, k) = (s(0)?, int(1)?);
                if k < 0 || t.len().saturating_mul(k as usize) > LONGEST * 4 {
                    return Err(Error::Value);
                }
                text(t.repeat(k as usize))
            }
            F::Exact => Val::Bool(s(0)? == s(1)?),
            F::Value => match &v[0] {
                Val::Text(_) | Val::Num(_) => number(n(0)?),
                Val::Blank => Val::Num(0.0),
                _ => return Err(Error::Value),
            },
            F::Text => {
                let code = s(1)?;
                let mut kept = self.scratch.format.borrow_mut();
                if kept.as_ref().is_none_or(|k| k.0 != code) {
                    *kept = Some((code.clone(), Format::typed(&code)));
                }
                let f = &kept.as_ref().ok_or(Error::Value)?.1;
                let l = self.book.local;
                match (&v[0], n(0)) {
                    (Val::Bool(_), _) => Val::Text(Text::New(s(0)?)),
                    (_, Ok(_)) if code.is_empty() => text(String::new()),
                    (_, Ok(x)) => text(f.number(x, l).ok_or(Error::Value)?.text),
                    (Val::Text(_), Err(_)) => text(f.text(&s(0)?).text),
                    (_, Err(e)) => return Err(e),
                }
            }
            F::Char => {
                let k = u32::try_from(int(0)?).map_err(|_| Error::Value)?;
                let c = char::from_u32(k).filter(|_| k > 0);
                text(c.ok_or(Error::Value)?.into())
            }
            F::Code => Val::Num(s(0)?.chars().next().ok_or(Error::Value)? as u32 as f64),
            F::T => match &v[0] {
                Val::Text(t) => Val::Text(t.clone()),
                _ => text(String::new()),
            },
            F::N => match &v[0] {
                Val::Num(_) | Val::Bool(_) => Val::Num(n(0)?),
                _ => Val::Num(0.0),
            },
            F::Date => Val::Num(dates::build(n(0)?, n(1)?, n(2)?).ok_or(Error::Num)?),
            F::Time => {
                let s = num::trunc(n(0)?) * 3600.0 + num::trunc(n(1)?) * 60.0 + num::trunc(n(2)?);
                if s < 0.0 {
                    return Err(Error::Num);
                }
                number(num::fmod(s, 86_400.0) / 86_400.0)
            }
            F::Year | F::Month | F::Day => {
                let d = dates::date(self.to_day(&v[0])?).ok_or(Error::Num)?;
                Val::Num(match f {
                    F::Year => d.year as f64,
                    F::Month => f64::from(d.month),
                    _ => f64::from(d.day),
                })
            }
            F::Hour | F::Minute | F::Second => {
                let x = n(0)?;
                if x < 0.0 {
                    return Err(Error::Num);
                }
                // To the nearest second, as they show.
                let t = num::round(x * 86_400.0, 0, Way::Near) / 86_400.0;
                let (h, m, s, _) = dates::time(t);
                Val::Num(f64::from(match f {
                    F::Hour => h,
                    F::Minute => m,
                    _ => s,
                }))
            }
            F::Today => Val::Num(num::floor(self.book.now)),
            F::Now => Val::Num(self.book.now),
            F::WeekDay => {
                let day = i64::from(dates::weekday(self.to_day(&v[0])?)); // 0: Sunday
                Val::Num(match if has(1) { int(1)? } else { 1 } {
                    1 | 17 => day + 1,
                    2 | 11 => (day + 6) % 7 + 1,
                    3 => (day + 6) % 7,
                    k @ 12..=16 => (day + 17 - k) % 7 + 1,
                    _ => return Err(Error::Num),
                } as f64)
            }
            F::DateValue => {
                let d = input::date_time(&s(0)?, self.book.year()).ok_or(Error::Value)?;
                if d.0 < 1.0 {
                    return Err(Error::Value);
                }
                Val::Num(num::floor(d.0))
            }
            F::TimeValue => {
                let d = input::date_time(&s(0)?, self.book.year()).ok_or(Error::Value)?;
                Val::Num(d.0 - num::floor(d.0))
            }
            F::EDate => {
                let by = num::trunc(n(1)?);
                let to = dates::months_on(self.to_day(&v[0])?, by.clamp(-1e6, 1e6) as i64);
                Val::Num(to.ok_or(Error::Num)? as f64)
            }
            F::EoMonth => {
                let by = num::trunc(n(1)?).clamp(-1e6, 1e6) as i64;
                let to = dates::months_on(self.to_day(&v[0])?, by).ok_or(Error::Num)?;
                let d = dates::date(to).ok_or(Error::Num)?;
                let last = dates::number(d.year, d.month, dates::days_in(d.year, d.month));
                Val::Num(last as f64)
            }
            F::Days => Val::Num((self.to_day(&v[0])? - self.to_day(&v[1])?) as f64),
            F::DateDif => {
                let (a, b) = (self.to_day(&v[0])?, self.to_day(&v[1])?);
                if a > b {
                    return Err(Error::Num);
                }
                let (Some(x), Some(y)) = (dates::date(a), dates::date(b)) else {
                    return Err(Error::Num);
                };
                let early = i64::from(y.day < x.day);
                let months =
                    (y.year - x.year) * 12 + i64::from(y.month) - i64::from(x.month) - early;
                Val::Num(match s(2)?.to_uppercase().as_str() {
                    "D" => b - a,
                    "M" => months,
                    "Y" => months / 12,
                    "YM" => months % 12,
                    "MD" => b - dates::months_on(a, months).ok_or(Error::Num)?,
                    "YD" => {
                        // The 29th of February is the 1st of March in most years.
                        let y = (x.year + months / 12) as f64;
                        let day = dates::build(y, f64::from(x.month), f64::from(x.day));
                        b - day.ok_or(Error::Num)? as i64
                    }
                    _ => return Err(Error::Num),
                } as f64)
            }
            F::IsEven | F::IsOdd => {
                let odd = num::fmod(num::trunc(n(0)?), 2.0) != 0.0;
                Val::Bool(odd == (f == F::IsOdd))
            }
            F::Na => return Err(Error::NotThere),
            _ => return self.more_ones(f, v),
        })
    }

    /// A number by chance, from 0 up to 1.
    fn chance(&self) -> f64 {
        let mut s = self.scratch.seed.get();
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        self.scratch.seed.set(s);
        (s >> 11) as f64 / 9_007_199_254_740_992.0
    }

    /// Every number of `v`: in cells only numbers count, a value written in
    /// the formula must be one.
    fn numbers(&mut self, v: &[Val], mut f: impl FnMut(f64)) -> Res<()> {
        for v in v {
            match v {
                Val::Area(..) | Val::Grid(_) => {
                    let mut wrong = None;
                    self.each(v, |_, v| {
                        match v {
                            Val::Num(n) => f(n),
                            Val::Error(e) => wrong = Some(e),
                            _ => {}
                        }
                        wrong.is_some()
                    });
                    if let Some(e) = wrong {
                        return Err(e);
                    }
                }
                v => f(self.to_num(v)?),
            }
        }
        Ok(())
    }

    fn list(&mut self, v: &[Val]) -> Res<Vec<f64>> {
        let mut all = Vec::new();
        self.numbers(v, |n| all.push(n))?;
        Ok(all)
    }

    /// Functions of whole areas.
    fn areas(&mut self, f: F, v: &[Val]) -> Res<Val> {
        Ok(match f {
            F::Sum | F::Average | F::SumSq | F::Count => {
                let (mut s, mut n) = (Sum::default(), 0u64);
                if f == F::Count {
                    for v in v {
                        let own = !matches!(v, Val::Area(..) | Val::Grid(_));
                        let mut some = 0;
                        self.each(v, |_, x| {
                            some += u64::from(matches!(x, Val::Num(_)));
                            false
                        });
                        if own && !matches!(v, Val::Num(_)) && self.to_num(v).is_ok() {
                            some = 1;
                        }
                        n += some;
                    }
                    return Ok(Val::Num(n as f64));
                }
                self.numbers(v, |x| {
                    s.add(if f == F::SumSq { x * x } else { x });
                    n += 1;
                })?;
                if f == F::Average {
                    if n == 0 {
                        return Err(Error::Div0);
                    }
                    return Ok(number(s.total() / n as f64));
                }
                number(s.total())
            }
            F::Min | F::Max => {
                let mut best: Option<f64> = None;
                self.numbers(v, |x| {
                    let better = best.is_none_or(|b| if f == F::Min { x < b } else { x > b });
                    if better {
                        best = Some(x);
                    }
                })?;
                Val::Num(best.unwrap_or(0.0))
            }
            F::Product => {
                let (mut p, mut n) = (1.0, 0);
                self.numbers(v, |x| {
                    p *= x;
                    n += 1;
                })?;
                number(if n == 0 { 0.0 } else { p })
            }
            F::CountA => {
                let mut n = 0u64;
                for v in v {
                    self.each(v, |_, x| {
                        n += u64::from(!matches!(x, Val::Blank));
                        false
                    });
                }
                Val::Num(n as f64)
            }
            F::CountBlank => {
                let (rows, cols) = Self::size(&v[0]);
                let mut full = Vec::new();
                self.each(&v[0], |_, x| {
                    full.push(x);
                    false
                });
                let full = full.iter().filter(|x| !self.is_bare(x)).count() as u64;
                Val::Num((u64::from(rows) * u64::from(cols) - full) as f64)
            }
            F::CountIf | F::CountIfs => {
                if v.len() % 2 != 0 {
                    return Err(Error::Value);
                }
                let mut n = 0u64;
                self.meeting(v, |_, _| n += 1)?;
                Val::Num(n as f64)
            }
            F::SumIf | F::AverageIf => {
                // The numbers may be named by their first cell alone.
                let from = match v.get(2) {
                    None | Some(Val::Nothing) => v[0].clone(),
                    Some(Val::Area(s, a)) => {
                        let (rows, cols) = Self::size(&v[0]);
                        let last = at(
                            (a.r0 + rows - 1).min(crate::refs::ROWS - 1),
                            (a.c0 + cols - 1).min(crate::refs::COLS - 1),
                        );
                        Val::Area(*s, Area::new(a.first(), last))
                    }
                    Some(v) => v.clone(),
                };
                self.sum_meeting(&v[..2], &from, f == F::AverageIf)?
            }
            F::SumIfs | F::AverageIfs => {
                if v.len() % 2 != 1 || Self::size(&v[0]) != Self::size(&v[1]) {
                    return Err(Error::Value);
                }
                self.sum_meeting(&v[1..], &v[0], f == F::AverageIfs)?
            }
            F::SumProduct => {
                let size = Self::size(&v[0]);
                if v.iter().any(|x| Self::size(x) != size) {
                    return Err(Error::Value);
                }
                let v: Vec<Val> = v
                    .iter()
                    .map(|x| match x {
                        Val::Area(s, a) => Val::Area(*s, self.clip(*a)),
                        x => x.clone(),
                    })
                    .collect();
                let rows = v.iter().map(|x| Self::size(x).0).min().unwrap_or(0);
                let mut s = Sum::default();
                for p in Area::new(at(0, 0), at(rows - 1, size.1 - 1)).cells() {
                    let mut product = 1.0;
                    for x in &v {
                        product *= match self.pick(x, p) {
                            Val::Num(n) => n,
                            Val::Error(e) => return Err(e),
                            _ => 0.0,
                        };
                    }
                    s.add(product);
                }
                number(s.total())
            }
            F::Median | F::Large | F::Small | F::Mode => {
                let mut all = self.list(if f == F::Median || f == F::Mode {
                    v
                } else {
                    &v[..1]
                })?;
                all.sort_unstable_by(f64::total_cmp);
                let n = all.len();
                match f {
                    F::Median => {
                        if n == 0 {
                            return Err(Error::Num);
                        }
                        let up = all[n / 2];
                        Val::Num(if n % 2 == 1 {
                            up
                        } else {
                            (all[n / 2 - 1] + up) / 2.0
                        })
                    }
                    F::Mode => {
                        let (mut best, mut i) = ((1, 0.0), 0);
                        // The first in the list of those as frequent.
                        let order = self.list(v)?;
                        while i < n {
                            let k = all[i..].iter().take_while(|x| **x == all[i]).count();
                            let before = |a: f64, b: f64| {
                                order.iter().position(|x| *x == a)
                                    < order.iter().position(|x| *x == b)
                            };
                            if k > best.0 || k == best.0 && k > 1 && before(all[i], best.1) {
                                best = (k, all[i]);
                            }
                            i += k;
                        }
                        if best.0 < 2 {
                            return Err(Error::NotThere);
                        }
                        Val::Num(best.1)
                    }
                    _ => {
                        let k = self.first(&v[1]);
                        let k = num::ceil(self.to_num(&k)?);
                        if k < 1.0 || k > n as f64 {
                            return Err(Error::Num);
                        }
                        let k = k as usize;
                        Val::Num(if f == F::Small {
                            all[k - 1]
                        } else {
                            all[n - k]
                        })
                    }
                }
            }
            F::Rank => {
                let x = self.first(&v[0]);
                let x = self.to_num(&x)?;
                let up = match v.get(2) {
                    Some(u) => {
                        let u = self.first(u);
                        self.to_num(&u)? != 0.0
                    }
                    None => false,
                };
                let all = self.list(&v[1..2])?;
                if !all.contains(&x) {
                    return Err(Error::NotThere);
                }
                let ahead = all
                    .iter()
                    .filter(|o| if up { **o < x } else { **o > x })
                    .count();
                Val::Num(ahead as f64 + 1.0)
            }
            F::StDev | F::StDevP | F::Var | F::VarP => {
                let all = self.list(v)?;
                let less = usize::from(matches!(f, F::StDev | F::Var));
                if all.len() <= less {
                    return Err(Error::Div0);
                }
                let mut s = Sum::default();
                all.iter().for_each(|x| s.add(*x));
                let mean = s.total() / all.len() as f64;
                let mut s = Sum::default();
                all.iter().for_each(|x| s.add((x - mean) * (x - mean)));
                let var = s.total() / (all.len() - less) as f64;
                number(if matches!(f, F::StDev | F::StDevP) {
                    num::sqrt(var)
                } else {
                    var
                })
            }
            F::And | F::Or | F::Xor => {
                let (mut yes, mut all, mut wrong) = (0u64, 0u64, None);
                for v in v {
                    let own = !matches!(v, Val::Area(..) | Val::Grid(_));
                    if own {
                        yes += u64::from(self.to_bool(v)?);
                        all += 1;
                        continue;
                    }
                    self.each(v, |_, x| {
                        let b = match x {
                            Val::Bool(b) => b,
                            Val::Num(n) => n != 0.0,
                            Val::Error(e) => {
                                wrong = Some(e);
                                return true;
                            }
                            _ => return false,
                        };
                        yes += u64::from(b);
                        all += 1;
                        false
                    });
                }
                if let Some(e) = wrong {
                    return Err(e);
                }
                if all == 0 {
                    return Err(Error::Value);
                }
                Val::Bool(match f {
                    F::And => yes == all,
                    F::Or => yes > 0,
                    _ => yes % 2 == 1,
                })
            }
            F::Concat => {
                let mut out = String::new();
                self.joined(v, |s, _| out.push_str(s))?;
                text(out)
            }
            F::TextJoin => {
                let (between, skip) = (self.first(&v[0]), self.first(&v[1]));
                let (between, skip) = (self.to_text(&between)?, self.to_bool(&skip)?);
                let (mut out, mut first) = (String::new(), true);
                self.joined(&v[2..], |s, _| {
                    if skip && s.is_empty() {
                        return;
                    }
                    if !core::mem::take(&mut first) {
                        out.push_str(&between);
                    }
                    out.push_str(s);
                })?;
                text(out)
            }
            F::VLookup | F::HLookup => {
                let key = self.first(&v[0]);
                if let Val::Error(e) = key {
                    return Err(e);
                }
                let n = self.first(&v[2]);
                let n = self.to_int(&n)?;
                let near = match v.get(3) {
                    Some(x) => {
                        let x = self.first(x);
                        self.to_bool(&x)?
                    }
                    None => true,
                };
                let down = f == F::VLookup;
                let (rows, cols) = Self::size(&v[1]);
                if n < 1 {
                    return Err(Error::Value);
                }
                if n > i64::from(if down { cols } else { rows }) {
                    return Err(Error::Ref);
                }
                let line = self.part_of(
                    &v[1],
                    if down { None } else { Some(0) },
                    if down { Some(0) } else { None },
                );
                let i = self
                    .find(&key, &line, i32::from(near))
                    .ok_or(Error::NotThere)?;
                let n = n as u32 - 1;
                let got = self.pick(&v[1], if down { at(i, n) } else { at(n, i) });
                as_found(got)?
            }
            F::Match => {
                let key = self.first(&v[0]);
                if let Val::Error(e) = key {
                    return Err(e);
                }
                let how = match v.get(2) {
                    Some(x) => {
                        let x = self.first(x);
                        let n = self.to_num(&x)?;
                        i32::from(n > 0.0) - i32::from(n < 0.0)
                    }
                    None => 1,
                };
                let (rows, cols) = Self::size(&v[1]);
                if rows > 1 && cols > 1 {
                    return Err(Error::NotThere);
                }
                Val::Num(f64::from(self.find(&key, &v[1], how).ok_or(Error::NotThere)?) + 1.0)
            }
            F::Index => {
                let (rows, cols) = Self::size(&v[0]);
                let (r, c) = (self.first(&v[1]), v.get(2).map(|c| self.first(c)));
                let r = self.to_int(&r)?;
                let c = c.map_or(Ok(None), |c| self.to_int(&c).map(Some))?;
                // One number is a place along a row or a column.
                let (r, c) = match c {
                    Some(c) => (r, c),
                    None if rows == 1 => (1, r),
                    None => (r, i64::from(cols == 1)),
                };
                if r < 0 || c < 0 || r > i64::from(rows) || c > i64::from(cols) {
                    return Err(Error::Ref);
                }
                let line = |n: i64| (n > 0).then(|| n as u32 - 1);
                match (line(r), line(c)) {
                    (Some(r), Some(c)) => match &v[0] {
                        Val::Area(s, a) => Val::Area(*s, Area::one(at(a.r0 + r, a.c0 + c))),
                        v => self.pick(v, at(r, c)),
                    },
                    (r, c) => self.part_of(&v[0], r, c),
                }
            }
            F::Row | F::Column => {
                let a = match v.first() {
                    None => Area::one(self.here),
                    Some(Val::Area(_, a)) => *a,
                    Some(Val::Error(e)) => return Err(*e),
                    _ => return Err(Error::Value),
                };
                let (from, n) = if f == F::Row {
                    (a.r0, a.rows())
                } else {
                    (a.c0, a.cols())
                };
                if n == 1 {
                    return Ok(Val::Num(f64::from(from) + 1.0));
                }
                let n = n.min(self.book.last_row().max(from) - from + 1);
                let cells = (0..n)
                    .map(|i| Val::Num(f64::from(from + i) + 1.0))
                    .collect();
                let (rows, cols) = if f == F::Row { (n, 1) } else { (1, n) };
                Val::Grid(Rc::new(Grid { rows, cols, cells }))
            }
            F::Rows | F::Columns => {
                if let Val::Error(e) = v[0] {
                    return Err(e);
                }
                let (rows, cols) = Self::size(&v[0]);
                Val::Num(f64::from(if f == F::Rows { rows } else { cols }))
            }
            _ => return self.more_areas(f, v),
        })
    }

    /// The one value a function's argument should be.
    fn first(&mut self, v: &Val) -> Val {
        let v = v.clone();
        self.one(v)
    }

    /// One row or column of `v`.
    fn part_of(&mut self, v: &Val, row: Option<u32>, col: Option<u32>) -> Val {
        match v {
            Val::Area(s, a) => {
                let mut a = *a;
                if let Some(r) = row {
                    (a.r0, a.r1) = (a.r0 + r, a.r0 + r);
                }
                if let Some(c) = col {
                    (a.c0, a.c1) = (a.c0 + c, a.c0 + c);
                }
                Val::Area(*s, a)
            }
            Val::Grid(g) => {
                let is = |i: usize, want: Option<u32>| want.is_none_or(|w| w == i as u32);
                let w = g.cols as usize;
                let cells: Vec<Val> = g
                    .cells
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| is(i / w, row) && is(i % w, col))
                    .map(|(_, v)| v.clone())
                    .collect();
                Val::Grid(Rc::new(Grid {
                    rows: row.map_or(g.rows, |_| 1),
                    cols: col.map_or(g.cols, |_| 1),
                    cells,
                }))
            }
            v => v.clone(),
        }
    }

    /// The texts of all of `v`, row by row.
    fn joined(&mut self, v: &[Val], mut f: impl FnMut(&str, At)) -> Res<()> {
        let mut long = 0;
        for v in v {
            let v = match v {
                Val::Area(s, a) => Val::Area(*s, self.clip(*a)),
                v => v.clone(),
            };
            let (rows, cols) = Self::size(&v);
            for p in Area::new(at(0, 0), at(rows - 1, cols - 1)).cells() {
                let x = self.pick(&v, p);
                let s = self.to_text(&x)?;
                long += s.len();
                if long > LONGEST * 4 {
                    return Err(Error::Value);
                }
                f(&s, p);
            }
        }
        Ok(())
    }

    /// Where `key` is in a row or column. `how`: 0 the same, 1 the last not
    /// above it (they go up), -1 the last not below it (they go down).
    fn find(&mut self, key: &Val, line: &Val, how: i32) -> Option<u32> {
        let key = match key {
            Val::Blank | Val::Nothing => Val::Num(0.0),
            k => k.clone(),
        };
        // Text with * or ? stands for many.
        let pattern: Option<Vec<char>> = match &key {
            Val::Text(t) if how == 0 => self.with_str(t, |s| {
                s.contains(['*', '?', '~'])
                    .then(|| s.chars().flat_map(char::to_lowercase).collect())
            }),
            _ => None,
        };
        let kind = |v: &Val| match v {
            Val::Num(_) => 0,
            Val::Text(_) => 1,
            Val::Bool(_) => 2,
            _ => 3,
        };
        let book = self.book;
        let get = move |t: &Text| match t {
            Text::Kept(id) => Ok(book.texts.get(*id)),
            Text::New(s) => Err(s.clone()),
        };
        let with = move |t: &Text, f: &mut dyn FnMut(&str)| match get(t) {
            Ok(s) => f(s),
            Err(s) => f(&s),
        };
        let mut found = None;
        let k = kind(&key);
        self.each(line, |p, v| {
            let i = p.row.max(p.col);
            if kind(&v) != k {
                return false;
            }
            let o = match (&v, &key) {
                (Val::Num(a), Val::Num(b)) => order_num(*a, *b),
                (Val::Bool(a), Val::Bool(b)) => a.cmp(b),
                (Val::Text(a), Val::Text(b)) => {
                    let mut o = Ordering::Less;
                    with(a, &mut |a| {
                        o = match &pattern {
                            Some(p) => {
                                let t: Vec<char> = a.chars().flat_map(char::to_lowercase).collect();
                                if fits(p, &t) {
                                    Ordering::Equal
                                } else {
                                    Ordering::Less
                                }
                            }
                            None => {
                                let mut o = Ordering::Less;
                                with(b, &mut |b| {
                                    o = if how == 0 {
                                        if same_text(a, b) {
                                            Ordering::Equal
                                        } else {
                                            Ordering::Less
                                        }
                                    } else {
                                        order_text(a, b)
                                    };
                                });
                                o
                            }
                        };
                    });
                    o
                }
                _ => return false,
            };
            match (how, o) {
                (0, Ordering::Equal) => {
                    found = Some(i);
                    true
                }
                (0, _) => false,
                (1, Ordering::Greater) | (-1, Ordering::Less) => true,
                _ => {
                    found = Some(i);
                    false
                }
            }
        });
        found
    }

    fn is_bare(&self, v: &Val) -> bool {
        match v {
            Val::Blank | Val::Nothing => true,
            Val::Text(t) => self.with_str(t, str::is_empty),
            _ => false,
        }
    }

    fn rule(&self, v: &Val) -> Rule {
        match v {
            Val::Num(n) => Rule::Num(Op::Eq, *n),
            Val::Bool(b) => Rule::Bool(Op::Eq, *b),
            Val::Error(e) => Rule::Error(*e),
            Val::Text(t) => self.with_str(t, |s| {
                let ops = [
                    ("<>", Op::Ne),
                    ("<=", Op::Le),
                    (">=", Op::Ge),
                    ("<", Op::Lt),
                    (">", Op::Gt),
                    ("=", Op::Eq),
                ];
                let found = ops.iter().find_map(|(t, o)| Some((*o, s.strip_prefix(t)?)));
                let (op, rest) = found.unwrap_or((Op::Eq, s));
                if rest.is_empty() {
                    return match (found.is_some(), op) {
                        (false, _) => Rule::Bare,
                        (_, Op::Eq) => Rule::Empty,
                        (_, Op::Ne) => Rule::Full,
                        _ => Rule::Text(op, String::new()),
                    };
                }
                if let Some(n) = input::as_number(rest, self.book.year()) {
                    return Rule::Num(op, n);
                }
                match rest.to_uppercase().as_str() {
                    "TRUE" | "VRAI" => return Rule::Bool(op, true),
                    "FALSE" | "FAUX" => return Rule::Bool(op, false),
                    _ => {}
                }
                match Error::read(rest) {
                    Some(e) if op == Op::Eq => Rule::Error(e),
                    _ => Rule::Text(op, rest.to_lowercase()),
                }
            }),
            _ => Rule::Num(Op::Eq, 0.0),
        }
    }

    fn meets(&self, r: &Rule, v: &Val) -> bool {
        let is = |op: Op, o: Ordering| match op {
            Op::Eq => o == Ordering::Equal,
            Op::Ne => o != Ordering::Equal,
            Op::Lt => o == Ordering::Less,
            Op::Le => o != Ordering::Greater,
            Op::Gt => o == Ordering::Greater,
            _ => o != Ordering::Less,
        };
        match (r, v) {
            (Rule::Empty, v) => matches!(v, Val::Blank),
            (Rule::Bare, v) => self.is_bare(v),
            (Rule::Full, v) => !matches!(v, Val::Blank),
            (Rule::Num(op, n), Val::Num(v)) => is(*op, order_num(*v, *n)),
            // A number kept as text is counted with its like.
            (Rule::Num(Op::Eq, n), Val::Text(t)) => {
                self.with_str(t, |s| input::number(s).is_some_and(|v| num::same(v.0, *n)))
            }
            (Rule::Bool(op, b), Val::Bool(v)) => is(*op, v.cmp(b)),
            (Rule::Error(e), Val::Error(v)) => e == v,
            (Rule::Text(op, p), Val::Text(t)) => self.with_str(t, |s| match op {
                Op::Eq | Op::Ne => {
                    let fit = if p.contains(['*', '?', '~']) {
                        let t: Vec<char> = s.chars().flat_map(char::to_lowercase).collect();
                        fits(&p.chars().collect::<Vec<_>>(), &t)
                    } else {
                        same_text(s, p)
                    };
                    fit == (*op == Op::Eq)
                }
                op => is(*op, order_text(s, p)),
            }),
            // What is of another kind is not the same.
            (Rule::Num(Op::Ne, _) | Rule::Bool(Op::Ne, _) | Rule::Text(Op::Ne, _), _) => true,
            _ => false,
        }
    }

    /// Every place where the areas of `v` (area, rule, area, rule…) all
    /// meet their rules, with the first area's value there.
    fn meeting(&mut self, v: &[Val], mut f: impl FnMut(At, &Val)) -> Res<()> {
        let size = Self::size(&v[0]);
        let mut pairs = Vec::new();
        for p in v.chunks(2) {
            if Self::size(&p[0]) != size {
                return Err(Error::Value);
            }
            let r = self.first(&p[1]);
            pairs.push((p[0].clone(), self.rule(&r)));
        }
        let mut hits = Vec::new();
        // Empty cells are not walked through: begin with a rule they do not
        // meet.
        let full = |r: &Rule| {
            !matches!(
                r,
                Rule::Empty
                    | Rule::Bare
                    | Rule::Num(Op::Ne, _)
                    | Rule::Bool(Op::Ne, _)
                    | Rule::Text(Op::Ne, _)
            )
        };
        if let Some(i) = pairs.iter().position(|p| full(&p.1)) {
            let area = pairs[i].0.clone();
            let mut all = Vec::new();
            self.each(&area, |p, v| {
                all.push((p, v));
                false
            });
            for (p, v) in all {
                if self.meets(&pairs[i].1, &v) {
                    hits.push(p);
                }
            }
            pairs.swap_remove(i);
        } else {
            let end = match &v[0] {
                Val::Area(_, a) => {
                    let c = self.clip(*a);
                    // Every row below the last used is empty in all areas.
                    let below = u64::from(a.rows() - c.rows()) * u64::from(a.cols());
                    let empty = pairs.iter().all(|p| self.meets(&p.1, &Val::Blank));
                    if empty && below > 0 {
                        for p in Area::new(at(c.rows(), 0), at(a.rows() - 1, a.cols() - 1)).cells()
                        {
                            f(p, &Val::Blank);
                        }
                    }
                    c.rows()
                }
                _ => size.0,
            };
            hits.extend(Area::new(at(0, 0), at(end - 1, size.1 - 1)).cells());
        }
        for p in hits {
            let mut ok = true;
            for (area, rule) in &pairs {
                let v = self.pick(area, p);
                ok = ok && self.meets(rule, &v);
            }
            if ok {
                f(p, &Val::Blank);
            }
        }
        Ok(())
    }

    fn sum_meeting(&mut self, rules: &[Val], from: &Val, average: bool) -> Res<Val> {
        let mut places = Vec::new();
        let last = self.book.last_row();
        let first = match from {
            Val::Area(_, a) => a.r0,
            _ => 0,
        };
        self.meeting(rules, |p, _| {
            if first + p.row <= last {
                places.push(p);
            }
        })?;
        let (mut s, mut n) = (Sum::default(), 0u64);
        for p in places {
            match self.pick(from, p) {
                Val::Num(x) => {
                    s.add(x);
                    n += 1;
                }
                Val::Error(e) if !matches!(from, Val::Area(_, a) if p.row >= a.rows() || p.col >= a.cols()) =>
                {
                    return Err(e);
                }
                _ => {}
            }
        }
        if average && n == 0 {
            return Err(Error::Div0);
        }
        Ok(number(if average {
            s.total() / n as f64
        } else {
            s.total()
        }))
    }
}

const FILE: format::Local = format::Local {
    point: '.',
    group: ',',
    tongue: dates::Tongue::English,
};

/// What a lookup found: an empty cell stays one, and shows as 0.
fn as_found(v: Val) -> Res<Val> {
    match v {
        Val::Error(e) => Err(e),
        v => Ok(v),
    }
}

fn val(v: Value) -> Val {
    match v {
        Value::Empty => Val::Blank,
        Value::Num(n) => Val::Num(n),
        Value::Bool(b) => Val::Bool(b),
        Value::Text(t) => Val::Text(Text::Kept(t)),
        Value::Error(e) => Val::Error(e),
    }
}

fn order_num(a: f64, b: f64) -> Ordering {
    if num::same(a, b) {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

/// Does `t` fit the pattern: `*` any letters, `?` any one, `~` before a
/// letter means that letter? Letters are compared large or small.
fn fits(p: &[char], t: &[char]) -> bool {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let (mut i, mut j) = (0, 0);
    let mut back: Option<(usize, usize)> = None; // after the last *, and where it ended
    while j < t.len() {
        let (is, long) = match p.get(i) {
            Some('*') => {
                back = Some((i + 1, j));
                i += 1;
                continue;
            }
            Some('?') => (true, 1),
            Some('~') if matches!(p.get(i + 1), Some('*' | '?' | '~')) => (p[i + 1] == t[j], 2),
            Some(c) => (low(*c) == low(t[j]), 1),
            None => (false, 1),
        };
        if is {
            i += long;
            j += 1;
        } else if let Some((after, end)) = back {
            back = Some((after, end + 1));
            (i, j) = (after, end + 1);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// A sum that keeps the digits a plain one loses.
#[derive(Default)]
struct Sum {
    s: f64,
    lost: f64,
    /// The largest it held, to know what is left of nothing.
    most: f64,
}

impl Sum {
    fn add(&mut self, v: f64) {
        let t = self.s + v;
        self.lost += if self.s.abs() >= v.abs() {
            (self.s - t) + v
        } else {
            (v - t) + self.s
        };
        self.s = t;
        self.most = self.most.max(t.abs());
    }

    fn total(&self) -> f64 {
        let t = if self.lost.is_finite() {
            self.s + self.lost
        } else {
            self.s
        };
        if t.abs() < self.most * 1e-16 { 0.0 } else { t }
    }
}
