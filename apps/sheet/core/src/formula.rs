// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Formulas: read from what a person types or a file has, kept as a list of
//! parts, and written again.
//!
//! The parts stand in the order they are worked out: what a part works on
//! comes before it. Places are kept as they are seen from the cell (three
//! rows up), so a formula filled down a column is one formula, kept once.

use crate::funcs::{self, F};
use crate::refs::{self, Area, At, COLS, ROWS, at};
use crate::sheet::Error;
use crate::store::{Index, Texts, mix};
use crate::table;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// How deep brackets, functions and signs may stand in each other.
pub const DEEPEST: u32 = 64;
/// The most letters in one formula.
pub const LONGEST: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Join,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    fn text(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Pow => "^",
            Op::Join => "&",
            Op::Eq => "=",
            Op::Ne => "<>",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
        }
    }

    /// How tightly it binds.
    fn binds(self) -> u8 {
        match self {
            Op::Pow => 5,
            Op::Mul | Op::Div => 4,
            Op::Add | Op::Sub => 3,
            Op::Join => 2,
            _ => 1,
        }
    }
}

/// A place in a formula: from the cell it is in, or fixed (`$`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ref {
    /// The sheet's number; 0: the formula's own.
    pub sheet: u16,
    pub row: i32,
    pub col: i16,
    pub fixed_row: bool,
    pub fixed_col: bool,
}

impl Ref {
    pub fn to(sheet: u16, here: At, to: At, fixed_row: bool, fixed_col: bool) -> Ref {
        let away = |to: u32, here: u32, fixed: bool| {
            if fixed {
                to as i32
            } else {
                to as i32 - here as i32
            }
        };
        Ref {
            sheet,
            row: away(to.row, here.row, fixed_row),
            col: away(to.col, here.col, fixed_col) as i16,
            fixed_row,
            fixed_col,
        }
    }

    /// The cell it means in a formula at `here`; none beyond the edge.
    pub fn at(&self, here: At) -> Option<At> {
        let row = self.row + if self.fixed_row { 0 } else { here.row as i32 };
        let col = i32::from(self.col) + if self.fixed_col { 0 } else { here.col as i32 };
        let there = (0..ROWS as i32).contains(&row) && (0..COLS as i32).contains(&col);
        there.then(|| at(row as u32, col as u32))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Node {
    Num(f64),
    /// By its number in the book's texts.
    Text(u32),
    Bool(bool),
    Error(Error),
    /// A value left out: `IF(A1;;2)`.
    Nothing,
    Ref(Ref),
    Area(Ref, Ref),
    /// A name given to cells.
    Name(u32),
    Neg,
    Plus,
    Percent,
    Paren,
    Op(Op),
    Call(F, u8),
    /// A function this program has not.
    Unknown(u32, u8),
    /// A formula of a file that could not be read: its text.
    Raw(u32),
    /// The cells before it are told so: `Sales[Amount]`.
    Told(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub node: Node,
    /// How many parts it is with all it works on, which stand before it.
    pub len: u16,
}

/// How numbers and lists are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    /// Between a number's whole part and the rest.
    pub point: char,
    /// Between a function's values.
    pub sep: char,
    /// French names of functions are shown.
    pub french: bool,
    /// Newer functions have the mark they have in files.
    pub marks: bool,
}

impl Way {
    /// As in files.
    pub const FILE: Way = Way {
        point: '.',
        sep: ',',
        french: false,
        marks: true,
    };
    /// As people here write.
    pub const HERE: Way = Way {
        point: ',',
        sep: ';',
        french: false,
        marks: false,
    };
}

// ---- its words

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Word {
    Num(f64),
    Text,
    /// A name, `TRUE`, or a function when a bracket follows.
    Name,
    /// Cells, perhaps of another sheet (its name ends at that byte, before
    /// the `!`).
    Cells(Option<usize>, Side, Option<Side>),
    Op(Op),
    Percent,
    Open,
    Close,
    Sep,
    Error(Error),
    /// Cells by the names of a table: `Sales[Amount]`.
    Table,
    Bad,
}

/// One end of an area as written: `$B4`, `B` or `4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub row: Option<(u32, bool)>,
    pub col: Option<(u32, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub from: usize,
    pub to: usize,
    pub word: Word,
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.' || matches!(c as u32, 0x64b..=0x65f | 0x670)
}

/// `$B$4`, `B` or `4` at the start of `s`, and its length.
fn side(s: &str) -> Option<(Side, usize)> {
    let b = s.as_bytes();
    let fixed = |i: usize| b.get(i) == Some(&b'$');
    let mut i = usize::from(fixed(0));
    let mut out = Side {
        row: None,
        col: None,
    };
    if let Some((c, n)) = refs::read_col(&b[i..]) {
        out.col = Some((c, fixed(0)));
        i += n;
        let f = fixed(i);
        if let Some((r, n)) = refs::read_row(&b[(i + usize::from(f)).min(b.len())..]) {
            out.row = Some((r, f));
            i += n + usize::from(f);
        } else if f {
            return None;
        }
    } else {
        let (r, n) = refs::read_row(&b[i..])?;
        out.row = Some((r, fixed(0)));
        i += n;
    }
    // Not the start of something longer.
    (!s[i..].starts_with(|c| in_name(c) || c == '$')).then_some((out, i))
}

/// The words of a formula (without its `=`), whatever is wrong with it.
pub fn words(s: &str, way: Way) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        let from = i;
        let rest = &s[i..];
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let mut one = |n: usize, w: Word| {
            i = from + n;
            out.push(Token {
                from,
                to: i,
                word: w,
            });
        };
        // Cells first: `2:5` starts as a number does, `B4` as a name.
        let sheet = sheet_of(rest);
        let past = sheet.map_or(0, |n| n + 1);
        if let Some((a, n)) = side(&rest[past..]) {
            let mut end = past + n;
            let mut b = None;
            if rest[end..].starts_with(':')
                && let Some((side, n)) = side(&rest[end + 1..])
                && side.row.is_some() == a.row.is_some()
                && side.col.is_some() == a.col.is_some()
            {
                b = Some(side);
                end += 1 + n;
            }
            let whole = a.row.is_some() && a.col.is_some();
            let call = rest[end..].starts_with('(');
            if (whole || b.is_some()) && !(call && b.is_none()) {
                one(end, Word::Cells(sheet.map(|n| from + n), a, b));
                continue;
            }
        }
        if past > 0 {
            // `Sheet1!name`, or a place that is no more.
            let gone = rest[past..].starts_with("#REF!");
            let n = if gone { past + 5 } else { past };
            one(
                n,
                if gone {
                    Word::Error(Error::Ref)
                } else {
                    Word::Bad
                },
            );
            continue;
        }
        match c {
            '0'..='9' | '٠'..='٩' | '.' | ',' | '،' | '٫'
                if c.is_numeric()
                    || (c == '.' || c == way.point || matches!(c, '،' | '٫'))
                        && c != way.sep
                        && rest[c.len_utf8()..].starts_with(|c: char| c.is_numeric()) =>
            {
                let (n, v) = number(rest, way);
                one(n, v.map_or(Word::Bad, Word::Num));
            }
            '"' => {
                // A quote in the text is written twice.
                let mut n = 1;
                let closed = loop {
                    match rest[n..].find('"') {
                        None => break false,
                        Some(k) if rest[n + k + 1..].starts_with('"') => n += k + 2,
                        Some(k) => {
                            n += k + 1;
                            break true;
                        }
                    }
                };
                if closed {
                    one(n, Word::Text);
                } else {
                    one(rest.len(), Word::Bad);
                }
            }
            '#' => {
                let found = Error::ALL.iter().find(|e| {
                    rest.len() >= e.text().len()
                        && rest.is_char_boundary(e.text().len())
                        && rest[..e.text().len()].eq_ignore_ascii_case(e.text())
                });
                match found {
                    Some(e) => one(e.text().len(), Word::Error(*e)),
                    None => one(1, Word::Bad),
                }
            }
            _ if c == way.sep || matches!(c, ';' | '؛') => one(c.len_utf8(), Word::Sep),
            '(' => one(1, Word::Open),
            ')' => one(1, Word::Close),
            '%' | '٪' => one(c.len_utf8(), Word::Percent),
            '+' => one(1, Word::Op(Op::Add)),
            '-' | '−' => one(c.len_utf8(), Word::Op(Op::Sub)),
            '*' | '×' => one(c.len_utf8(), Word::Op(Op::Mul)),
            '/' | '÷' => one(c.len_utf8(), Word::Op(Op::Div)),
            '^' => one(1, Word::Op(Op::Pow)),
            '&' => one(1, Word::Op(Op::Join)),
            '=' => one(1, Word::Op(Op::Eq)),
            '<' if rest.starts_with("<>") => one(2, Word::Op(Op::Ne)),
            '<' if rest.starts_with("<=") => one(2, Word::Op(Op::Le)),
            '<' => one(1, Word::Op(Op::Lt)),
            '>' if rest.starts_with(">=") => one(2, Word::Op(Op::Ge)),
            '>' => one(1, Word::Op(Op::Gt)),
            _ if c.is_alphabetic() || c == '_' => {
                let n = rest.find(|c| !in_name(c)).unwrap_or(rest.len());
                match table::closing(&rest[n..]) {
                    Some(k) => one(n + k + 1, Word::Table),
                    None => one(n, Word::Name),
                }
            }
            _ => one(c.len_utf8(), Word::Bad),
        }
    }
    out
}

/// The length of a sheet's name at the start of `s`, if a `!` follows it.
fn sheet_of(s: &str) -> Option<usize> {
    let n = if s.starts_with('\'') {
        let mut n = 1;
        loop {
            let k = s[n..].find('\'')?;
            n += k + 1;
            if !s[n..].starts_with('\'') {
                break n;
            }
            n += 1;
        }
    } else {
        s.find(|c| !in_name(c))?
    };
    (n > 0 && s[n..].starts_with('!')).then_some(n)
}

/// A number at the start of `s`: its length and value.
fn number(s: &str, way: Way) -> (usize, Option<f64>) {
    let (mut plain, mut n, mut point, mut power) = (String::new(), 0, false, false);
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        let is_point = (c == way.point || matches!(c, '.' | '،' | '٫')) && c != way.sep;
        if let Some(d) = digit(c) {
            plain.push(d);
        } else if is_point && !point && !power {
            plain.push('.');
            point = true;
        } else if matches!(c, 'e' | 'E')
            && !power
            && let Some(&next) = chars.peek()
            && (next.is_ascii_digit()
                || matches!(next, '+' | '-')
                    && s[n + 2..].starts_with(|c: char| c.is_ascii_digit()))
        {
            power = true;
            plain.push('e');
            plain.push(next);
            chars.next();
            n += 1;
        } else {
            break;
        }
        n += c.len_utf8();
    }
    let v = plain.parse::<f64>().ok().filter(|v| v.is_finite());
    (n, v)
}

/// A digit as it is written here or in the East.
pub fn digit(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some(c),
        '٠'..='٩' => char::from_digit(c as u32 - '٠' as u32, 10),
        '۰'..='۹' => char::from_digit(c as u32 - '۰' as u32, 10),
        _ => None,
    }
}

// ---- reading

/// Why a formula could not be read, and at which byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// Something is missing here, or does not belong.
    Here(usize),
    /// A text or a bracket is not closed.
    Open(usize),
    Sheet(usize, String),
    /// The function takes from so many to so many values.
    Count(usize, F),
    TooLong,
    TooDeep,
}

/// What a formula's names mean.
pub trait Names {
    /// The number of the sheet called so.
    fn sheet(&self, name: &str) -> Option<u16>;
    fn sheet_name(&self, id: u16) -> Option<&str>;
    /// The cells a table's name and brackets stand for in the cell `here`.
    fn table(&self, _text: &str, _here: At) -> Option<(Ref, Ref)> {
        None
    }
}

struct Reader<'a> {
    s: &'a str,
    here: At,
    words: Vec<Token>,
    n: usize,
    items: Vec<Item>,
    names: &'a dyn Names,
    texts: &'a mut Texts,
}

/// Read `s` (without its `=`) as a formula of the cell `here`.
pub fn read(
    s: &str,
    here: At,
    way: Way,
    names: &dyn Names,
    texts: &mut Texts,
) -> Result<Vec<Item>, Wrong> {
    if s.len() > LONGEST * 4 || s.chars().count() > LONGEST {
        return Err(Wrong::TooLong);
    }
    let words = words(s, way);
    if let Some(t) = words.iter().find(|t| t.word == Word::Bad) {
        let text = s[t.from..].starts_with('"');
        return Err(if text {
            Wrong::Open(t.from)
        } else {
            Wrong::Here(t.from)
        });
    }
    let mut r = Reader {
        s,
        here,
        words,
        n: 0,
        items: Vec::new(),
        names,
        texts,
    };
    r.some(1, 0)?;
    if r.n < r.words.len() {
        return Err(Wrong::Here(r.words[r.n].from));
    }
    if r.items.len() > usize::from(u16::MAX) {
        return Err(Wrong::TooLong);
    }
    Ok(r.items)
}

impl Reader<'_> {
    fn peek(&self) -> Option<Word> {
        self.words.get(self.n).map(|t| t.word)
    }

    /// Add a part that works on everything since `from`.
    fn put(&mut self, node: Node, from: usize) {
        let len = (self.items.len() - from + 1).min(usize::from(u16::MAX)) as u16;
        self.items.push(Item { node, len });
    }

    /// Values joined by operators that bind at least so tightly.
    fn some(&mut self, tight: u8, deep: u32) -> Result<(), Wrong> {
        let from = self.items.len();
        self.signed(deep)?;
        while let Some(Word::Op(op)) = self.peek() {
            if op.binds() < tight {
                break;
            }
            self.n += 1;
            self.some(op.binds() + 1, deep)?;
            self.put(Node::Op(op), from);
        }
        Ok(())
    }

    /// A sign binds more tightly than a power: -2^2 is 4.
    fn signed(&mut self, deep: u32) -> Result<(), Wrong> {
        if deep > DEEPEST {
            return Err(Wrong::TooDeep);
        }
        let from = self.items.len();
        let node = match self.peek() {
            Some(Word::Op(Op::Sub)) => Node::Neg,
            Some(Word::Op(Op::Add)) => Node::Plus,
            _ => {
                self.one(deep)?;
                let mut n = 0;
                while self.peek() == Some(Word::Percent) {
                    self.n += 1;
                    n += 1;
                    if n + deep > DEEPEST {
                        return Err(Wrong::TooDeep);
                    }
                    self.put(Node::Percent, from);
                }
                return Ok(());
            }
        };
        self.n += 1;
        self.signed(deep + 1)?;
        self.put(node, from);
        Ok(())
    }

    fn one(&mut self, deep: u32) -> Result<(), Wrong> {
        let from = self.items.len();
        let Some(&t) = self.words.get(self.n) else {
            return Err(Wrong::Here(self.s.len()));
        };
        self.n += 1;
        let text = &self.s[t.from..t.to];
        let node = match t.word {
            Word::Num(v) => Node::Num(v),
            Word::Error(e) => Node::Error(e),
            Word::Text => {
                let inner = text[1..text.len() - 1].replace("\"\"", "\"");
                Node::Text(self.texts.add(&inner))
            }
            Word::Cells(sheet, a, b) => self.cells(t.from, sheet, a, b)?,
            Word::Table => {
                let cells = self.names.table(text, self.here);
                let (a, b) = cells.ok_or(Wrong::Here(t.from))?;
                self.put(
                    if a == b {
                        Node::Ref(a)
                    } else {
                        Node::Area(a, b)
                    },
                    from,
                );
                Node::Told(self.texts.add(text))
            }
            Word::Open => {
                self.some(1, deep + 1)?;
                self.close(t.from)?;
                Node::Paren
            }
            Word::Name if self.peek() == Some(Word::Open) => {
                self.n += 1;
                let n = self.values(t.from, deep)?;
                self.call(text, n, t.from)?
            }
            Word::Name => match text.to_ascii_uppercase().as_str() {
                "TRUE" | "VRAI" => Node::Bool(true),
                "FALSE" | "FAUX" => Node::Bool(false),
                _ => Node::Name(self.texts.add(text)),
            },
            _ => return Err(Wrong::Here(t.from)),
        };
        self.put(node, from);
        Ok(())
    }

    /// The bracket opened at `open` is closed; at the end of the formula it
    /// may be left out.
    fn close(&mut self, open: usize) -> Result<(), Wrong> {
        match self.peek() {
            Some(Word::Close) => self.n += 1,
            None => {}
            _ => return Err(Wrong::Open(open)),
        }
        Ok(())
    }

    /// A function's values, after its bracket; how many.
    fn values(&mut self, open: usize, deep: u32) -> Result<usize, Wrong> {
        if self.peek() == Some(Word::Close) {
            self.n += 1;
            return Ok(0);
        }
        let mut n = 0;
        loop {
            n += 1;
            match self.peek() {
                Some(Word::Sep | Word::Close) | None => {
                    let from = self.items.len();
                    self.put(Node::Nothing, from);
                }
                _ => self.some(1, deep + 1)?,
            }
            if self.peek() == Some(Word::Sep) {
                self.n += 1;
                continue;
            }
            self.close(open)?;
            return Ok(n);
        }
    }

    fn call(&mut self, name: &str, n: usize, from: usize) -> Result<Node, Wrong> {
        let count = u8::try_from(n).map_err(|_| Wrong::TooLong)?;
        let Some(f) = funcs::find(bare(name)) else {
            // With its mark: it goes back to the file as it came.
            let marks = name.len() - bare(name).len();
            let name = [&name[..marks], &name[marks..].to_uppercase()].concat();
            return Ok(Node::Unknown(self.texts.add(&name), count));
        };
        if n < usize::from(f.least) || n > usize::from(f.most) {
            return Err(Wrong::Count(from, f.id));
        }
        Ok(Node::Call(f.id, count))
    }

    fn cells(
        &mut self,
        from: usize,
        sheet: Option<usize>,
        a: Side,
        b: Option<Side>,
    ) -> Result<Node, Wrong> {
        let id = match sheet {
            None => 0,
            Some(end) => {
                let name = &self.s[from..end];
                let name = match name.strip_prefix('\'') {
                    Some(n) => n[..n.len() - 1].replace("''", "'"),
                    None => name.into(),
                };
                match self.names.sheet(&name) {
                    Some(id) => id,
                    None => return Err(Wrong::Sheet(from, name)),
                }
            }
        };
        let make = |s: Side, other: (u32, u32)| {
            let (row, fr) = s.row.unwrap_or((other.0, true));
            let (col, fc) = s.col.unwrap_or((other.1, true));
            Ref::to(id, self.here, at(row, col), fr, fc)
        };
        Ok(match b {
            None => Node::Ref(make(a, (0, 0))),
            Some(b) => {
                // The corners in order: `B9:A1` is `A1:B9`.
                let (mut a, mut b) = (a, b);
                if a.row.map(|r| r.0) > b.row.map(|r| r.0) {
                    core::mem::swap(&mut a.row, &mut b.row);
                }
                if a.col.map(|c| c.0) > b.col.map(|c| c.0) {
                    core::mem::swap(&mut a.col, &mut b.col);
                }
                Node::Area(make(a, (0, 0)), make(b, (ROWS - 1, COLS - 1)))
            }
        })
    }
}

// ---- walking through

/// The parts that part `i` works on, first to last.
pub fn kids(items: &[Item], i: usize) -> Vec<usize> {
    let first = i + 1 - usize::from(items[i].len);
    let mut v = Vec::new();
    let mut end = i;
    while end > first {
        v.push(end - 1);
        end -= usize::from(items[end - 1].len);
    }
    v.reverse();
    v
}

/// The cells an area of a formula at `here` means.
pub fn area_at(a: &Ref, b: &Ref, here: At) -> Option<Area> {
    Some(Area::new(a.at(here)?, b.at(here)?))
}

// ---- writing

/// Does a sheet's name need quotes in a formula?
fn needs_quotes(name: &str) -> bool {
    let first = name
        .chars()
        .next()
        .is_none_or(|c| c.is_numeric() || c == '.');
    first
        || !name.chars().all(in_name)
        || side(name).is_some()
        || ["TRUE", "FALSE", "VRAI", "FAUX", "R", "C", "RC"]
            .iter()
            .any(|w| name.eq_ignore_ascii_case(w))
}

pub fn write_sheet(out: &mut String, name: &str) {
    if needs_quotes(name) {
        out.push('\'');
        out.push_str(&name.replace('\'', "''"));
        out.push('\'');
    } else {
        out.push_str(name);
    }
    out.push('!');
}

/// A number as a formula has it.
pub fn write_num(out: &mut String, v: f64, way: Way) {
    let from = out.len();
    let a = v.abs();
    let _ = if v != 0.0 && !(1e-9..1e21).contains(&a) {
        write!(out, "{v:E}")
    } else {
        write!(out, "{v}")
    };
    if way.point != '.'
        && let Some(i) = out[from..].find('.')
    {
        let mut b = [0; 4];
        out.replace_range(from + i..from + i + 1, way.point.encode_utf8(&mut b));
    }
}

fn write_ref(out: &mut String, r: &Ref, p: At, row: bool, col: bool) {
    if col {
        if r.fixed_col {
            out.push('$');
        }
        refs::col_name(out, p.col);
    }
    if row {
        if r.fixed_row {
            out.push('$');
        }
        let _ = write!(out, "{}", p.row + 1);
    }
}

/// A function's name without the marks newer ones have in files.
fn bare(name: &str) -> &str {
    let name = name.strip_prefix("_xlfn.").unwrap_or(name);
    name.strip_prefix("_xlws.").unwrap_or(name)
}

/// The formula of the cell `here`, without its `=`.
pub fn write(items: &[Item], here: At, way: Way, names: &dyn Names, texts: &Texts) -> String {
    let mut out = String::new();
    // What is still to be written, the next last.
    enum Do {
        Part(usize),
        Text(&'static str),
        Sep,
    }
    let mut todo = alloc::vec![Do::Part(items.len().wrapping_sub(1))];
    if items.is_empty() {
        return out;
    }
    while let Some(d) = todo.pop() {
        let i = match d {
            Do::Text(t) => {
                out.push_str(t);
                continue;
            }
            Do::Sep => {
                out.push(way.sep);
                continue;
            }
            Do::Part(i) => i,
        };
        let sheet = |out: &mut String, id: u16| {
            if id != 0 {
                match names.sheet_name(id) {
                    Some(n) => write_sheet(out, n),
                    None => return false,
                }
            }
            true
        };
        let call = |out: &mut String, name: &str, todo: &mut Vec<Do>| {
            out.push_str(name);
            out.push('(');
            todo.push(Do::Text(")"));
            for (n, k) in kids(items, i).into_iter().enumerate().rev() {
                todo.push(Do::Part(k));
                if n > 0 {
                    todo.push(Do::Sep);
                }
            }
        };
        match items[i].node {
            Node::Num(v) => write_num(&mut out, v, way),
            Node::Text(t) => {
                out.push('"');
                out.push_str(&texts.get(t).replace('"', "\"\""));
                out.push('"');
            }
            Node::Bool(b) => out.push_str(match (b, way.french) {
                (true, false) => "TRUE",
                (true, true) => "VRAI",
                (false, false) => "FALSE",
                (false, true) => "FAUX",
            }),
            Node::Error(e) => out.push_str(e.text()),
            Node::Nothing => {}
            Node::Ref(r) => match r.at(here) {
                Some(p) if sheet(&mut out, r.sheet) => write_ref(&mut out, &r, p, true, true),
                _ => out.push_str("#REF!"),
            },
            Node::Area(a, b) => match (a.at(here), b.at(here)) {
                (Some(p), Some(q)) if sheet(&mut out, a.sheet) => {
                    // `B:D` and `2:5` are kept as from edge to edge.
                    let cols = a.fixed_row && b.fixed_row && p.row == 0 && q.row == ROWS - 1;
                    let rows = a.fixed_col && b.fixed_col && p.col == 0 && q.col == COLS - 1;
                    let rows = rows && !cols;
                    write_ref(&mut out, &a, p, !cols, !rows);
                    out.push(':');
                    write_ref(&mut out, &b, q, !cols, !rows);
                }
                _ => out.push_str("#REF!"),
            },
            Node::Name(t) => out.push_str(texts.get(t)),
            Node::Raw(t) => out.push_str(texts.get(t)),
            Node::Told(t) => {
                // Only while it is still true.
                let now = names.table(texts.get(t), here);
                let true_now = match items[i - 1].node {
                    Node::Ref(a) => now == Some((a, a)),
                    Node::Area(a, b) => now == Some((a, b)),
                    _ => false,
                };
                if true_now {
                    out.push_str(texts.get(t));
                } else {
                    todo.push(Do::Part(i - 1));
                }
            }
            Node::Neg | Node::Plus => {
                out.push(if items[i].node == Node::Neg { '-' } else { '+' });
                todo.push(Do::Part(i - 1));
            }
            Node::Percent => {
                todo.push(Do::Text("%"));
                todo.push(Do::Part(i - 1));
            }
            Node::Paren => {
                out.push('(');
                todo.push(Do::Text(")"));
                todo.push(Do::Part(i - 1));
            }
            Node::Op(op) => {
                let right = i - 1;
                todo.push(Do::Part(right));
                todo.push(Do::Text(op.text()));
                todo.push(Do::Part(right - usize::from(items[right].len)));
            }
            Node::Call(f, _) => {
                let f = f.info();
                if way.marks && f.newer {
                    out.push_str("_xlfn.");
                }
                call(&mut out, if way.french { f.fr } else { f.en }, &mut todo);
            }
            // One formula for many cells: seen in curly brackets.
            Node::Unknown(t, _) if texts.get(t).starts_with('{') => {
                out.push('{');
                todo.push(Do::Text("}"));
                todo.push(Do::Part(kids(items, i)[0]));
            }
            Node::Unknown(t, _) => {
                let name = texts.get(t);
                call(
                    &mut out,
                    if way.marks { name } else { bare(name) },
                    &mut todo,
                );
            }
        }
    }
    out
}

// ---- keeping them

#[derive(Clone, Copy, Default)]
struct Kept {
    from: u32,
    len: u16,
    restless: bool,
    hash: u64,
}

/// The formulas of the book, each once, by numbers from 1.
#[derive(Default)]
pub struct Formulas {
    items: Vec<Item>,
    all: Vec<Kept>,
    free: Vec<u32>,
    index: Index,
    full: usize,
}

const FULL: usize = 1 << 16;

fn hash(items: &[Item]) -> u64 {
    let r = |r: &Ref| {
        u64::from(r.row as u32) << 32
            | u64::from(r.col as u16) << 16
            | u64::from(r.sheet) << 2
            | u64::from(r.fixed_row) << 1
            | u64::from(r.fixed_col)
    };
    items.iter().fold(items.len() as u64, |h, i| {
        let (k, v) = match &i.node {
            Node::Num(v) => (1, v.to_bits()),
            Node::Text(t) => (2, u64::from(*t)),
            Node::Bool(b) => (3, u64::from(*b)),
            Node::Error(e) => (4, *e as u64),
            Node::Nothing => (5, 0),
            Node::Ref(a) => (6, r(a)),
            Node::Area(a, b) => (7, mix(r(a), r(b))),
            Node::Name(t) => (8, u64::from(*t)),
            Node::Neg => (9, 0),
            Node::Plus => (10, 0),
            Node::Percent => (11, 0),
            Node::Paren => (12, 0),
            Node::Op(o) => (13, *o as u64),
            Node::Call(f, n) => (14, (*f as u64) << 8 | u64::from(*n)),
            Node::Unknown(t, n) => (15, u64::from(*t) << 8 | u64::from(*n)),
            Node::Raw(t) => (16, u64::from(*t)),
            Node::Told(t) => (17, u64::from(*t)),
        };
        mix(mix(h, k), v)
    })
}

impl Formulas {
    pub fn get(&self, id: u32) -> &[Item] {
        let Some(k) = (id as usize).checked_sub(1).and_then(|i| self.all.get(i)) else {
            return &[];
        };
        &self.items[k.from as usize..k.from as usize + usize::from(k.len)]
    }

    /// Whether some of it is beyond this program: from a file, its value is
    /// kept until something it needs changes.
    pub fn is_strange(&self, id: u32) -> bool {
        self.get(id)
            .iter()
            .any(|i| matches!(i.node, Node::Unknown(..) | Node::Raw(_)))
    }

    /// Whether it is worked out every time (`TODAY`, `RAND`).
    pub fn is_restless(&self, id: u32) -> bool {
        id > 0 && self.all[id as usize - 1].restless
    }

    pub fn add(&mut self, items: &[Item]) -> u32 {
        let h = hash(items);
        // Compared by their bits: a not-a-number is itself.
        let same = |id: u32| self.all[id as usize - 1].hash == h && self.get(id) == items;
        if let Some(id) = self.index.find(h, same) {
            return id;
        }
        let k = Kept {
            from: self.items.len() as u32,
            len: items.len() as u16,
            restless: items
                .iter()
                .any(|i| matches!(i.node, Node::Call(f, _) if f.restless())),
            hash: h,
        };
        self.items.extend_from_slice(items);
        let id = self.free.pop().unwrap_or_else(|| {
            self.all.push(k);
            self.all.len() as u32
        });
        self.all[id as usize - 1] = k;
        let all = &self.all;
        self.index.add(id, |id| all[id as usize - 1].hash);
        id
    }

    pub fn is_full(&self) -> bool {
        self.items.len() > self.full.max(FULL)
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// Forget those that `used` (by number) does not name.
    pub fn keep(&mut self, used: &[bool]) {
        let old = core::mem::take(&mut self.items);
        self.free.clear();
        self.index.clear();
        for (n, k) in self.all.iter_mut().enumerate() {
            if used[n + 1] {
                let from = self.items.len() as u32;
                self.items
                    .extend_from_slice(&old[k.from as usize..][..usize::from(k.len)]);
                k.from = from;
            } else {
                *k = Kept::default();
                self.free.push(n as u32 + 1);
            }
        }
        let all = &self.all;
        for id in (1..=all.len()).filter(|id| used[*id]) {
            self.index.add(id as u32, |id| all[id as usize - 1].hash);
        }
        self.full = self.items.len() * 2;
    }

    pub fn each(&self, mut f: impl FnMut(u32, &[Item])) {
        for id in 1..=self.all.len() as u32 {
            f(id, self.get(id));
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Two;
    impl Names for Two {
        fn sheet(&self, name: &str) -> Option<u16> {
            ["ورقة1", "ميزانية 2026", "It's"]
                .iter()
                .position(|n| *n == name)
                .map(|n| n as u16 + 1)
        }
        fn sheet_name(&self, id: u16) -> Option<&str> {
            ["ورقة1", "ميزانية 2026", "It's"]
                .get(id as usize - 1)
                .copied()
        }
    }

    fn again(s: &str, way: Way, to: Way) -> Result<String, Wrong> {
        let mut t = Texts::default();
        let here = at(9, 3);
        let items = read(s, here, way, &Two, &mut t)?;
        assert_eq!(usize::from(items.last().unwrap().len), items.len());
        Ok(write(&items, here, to, &Two, &t))
    }

    #[test]
    fn a_formula_is_written_as_it_was() {
        for s in [
            "1+2*3^-2%",
            "(1+2)*3",
            "SUM(A1:B$9;$C$3;5)",
            "IF(A1>=2,5;\"نعم \"\"أ\"\"\";)",
            "ورقة1!B2+'ميزانية 2026'!A:C&'It''s'!2:3",
            "-A1<>TRUE",
            "RAND()",
            "NOSUCH(A1;2)+name",
            "#N/A",
            "1E+30*1,5E-10",
        ] {
            let want = s.replace("1E+30", "1E30");
            assert_eq!(again(s, Way::HERE, Way::HERE).as_deref(), Ok(want.as_str()));
        }
        assert_eq!(
            again("somme(a1:b2;1,5)", Way::HERE, Way::FILE).unwrap(),
            "SUM(A1:B2,1.5)"
        );
        assert_eq!(
            again("SUM(B9:A1", Way::HERE, Way::HERE).unwrap(),
            "SUM(A1:B9)"
        );
        let fr = Way {
            french: true,
            ..Way::HERE
        };
        assert_eq!(
            again("IF(TRUE,1.5,2)", Way::FILE, fr).unwrap(),
            "SI(VRAI;1,5;2)"
        );
        assert_eq!(
            again("_xlfn.CONCAT(A1,B1)", Way::FILE, Way::FILE).unwrap(),
            "_xlfn.CONCAT(A1,B1)"
        );
        assert_eq!(again("٣+٢٫٥", Way::HERE, Way::HERE).unwrap(), "3+2,5");
        assert_eq!(
            again("SUM(2،5؛3)", Way::HERE, Way::HERE).unwrap(),
            "SUM(2,5;3)"
        );
    }

    #[test]
    fn what_is_wrong_is_told_with_its_place() {
        let e = |s: &str| again(s, Way::HERE, Way::HERE).unwrap_err();
        assert_eq!(e("1+"), Wrong::Here(2));
        assert_eq!(e("1 2"), Wrong::Here(2));
        assert_eq!(e("(1;2)"), Wrong::Open(0));
        assert_eq!(e("\"abc"), Wrong::Open(0));
        assert_eq!(e("ROUND(1)"), Wrong::Count(0, F::Round));
        assert_eq!(e("X!A1"), Wrong::Sheet(0, "X".into()));
        assert_eq!(e(""), Wrong::Here(0));
        assert_eq!(e("{1;2}"), Wrong::Here(0));
        assert_eq!(e(&"(".repeat(100)), Wrong::TooDeep);
        assert_eq!(e(&"-".repeat(8000)), Wrong::TooDeep);
        assert_eq!(e(&"1+".repeat(5000)), Wrong::TooLong);
        // Long but flat is no trouble.
        let long = "1+".repeat(4000) + "1";
        assert_eq!(again(&long, Way::HERE, Way::HERE).unwrap(), long);
    }

    #[test]
    fn places_are_seen_from_the_cell() {
        let mut t = Texts::default();
        let mut f = Formulas::default();
        let mut ids = Vec::new();
        for r in 0..50 {
            let s = format!("B{}*$C$1+SUM(A$1:A{})", r + 1, r + 1);
            let items = read(&s, at(r, 3), Way::HERE, &Two, &mut t).unwrap();
            ids.push(f.add(&items));
        }
        assert!(ids.iter().all(|i| *i == ids[0]) && f.count() == 1);
        let s = write(f.get(ids[0]), at(7, 4), Way::HERE, &Two, &t);
        assert_eq!(s, "C8*$C$1+SUM(B$1:B8)");
        // Beyond the edge there is nothing.
        let s = write(f.get(ids[0]), at(7, 0), Way::HERE, &Two, &t);
        assert_eq!(s, "#REF!*$C$1+SUM(#REF!)");
    }

    #[test]
    fn words_say_where_the_cells_are() {
        let s = "SUM('ميزانية 2026'!C5:C12)-SU";
        let w = words(s, Way::HERE);
        let cells: Vec<&str> = w
            .iter()
            .filter(|t| matches!(t.word, Word::Cells(..)))
            .map(|t| &s[t.from..t.to])
            .collect();
        assert_eq!(cells, ["'ميزانية 2026'!C5:C12"]);
        assert_eq!(w.last().unwrap().word, Word::Name);
        // Any text at all is only words.
        for s in [
            "'", "'a", "!", "$", "A1:", "$$1", "1:", "é#", "\u{64e}", "A1:B2:C3", "..1,,",
        ] {
            let mut end = 0;
            for t in words(s, Way::HERE) {
                assert!(t.from >= end && t.to > t.from && s.is_char_boundary(t.to));
                end = t.to;
            }
        }
    }
}
