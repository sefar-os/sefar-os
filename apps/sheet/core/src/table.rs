// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Tables of other programs' files: cells with a name, whose columns have
//! names too. Formulas may say `Sales[Amount]`. This program shows them as
//! cells like any others, understands those formulas, and keeps the table
//! in the file as long as the cells still make one.

use crate::formula::Ref;
use crate::kept::{self, Now as Places};
use crate::refs::{Area, At, at};
use crate::sheet::{Sheet, Value};
use crate::store::Texts;
use crate::xml::{self, Event, Tag, Xml};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

#[derive(Clone, Debug)]
pub struct Table {
    /// As formulas have it.
    pub name: String,
    pub sheet: u16,
    /// Its file in the pack.
    pub path: String,
    /// Where it was when the file was read, with its head and its end.
    from: Area,
    head: bool,
    totals: bool,
    cols: Vec<Col>,
    /// None: its cells make no table any more.
    pub now: Option<Now>,
}

#[derive(Clone, Debug)]
struct Col {
    name: String,
    /// What stood in its first cell.
    head: String,
}

#[derive(Clone, Debug)]
pub struct Now {
    pub area: Area,
    pub cols: Vec<String>,
    /// Which column of the file each is.
    of: Vec<Option<usize>>,
}

impl Table {
    /// The table a file of the pack is about.
    pub fn read(s: &str, sheet: u16, path: &str) -> Option<Table> {
        let mut x = Xml::new(s);
        let mut out: Option<Table> = None;
        while let Some(e) = x.next().ok()? {
            let Event::Start(t) = e else { continue };
            match t.name {
                "table" => {
                    let name = t.get("displayName").or_else(|| t.get("name"))?;
                    let from = t.raw("ref").and_then(kept::area)?;
                    out = Some(Table {
                        name: name.into_owned(),
                        sheet,
                        path: path.into(),
                        from,
                        head: t.int("headerRowCount") != Some(0),
                        totals: t.int("totalsRowCount").unwrap_or(0) > 0,
                        cols: Vec::new(),
                        now: None,
                    });
                }
                "tableColumn" => out.as_mut()?.cols.push(Col {
                    name: crate::xlsx::letters(&t.get("name")?).unwrap_or(t.get("name")?.into()),
                    head: String::new(),
                }),
                _ => {}
            }
        }
        let mut t = out.filter(|t| t.cols.len() == t.from.cols() as usize)?;
        t.now = Some(Now {
            area: t.from,
            cols: t.cols.iter().map(|c| c.name.clone()).collect(),
            of: (0..t.cols.len()).map(Some).collect(),
        });
        Some(t)
    }

    /// Its cells have been read: what stands in the first row.
    pub fn see_heads(&mut self, s: &Sheet, texts: &Texts) {
        for (i, c) in self.cols.iter_mut().enumerate() {
            let a = at(self.from.r0, self.from.c0 + i as u32);
            c.head = head(s, a, texts).unwrap_or_default();
        }
    }

    /// What its cells make of it now.
    pub fn look_again(&mut self, s: Option<&Sheet>, texts: &Texts) {
        self.now = s.and_then(|s| self.see(s, texts));
    }

    fn see(&self, s: &Sheet, texts: &Texts) -> Option<Now> {
        let f = self.from;
        let area = s.own.after(f)?;
        let line = |r: u32| {
            let a = s.own.after(Area { r0: r, r1: r, ..f })?;
            (a.r0 == a.r1).then_some(a.r0)
        };
        if self.head && line(f.r0)? != area.r0 || self.totals && line(f.r1)? != area.r1 {
            return None;
        }
        if area.rows() <= u32::from(self.head) + u32::from(self.totals) {
            return None;
        }
        let mut of = alloc::vec![None; area.cols() as usize];
        for i in 0..self.cols.len() {
            let c = f.c0 + i as u32;
            if let Some(a) = s.own.after(Area { c0: c, c1: c, ..f }) {
                of[(a.c0 - area.c0) as usize] = Some(i);
            }
        }
        let mut cols: Vec<String> = Vec::with_capacity(of.len());
        for (k, i) in of.iter().enumerate() {
            let a = at(area.r0, area.c0 + k as u32);
            let own = i.map(|i| &self.cols[i]);
            let name = match (own, self.head) {
                (Some(c), false) => c.name.clone(),
                (None, false) => alloc::format!("Column{}", k + 1),
                (own, true) => {
                    let now = head(s, a, texts);
                    match own {
                        Some(c) if now.as_deref().unwrap_or_default() == c.head => c.name.clone(),
                        _ => now?,
                    }
                }
            };
            if cols.iter().any(|c| crate::calc::same_text(c, &name)) {
                return None;
            }
            cols.push(name);
        }
        Some(Now { area, cols, of })
    }

    /// Its file, as it is to be written now.
    pub fn write(&self, s: &str, places: &dyn Places) -> Option<String> {
        let now = self.now.as_ref()?;
        let s = kept::retell(s, places).ok()??;
        let same = |(k, i): (usize, &Option<usize>)| {
            *i == Some(k) && self.cols[k].name == now.cols[k] && now.of.len() == self.cols.len()
        };
        if now.of.iter().enumerate().all(same) {
            return Some(s);
        }
        let mut x = Xml::new(&s);
        let mut list: Option<Tag> = None;
        let (mut from, mut to) = (0, 0);
        let mut old: Vec<(Tag, &str)> = Vec::new();
        while let Some(e) = x.next().ok()? {
            match e {
                Event::Start(t) if t.name == "tableColumns" => {
                    from = x.place().start;
                    list = Some(t);
                }
                Event::Start(t) if t.name == "tableColumn" => {
                    let inner = x.whole(&t).ok()?;
                    old.push((t, inner));
                }
                Event::End("tableColumns") => to = x.place().end,
                _ => {}
            }
        }
        let list = list.filter(|_| to > 0)?;
        let mut next = old.iter().filter_map(|c| c.0.int("id")).max().unwrap_or(0);
        let mut out = String::from(&s[..from]);
        let _ = write!(out, "<{} count=\"{}\">", list.full, now.of.len());
        for (i, name) in now.of.iter().zip(&now.cols) {
            let mut said = String::new();
            xml::put(&mut said, &name.replace('\n', "_x000a_"));
            let own = i.and_then(|i| old.get(i));
            let Some((t, inner)) = own else {
                next += 1;
                let mark = list.full.strip_suffix("tableColumns").unwrap_or("");
                let _ = write!(out, "<{mark}tableColumn id=\"{next}\" name=\"{said}\"/>");
                continue;
            };
            // Formulas in it may say names that are no more.
            let gone = ["name", "totalsRowFunction"];
            let _ = write!(out, "<{} name=\"{said}\"{}", t.full, kept::others(t, &gone));
            let rest = kids(inner)?;
            let rest = rest.iter().filter(|k| !k.0.ends_with("Formula"));
            let rest: String = rest.map(|k| k.1).collect();
            if rest.is_empty() {
                out.push_str("/>");
            } else {
                let _ = write!(out, ">{rest}</{}>", t.full);
            }
        }
        let _ = write!(out, "</{}>", list.full);
        out.push_str(&s[to..]);
        Some(out)
    }
}

/// The elements right inside one, by their names.
pub fn kids(s: &str) -> Option<Vec<(&str, &str)>> {
    let mut x = Xml::new(s);
    let mut out = Vec::new();
    let mut first = true;
    while let Some(e) = x.next().ok()? {
        if let Event::Start(t) = e {
            if first {
                first = false;
                continue;
            }
            out.push((t.name, x.whole(&t).ok()?));
        }
    }
    Some(out)
}

/// The text in a table's first row; none if it is none.
fn head(s: &Sheet, a: At, texts: &Texts) -> Option<String> {
    match s.get(a).value {
        Value::Text(t) => Some(texts.get(t).into()).filter(|t: &String| !t.is_empty()),
        _ => None,
    }
}

/// The cells `Sales[[#This Row],[Amount]]` stands for in the cell `here`.
pub fn cells(tables: &[Table], text: &str, here: At) -> Option<(Ref, Ref)> {
    let (name, rest) = text.split_at(text.find('[')?);
    let same = |t: &&Table| crate::calc::same_text(&t.name, name);
    let t = tables.iter().find(same)?;
    let now = t.now.as_ref()?;
    let a = now.area;
    let (first, last) = (a.r0 + u32::from(t.head), a.r1 - u32::from(t.totals));
    let col = |name: &str| {
        let i = now
            .cols
            .iter()
            .position(|c| crate::calc::same_text(c, name))?;
        Some(a.c0 + i as u32)
    };
    let mut rows: Option<(u32, u32)> = None;
    let mut this = false;
    let mut cols: Option<(u32, u32)> = None;
    let mut add = |part: &str, to: bool| -> Option<()> {
        if let Some(what) = part.strip_prefix('#') {
            let what = what.to_ascii_lowercase();
            let (r0, r1) = match what.as_str() {
                "all" => (a.r0, a.r1),
                "data" => (first, last),
                "headers" if t.head => (a.r0, a.r0),
                "totals" if t.totals => (a.r1, a.r1),
                "this row" => {
                    this = true;
                    (first..=last).contains(&here.row).then_some(())?;
                    (here.row, here.row)
                }
                _ => return None,
            };
            rows = Some(rows.map_or((r0, r1), |r| (r.0.min(r0), r.1.max(r1))));
            return Some(());
        }
        let c = col(&plain(part))?;
        cols = Some(match cols {
            Some((from, _)) if to => (from.min(c), from.max(c)),
            None if !to => (c, c),
            _ => return None,
        });
        Some(())
    };
    let mut inner = rest[1..rest.len() - 1].trim();
    if let Some(i) = inner.strip_prefix('@') {
        add("#This Row", false)?;
        inner = i;
    }
    if !inner.is_empty() && !inner.starts_with('[') {
        add(inner, false)?;
        inner = "";
    }
    let mut to = false;
    while !inner.is_empty() {
        let n = closing(inner)?;
        add(&inner[1..n], to)?;
        inner = inner[n + 1..].trim_start();
        to = inner.starts_with(':');
        if inner.starts_with([',', ':', ';']) {
            inner = inner[1..].trim_start();
            if inner.is_empty() {
                return None;
            }
        }
    }
    let (r0, r1) = rows.unwrap_or((first, last));
    let (c0, c1) = cols.unwrap_or((a.c0, a.c1));
    let make = |r, c| Ref::to(t.sheet, here, at(r, c), !this, true);
    Some((make(r0, c0), make(r1, c1)))
}

/// Where the bracket that opens `s` is closed. A mark before a letter takes
/// its meaning away.
pub fn closing(s: &str) -> Option<usize> {
    if !s.starts_with('[') {
        return None;
    }
    let (mut deep, mut skip) = (0, false);
    for (i, c) in s.char_indices() {
        match c {
            _ if skip => skip = false,
            '\'' => skip = true,
            '[' => deep += 1,
            ']' => {
                deep -= 1;
                if deep == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// A column's name without those marks.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.trim().chars();
    while let Some(c) = chars.next() {
        if c == '\''
            && let Some(c) = chars.next()
        {
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out
}
