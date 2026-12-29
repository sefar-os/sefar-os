// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a file holds that this program does not show: charts, notes, rules
//! for colours… It is kept as it came and goes back into the file, and the
//! person is told of it. Where it names cells that have moved since, the
//! names are changed as it is written.

use crate::formula::{self, Side, Token, Way, Word};
use crate::refs::{self, Area, At, COLS, ROWS, at};
use crate::table::Table;
use crate::xml::{self, Bad, Event, Tag, Xml};
use crate::zip::Raw;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::ops::Range;

/// What a person is told of. The rest of a file's unknown parts has only a
/// name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    Chart,
    Picture,
    Shape,
    Note,
    /// Colours by a rule.
    Rule,
    /// What may be typed there.
    Check,
    Table,
    Pivot,
    Sparkline,
    /// The buttons of a filter.
    Filter,
    Link,
    /// Buttons, boxes to tick.
    Control,
    /// Texts written in several ways in one cell.
    Written,
    /// One formula that fills many cells.
    Array,
    /// Functions this program has not.
    Function,
    /// Cells closed to changes.
    Closed,
    Macro,
    /// Values from other files.
    Outside,
    ChartSheet,
    Other(String),
}

/// So many of them in a sheet (0: in the book).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub what: What,
    pub sheet: u16,
    pub count: u32,
}

/// A file named by another.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub id: String,
    /// The last word of its kind: `worksheet`.
    pub kind: String,
    pub full: String,
    /// Its place in the pack, or an address outside.
    pub to: String,
    /// As the file has it.
    pub written: String,
    pub outside: bool,
}

/// Rows or columns put in or taken out since the file was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub down: bool,
    pub i: u32,
    pub n: u32,
    pub put: bool,
}

/// Where a line is; of those taken out, the first that is left.
fn line_after(l: u32, m: Move) -> u32 {
    match l {
        l if l < m.i => l,
        l if m.put => l.saturating_add(m.n),
        l if l < m.i + m.n => m.i,
        l => l - m.n,
    }
}

/// Where an area is once lines are put in or taken out; none if it is gone.
pub fn after(a: Area, m: Move) -> Option<Area> {
    let Move { down, i, n, put } = m;
    let most = if down { ROWS } else { COLS };
    let (from, to) = if down { (a.r0, a.r1) } else { (a.c0, a.c1) };
    if from == 0 && to == most - 1 {
        return Some(a); // whole columns stay whole
    }
    let line = |l: u32| {
        if put && l >= i {
            l + n
        } else if !put && l >= i + n {
            l - n
        } else {
            l
        }
    };
    let (from, to) = if put {
        (line(from), line(to).min(most - 1))
    } else {
        let gone = |l: u32| (i..i + n).contains(&l);
        if gone(from) && gone(to) {
            return None;
        }
        let from = if gone(from) { i } else { line(from) };
        let to = if gone(to) {
            i.checked_sub(1)?
        } else {
            line(to)
        };
        (from, to)
    };
    if from >= most {
        return None;
    }
    Some(if down {
        Area {
            r0: from,
            r1: to,
            ..a
        }
    } else {
        Area {
            c0: from,
            c1: to,
            ..a
        }
    })
}

/// What is kept of one sheet.
#[derive(Clone, Default)]
pub struct Own {
    /// Its file in the pack, its number and its link in the book.
    pub path: String,
    pub number: u32,
    pub link: String,
    /// Its name in the file.
    pub name: String,
    /// What its outermost element says.
    pub root: String,
    pub links: Vec<Link>,
    /// `sheetPr`: what it says, and what is in it before and after the
    /// tab's colour.
    pub pr: String,
    pub pr_kids: String,
    pub tab: Option<(Option<u32>, String)>,
    /// What else its view says.
    pub view: String,
    /// The usual sizes as written, and what they were read as.
    pub format: Option<(String, u32, u32)>,
    /// How the file writes the widths and heights that are so many pixels
    /// here.
    pub widths: BTreeMap<u16, String>,
    pub heights: BTreeMap<u16, String>,
    /// The elements after the cells, and whether they come after the merged
    /// cells.
    pub kids: Vec<(bool, String)>,
    /// Where a filter, and formulas that fill many cells, were.
    pub filter: Option<Area>,
    pub arrays: Vec<Area>,
    pub moves: Vec<Move>,
}

impl Own {
    pub fn moved(&mut self, m: Move) {
        // Taken back at once, it is as if it had not been.
        let back = |l: &Move| (l.down, l.i, l.n, l.put) == (m.down, m.i, m.n, !m.put);
        if self.moves.last().is_some_and(back) {
            self.moves.pop();
        } else {
            self.moves.push(m);
        }
    }

    pub fn after(&self, a: Area) -> Option<Area> {
        self.moves.iter().try_fold(a, |a, m| after(a, *m))
    }

    pub fn line_after(&self, down: bool, l: u32) -> u32 {
        let own = self.moves.iter().filter(|m| m.down == down);
        own.fold(l, |l, m| line_after(l, *m))
    }

    /// Where the formulas that fill many cells are now.
    pub fn arrays(&self) -> impl Iterator<Item = Area> {
        self.arrays.iter().filter_map(|a| self.after(*a))
    }

    /// What of it a copy of the sheet has too: what needs no other file.
    pub fn copy(&self) -> Own {
        let alone = |k: &&(bool, String)| {
            const TOO: [&str; 11] = [
                "sheetProtection",
                "autoFilter",
                "phoneticPr",
                "conditionalFormatting",
                "dataValidations",
                "printOptions",
                "pageMargins",
                "pageSetup",
                "headerFooter",
                "rowBreaks",
                "colBreaks",
            ];
            let name = k.1[1..].split(|c: char| !c.is_alphanumeric()).next();
            name.is_some_and(|n| TOO.contains(&n)) && !k.1.contains(":id=")
        };
        Own {
            root: self.root.clone(),
            pr: String::new(),
            pr_kids: self.pr_kids.clone(),
            tab: self.tab.clone(),
            view: self.view.clone(),
            format: self.format.clone(),
            widths: self.widths.clone(),
            heights: self.heights.clone(),
            kids: self.kids.iter().filter(alone).cloned().collect(),
            filter: self.filter,
            arrays: self.arrays.clone(),
            moves: self.moves.clone(),
            ..Own::default()
        }
    }
}

/// The parts of a list in the file of styles.
#[derive(Clone, Default)]
pub struct List {
    pub tag: Range<usize>,
    pub items: Vec<Range<usize>>,
    /// Where its end is written.
    pub end: usize,
}

/// The file of styles as it came; new ones are put in.
#[derive(Clone, Default)]
pub struct Styles {
    pub text: String,
    pub formats: List,
    pub fonts: List,
    pub fills: List,
    pub edges: List,
    pub looks: List,
    /// The number each look got here.
    pub ids: Vec<u16>,
    /// The formats it numbers itself, and theirs here.
    pub codes: Vec<(u32, u16)>,
}

/// What is kept of the file as a whole.
#[derive(Default)]
pub struct File {
    /// Every part that is not written anew.
    pub parts: Vec<(String, Raw)>,
    /// The kinds of parts, by the ends of their names and by their names.
    pub ends: Vec<(String, String)>,
    pub kinds: Vec<(String, String)>,
    pub top: Vec<Link>,
    pub links: Vec<Link>,
    /// The book's own part.
    pub path: String,
    pub root: String,
    /// What stands before what is said of the book, before its sheets, after
    /// them and at the end.
    pub said: [String; 4],
    pub pr: String,
    pub view: String,
    pub calc: String,
    /// Sheets that are no tables, and the number of the table before each.
    pub others: Vec<(u16, String)>,
    pub styles: Styles,
    pub found: Vec<Found>,
    /// The sheets as they were called, with their numbers here.
    pub sheets: Vec<(String, u16)>,
    pub tables: Vec<Table>,
}

impl File {
    pub fn is_none(&self) -> bool {
        self.path.is_empty()
    }

    pub fn note(&mut self, what: What, sheet: u16, count: u32) {
        if count == 0 {
            return;
        }
        let same = |f: &&mut Found| f.what == what && f.sheet == sheet;
        match self.found.iter_mut().find(same) {
            Some(f) => f.count += count,
            None => self.found.push(Found { what, sheet, count }),
        }
    }
}

/// What an element says, but for `known`.
pub fn others(t: &Tag, known: &[&str]) -> String {
    let mut out = String::new();
    for (name, value) in t.each().filter(|a| !known.contains(&a.0)) {
        let q = if value.contains('"') { '\'' } else { '"' };
        let _ = write!(out, " {name}={q}{value}{q}");
    }
    out
}

/// A file whose elements have a mark before their names (`x:row`), without
/// it: what is written here has none.
pub fn unmarked(s: String) -> Result<String, Bad> {
    let mut x = Xml::new(&s);
    let t = loop {
        match x.next()? {
            Some(Event::Start(t)) => break t,
            Some(_) => {}
            None => return Ok(s),
        }
    };
    let Some((mark, _)) = t.full.split_once(':') else {
        return Ok(s);
    };
    let head = x.place().start + 1 + t.full.len();
    let space = t.raw(&alloc::format!("xmlns:{mark}"));
    let said = match space.filter(|_| t.raw("xmlns").is_none()) {
        Some(v) => alloc::format!(" xmlns=\"{v}\""),
        None => String::new(),
    };
    let out = [&s[..head], &said, &s[head..]].concat();
    Ok(out
        .replace(&alloc::format!("<{mark}:"), "<")
        .replace(&alloc::format!("</{mark}:"), "</"))
}

/// What `name` is in the text of an element's own words.
pub fn said<'a>(all: &'a str, name: &str) -> Option<&'a str> {
    let i = all.find(&alloc::format!(" {name}="))? + name.len() + 2;
    let quote = all[i..].chars().next()?;
    all[i + 1..].split(quote).next()
}

/// The mark an outermost element has for `space`.
pub fn mark_of<'a>(root: &'a str, space: &str) -> Option<&'a str> {
    let i = root.find(&alloc::format!("=\"{space}\""))?;
    root[..i].rsplit_once("xmlns:").map(|n| n.1)
}

/// Where cells a file names are now.
pub trait Now {
    /// The sheet called so (`None`: the one it is said in) as it is called
    /// now; none if it is gone.
    fn name(&self, sheet: Option<&str>) -> Option<Option<String>>;
    fn place(&self, sheet: Option<&str>, a: Area) -> Option<Area>;
    /// Where a row (`down`) or column of the sheet it is said in is.
    fn line(&self, down: bool, l: u32) -> u32;
}

/// The sheet a word of a formula names, and its cells.
fn cells_of(s: &str, t: &Token) -> Option<(Option<String>, Area)> {
    let Word::Cells(sheet, a, b) = t.word else {
        return None;
    };
    let own = sheet.map(|end| {
        let n = &s[t.from..end];
        match n.strip_prefix('\'') {
            Some(n) => n[..n.len() - 1].replace("''", "'"),
            None => n.into(),
        }
    });
    let last = b.unwrap_or(a);
    let row = |x: Option<(u32, bool)>, usual| x.map_or(usual, |r| r.0);
    let from = at(row(a.row, 0), row(a.col, 0));
    let to = at(row(last.row, ROWS - 1), row(last.col, COLS - 1));
    Some((own, Area::new(from, to)))
}

/// Every cells a formula's text names.
pub fn each_cells(s: &str, f: &mut dyn FnMut(Option<&str>, Area)) {
    for (sheet, a) in formula::words(s, Way::FILE)
        .iter()
        .filter_map(|t| cells_of(s, t))
    {
        f(sheet.as_deref(), a);
    }
}

/// A formula, or a list of cells, as it is to be written now.
pub fn retold(s: &str, now: &dyn Now) -> String {
    retold_from(s, now, Base::default())
}

/// The cell a rule's formula is told from. If it is no more, the formula is
/// taken as another cell of the rule has it.
#[derive(Clone, Copy, Default)]
struct Base {
    /// From it to that other cell, before and after.
    was: (i64, i64),
    now: (i64, i64),
}

impl Base {
    /// Of the cells `sqref`, as they were and as they are.
    fn of(was: &str, new: &str, now: &dyn Now) -> Option<Base> {
        let all = |s: &str| {
            let mut all = s.split_ascii_whitespace().filter_map(area);
            let first = all.next()?;
            Some(all.fold(first, |a, b| a.with(&b)))
        };
        let (was, new) = (all(was)?, all(new)?);
        let row = |r: u32| now.place(None, Area::new(at(r, 0), at(r, COLS - 1)));
        let col = |c: u32| now.place(None, Area::new(at(0, c), at(ROWS - 1, c)));
        let (r, to_r) = (was.r0..=was.r1)
            .take(10_000)
            .find_map(|r| row(r).map(|a| (r, a.r0)))?;
        let (c, to_c) = (was.c0..=was.c1).find_map(|c| col(c).map(|a| (c, a.c0)))?;
        let away = |a: u32, b: u32| i64::from(a) - i64::from(b);
        Some(Base {
            was: (away(r, was.r0), away(c, was.c0)),
            now: (away(to_r, new.r0), away(to_c, new.c0)),
        })
    }
}

/// `x` with its places that are not fixed so much further.
fn further(x: Side, (rows, cols): (i64, i64)) -> Option<Side> {
    let go = |p: Option<(u32, bool)>, by: i64, most: u32| match p {
        Some((p, false)) => {
            let p = u32::try_from(i64::from(p) + by).ok()?;
            (p < most).then_some(Some((p, false)))
        }
        p => Some(p),
    };
    Some(Side {
        row: go(x.row, rows, ROWS)?,
        col: go(x.col, cols, COLS)?,
    })
}

fn retold_from(s: &str, now: &dyn Now, base: Base) -> String {
    let mut out = String::with_capacity(s.len());
    let mut done = 0;
    for t in formula::words(s, Way::FILE) {
        let Word::Cells(sheet, a, b) = t.word else {
            continue;
        };
        out.push_str(&s[done..t.from]);
        done = t.to;
        let new = || {
            let a = further(a, base.was)?;
            let b = match b {
                Some(b) => Some(further(b, base.was)?),
                None => None,
            };
            let word = Word::Cells(sheet, a, b);
            let (own, area) = cells_of(s, &Token { word, ..t })?;
            let own = own.as_deref();
            let (name, to) = (now.name(own)?, now.place(own, area)?);
            let mut out = String::new();
            if let Some(n) = name {
                formula::write_sheet(&mut out, &n);
            }
            let back = (-base.now.0, -base.now.1);
            let put = |out: &mut String, x: Side, p: At| {
                let there = Side {
                    row: x.row.map(|r| (p.row, r.1)),
                    col: x.col.map(|c| (p.col, c.1)),
                };
                put_side(out, further(there, back)?);
                Some(())
            };
            put(&mut out, a, to.first())?;
            if let Some(b) = b {
                out.push(':');
                put(&mut out, b, to.last())?;
            }
            Some(out)
        };
        out.push_str(&new().unwrap_or_else(|| "#REF!".into()));
    }
    out.push_str(&s[done..]);
    out
}

fn put_side(out: &mut String, x: Side) {
    if let Some((c, fixed)) = x.col {
        out.push_str(if fixed { "$" } else { "" });
        refs::col_name(out, c);
    }
    if let Some((r, fixed)) = x.row {
        out.push_str(if fixed { "$" } else { "" });
        let _ = write!(out, "{}", r + 1);
    }
}

/// What it says of a formula or of cells, retold.
const TOLD: [&str; 8] = [
    "location",
    "textlink",
    "fmlaLink",
    "fmlaRange",
    "fmlaTxbx",
    "fmlaGroup",
    "linkedCell",
    "listFillRange",
];

/// Elements that are nothing without their cells.
const BOUND: [&str; 8] = [
    "conditionalFormatting",
    "dataValidation",
    "hyperlink",
    "autoFilter",
    "ignoredError",
    "protectedRange",
    "comment",
    "threadedComment",
];

/// Lists that must have something in them.
const LISTS: [&str; 4] = [
    "dataValidations",
    "hyperlinks",
    "ignoredErrors",
    "protectedRanges",
];

/// A file, or an element of one, with the places of now; none if nothing it
/// is about is left.
pub fn retell(s: &str, now: &dyn Now) -> Result<Option<String>, Bad> {
    let mut out = String::with_capacity(s.len());
    let mut x = Xml::new(s);
    let mut open: Vec<&str> = Vec::new();
    // The filter it is in: its cells as the file has them, and now.
    let mut filter: Option<(Area, Area)> = None;
    let mut base = Base::default();
    let mut count = 0;
    let mut list = false;
    while let Some(e) = x.next()? {
        match e {
            Event::Start(t) => {
                if count == 0 {
                    out.push_str(&s[..x.place().start]);
                    list = LISTS.contains(&t.name);
                }
                if t.name == "shape" && is_gone(x.clone().whole(&t)?, now) {
                    x.skip(&t)?;
                    continue;
                }
                if matches!(t.name, "conditionalFormatting" | "dataValidation") {
                    let was = match t.raw("sqref") {
                        Some(s) => s.into(),
                        None => inner_text(x.clone().whole(&t)?, "sqref"),
                    };
                    base = Base::of(&was, &places(&was, now), now).unwrap_or_default();
                }
                let mut tag = String::new();
                let mut gone = false;
                let _ = write!(tag, "<{}", t.full);
                // Cells of a sheet that is named beside them.
                let of = t.get("sheet").filter(|_| t.name == "worksheetSource");
                for (name, value) in t.each() {
                    let told = match name {
                        "ref" if of.is_some() => {
                            let a = area(value).and_then(|a| now.place(of.as_deref(), a));
                            Some(a.map_or("#REF!".into(), refs::area_name))
                        }
                        "sheet" if of.is_some() => {
                            now.name(of.as_deref()).flatten().map(|n| quoted(&n))
                        }
                        "ref" | "sqref" => {
                            let v = places(value, now);
                            gone |= v.is_empty();
                            if t.name == "autoFilter" {
                                filter = area(value).zip(area(&v));
                            }
                            Some(v)
                        }
                        "colId" => filter.zip(t.int(name)).map(|((from, to), c)| {
                            let c = now.line(false, from.c0 + c);
                            alloc::format!("{}", c.saturating_sub(to.c0))
                        }),
                        _ if TOLD.contains(&name) => Some(quoted(&retold(&xml::plain(value), now))),
                        _ => None,
                    };
                    match told {
                        Some(v) => {
                            let _ = write!(tag, " {name}=\"{v}\"");
                        }
                        // Some may go: no one needs their number.
                        None if name == "count" && LISTS.contains(&t.name) => {}
                        None => {
                            let q = if value.contains('"') { '\'' } else { '"' };
                            let _ = write!(tag, " {name}={q}{value}{q}");
                        }
                    }
                }
                tag.push_str(if t.empty { "/>" } else { ">" });
                if gone && BOUND.contains(&t.name) {
                    if count == 0 {
                        return Ok(None);
                    }
                    x.skip(&t)?;
                    continue;
                }
                count += 1;
                out.push_str(&tag);
                if !t.empty {
                    open.push(t.name);
                }
            }
            Event::End(_) => {
                out.push_str(x.last());
                match open.pop() {
                    Some("autoFilter") => filter = None,
                    Some("conditionalFormatting" | "dataValidation") => base = Base::default(),
                    _ => {}
                }
            }
            Event::Text(t) => {
                let own = open.last().copied().unwrap_or_default();
                let around = open.len().checked_sub(2).map_or("", |i| open[i]);
                let number = t.trim().parse::<u32>().ok();
                match (own, number) {
                    ("formula" | "formula1" | "formula2" | "f", _) => {
                        xml::put(&mut out, &retold_from(&xml::plain(t), now, base));
                    }
                    ("sqref", _) => out.push_str(&places(t, now)),
                    ("col" | "row", Some(l)) if matches!(around, "from" | "to") => {
                        let _ = write!(out, "{}", now.line(own == "row", l));
                    }
                    ("Column" | "Row", Some(l)) => {
                        let _ = write!(out, "{}", now.line(own == "Row", l));
                    }
                    // Column, away from it, row, away from it; twice.
                    ("Anchor", _) => {
                        for (i, n) in t.split(',').enumerate() {
                            out.push_str(if i > 0 { "," } else { "" });
                            let space = n.len() - n.trim_start().len();
                            match n.trim().parse() {
                                Ok(l) if i % 2 == 0 => {
                                    let to = now.line(i % 4 == 2, l);
                                    let _ = write!(out, "{}{to}", &n[..space]);
                                }
                                _ => out.push_str(n),
                            }
                        }
                    }
                    _ => out.push_str(x.last()),
                }
            }
            Event::Exact(_) => out.push_str(x.last()),
        }
    }
    Ok((!list || count > 1).then_some(out))
}

/// The text of the first `name` in an element.
fn inner_text(s: &str, name: &str) -> String {
    let mut x = Xml::new(s);
    while let Ok(Some(e)) = x.next() {
        if let Event::Start(t) = e
            && t.name == name
        {
            return x.text(&t).unwrap_or_default().into_owned();
        }
    }
    String::new()
}

/// Whether a drawn note is of a cell that is no more.
fn is_gone(shape: &str, now: &dyn Now) -> bool {
    let mut x = Xml::new(shape);
    let (mut row, mut col) = (None, None);
    while let Ok(Some(e)) = x.next() {
        if let Event::Start(t) = e
            && matches!(t.name, "Row" | "Column")
            && let Ok(n) = x.text(&t)
        {
            let n = n.trim().parse::<u32>().ok();
            *(if t.name == "Row" { &mut row } else { &mut col }) = n;
        }
    }
    let cell = row.zip(col).filter(|(r, c)| *r < ROWS && *c < COLS);
    cell.is_some_and(|(r, c)| now.place(None, Area::one(at(r, c))).is_none())
}

/// A value to stand in quotes.
pub fn quoted(s: &str) -> String {
    let mut out = String::new();
    for (i, part) in s.split('\n').enumerate() {
        out.push_str(if i > 0 { "&#10;" } else { "" });
        xml::put(&mut out, part);
    }
    out
}

/// `A1:B2 C4` as they are now, without those that are gone.
fn places(s: &str, now: &dyn Now) -> String {
    let mut out = String::new();
    for p in s.split_ascii_whitespace() {
        let new = match area(p) {
            Some(a) => match now.place(None, a) {
                Some(a) if p.contains(':') && !a.is_one() => {
                    [&refs::name(a.first()), ":", &refs::name(a.last())].concat()
                }
                Some(a) => refs::name(a.first()),
                None => continue,
            },
            None => retold(p, now),
        };
        if new != "#REF!" {
            out.push_str(if out.is_empty() { "" } else { " " });
            out.push_str(&new);
        }
    }
    out
}

/// One cell or an area, `A1` or `A1:B2`.
pub fn area(s: &str) -> Option<Area> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    let (a, b) = (refs::read(a)?, refs::read(b)?);
    (a.row < ROWS && b.row < ROWS && a.col < COLS && b.col < COLS).then(|| {
        Area::new(
            at(a.row.min(b.row), a.col.min(b.col)),
            at(a.row.max(b.row), a.col.max(b.col)),
        )
    })
}
