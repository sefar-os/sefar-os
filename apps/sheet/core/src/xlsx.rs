// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `.xlsx` files (ISO/IEC 29500): read and written.

use crate::book::{Book, Defined, SheetNames};
use crate::calc::FILLED;
use crate::dates::Tongue;
use crate::format;
use crate::formula::{self, Item, Node, Ref, Way};
use crate::kept::{self, Link, List, Styles, What};
use crate::look::{Edge, Height, Line, Look, Side};
use crate::num;
use crate::refs::{self, Area, At, COLS, ROWS, at};
use crate::sheet::{Cell, Error, Sheet, Value};
use crate::table::Table;
use crate::xml::{self, Bad, Event, Tag, Xml};
use crate::zip::{Broken, Zip};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

pub use crate::save::write;

/// The most looks a file may have.
const LOOKS: usize = 60_000;
/// The most formulas that fill many cells, of one sheet.
const ARRAYS: usize = 4096;
/// The most cells a file may have.
const CELLS: usize = 1_000_000;
/// A pixel of a file is 1.3 here: its usual row of 20 is one of 26.
pub(crate) const SCALE: f64 = 1.3;
/// The width of a digit in the letters files usually have, in pixels.
pub(crate) const DIGIT: f64 = 7.0;

impl From<Bad> for Broken {
    fn from(_: Bad) -> Broken {
        Broken::Damaged
    }
}

/// The files the one at `path` names.
fn links_of(zip: &Zip, path: &str) -> Result<Vec<Link>, Broken> {
    Ok(read_links(zip.read(&links_name(path))?, path)?)
}

/// The files that `d` says the one at `path` names.
pub(crate) fn read_links(d: Option<Vec<u8>>, path: &str) -> Result<Vec<Link>, Bad> {
    let folder = path.rsplit_once('/').map_or("", |p| p.0);
    let mut v = Vec::new();
    if let Some(d) = d {
        let s = xml::decode(d)?;
        let mut x = Xml::new(&s);
        while let Some(e) = x.next()? {
            let Event::Start(t) = e else { continue };
            if t.name != "Relationship" {
                continue;
            }
            let get = |n| t.get(n).unwrap_or_default().into_owned();
            let (full, written) = (get("Type"), get("Target"));
            let outside = t.raw("TargetMode") == Some("External");
            v.push(Link {
                id: get("Id"),
                kind: full.rsplit('/').next().unwrap_or_default().into(),
                full,
                to: if outside {
                    written.clone()
                } else {
                    join(folder, &written)
                },
                written,
                outside,
            });
        }
    }
    Ok(v)
}

/// The file that says what the one at `path` names.
pub(crate) fn links_name(path: &str) -> String {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let sep = if folder.is_empty() { "" } else { "/" };
    alloc::format!("{folder}{sep}_rels/{name}.rels")
}

fn by_kind<'a>(links: &'a [Link], kind: &str) -> Option<&'a str> {
    links
        .iter()
        .find(|l| l.kind == kind && !l.outside)
        .map(|l| l.to.as_str())
}

/// `../theme/x.xml` from `folder`, or `/xl/x.xml`.
fn join(folder: &str, target: &str) -> String {
    let mut parts: Vec<&str> = match target.starts_with('/') {
        true => Vec::new(),
        false => folder.split('/').filter(|p| !p.is_empty()).collect(),
    };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// A name as the file has it, before what it means is read.
struct Named {
    name: String,
    /// Among all tabs.
    tab: Option<usize>,
    rest: String,
    text: String,
}

/// Read a book. `tongue` is that of the person, `now` the time.
pub fn read(d: &[u8], tongue: Tongue, now: f64) -> Result<Book, Broken> {
    let zip = Zip::open(d)?;
    let text = |path: &str| -> Result<Option<String>, Broken> {
        let s = zip.read(path)?.map(xml::decode).transpose()?;
        Ok(s.map(kept::unmarked).transpose()?)
    };
    let top = links_of(&zip, "")?;
    let path = String::from(by_kind(&top, "officeDocument").unwrap_or("xl/workbook.xml"));
    let main = text(&path)?.ok_or(Broken::Damaged)?;
    let links = links_of(&zip, &path)?;

    let mut b = Book::new("", tongue);
    b.now = now;
    b.sheets.clear();
    let mut from_1904 = false;
    let mut names = Vec::new();
    let mut tabs: Vec<Option<u16>> = Vec::new();
    let mut x = Xml::new(&main);
    // Whether the sheets are before this: see `File::said`.
    let mut part = 0;
    while let Some(e) = x.next()? {
        let Event::Start(t) = e else { continue };
        match t.name {
            "workbook" => b.file.root = kept::others(&t, &[]),
            "workbookPr" => {
                from_1904 = t.is("date1904");
                b.file.pr = kept::others(&t, &["date1904"]);
                x.skip(&t)?;
            }
            "bookViews" => {}
            "workbookView" => {
                if b.file.view.is_empty() {
                    b.active = t.int("activeTab").unwrap_or(0) as usize;
                    b.file.view = kept::others(&t, &["activeTab", "firstSheet"]);
                }
                x.skip(&t)?;
            }
            "sheets" => part = 2,
            "sheet" => {
                let to = t.relation();
                let link = links.iter().find(|l| Some(l.id.as_str()) == to);
                // Sheets that are only a chart, or macros, are not tables.
                let Some(link) = link.filter(|l| l.kind == "worksheet" && !l.outside) else {
                    let before = b.sheets.last().map_or(0, |s| s.id);
                    b.file.others.push((before, kept::others(&t, &[])));
                    b.file.note(What::ChartSheet, 0, 1);
                    tabs.push(None);
                    continue;
                };
                if b.sheets.len() >= 255 {
                    return Err(Broken::TooLarge);
                }
                let name = t.get("name").unwrap_or_default();
                let mut s = Sheet::new(b.next, &name);
                b.next += 1;
                s.hidden = t.raw("state").is_some_and(|s| s != "visible");
                s.own.path = link.to.clone();
                s.own.number = t.int("sheetId").unwrap_or(0);
                s.own.link = link.id.clone();
                s.own.name = s.name.clone();
                b.file.sheets.push((s.name.clone(), s.id));
                tabs.push(Some(s.id));
                b.sheets.push(s);
            }
            "definedNames" => {}
            "definedName" => names.push(Named {
                name: t.get("name").unwrap_or_default().into_owned(),
                tab: t.int("localSheetId").map(|i| i as usize),
                rest: kept::others(&t, &["name", "localSheetId"]),
                text: x.text(&t)?.into_owned(),
            }),
            "calcPr" => {
                b.file.calc = kept::others(&t, &["fullCalcOnLoad"]);
                x.skip(&t)?;
            }
            _ => {
                if t.name == "externalReferences" {
                    let mut n = 0;
                    let whole = x.whole(&t)?;
                    let mut y = Xml::new(whole);
                    while let Some(e) = y.next()? {
                        n += u32::from(
                            matches!(e, Event::Start(t) if t.name == "externalReference"),
                        );
                    }
                    b.file.note(What::Outside, 0, n);
                    b.file.said[2].push_str(whole);
                    continue;
                }
                // Each where it must stand, whatever is not there.
                let part = match t.name {
                    "fileVersion" | "fileSharing" => 0,
                    "functionGroups" => 2,
                    _ if part < 2 => 1,
                    _ => 3,
                };
                let whole = x.whole(&t)?;
                b.file.said[part].push_str(whole);
            }
        }
    }
    if b.sheets.is_empty() {
        return Err(Broken::Damaged);
    }
    if b.sheets.iter().all(|s| s.hidden) {
        b.sheets[0].hidden = false;
    }
    // Among the tables alone.
    let before = tabs.iter().take(b.active).filter(|t| t.is_some()).count();
    b.active = before.min(b.sheets.len() - 1);
    if b.sheets[b.active].hidden {
        b.active = b.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
    }

    let theme = match by_kind(&links, "theme") {
        Some(p) => read_theme(&text(p)?.unwrap_or_default())?,
        None => Vec::new(),
    };
    let looks = match by_kind(&links, "styles") {
        Some(p) => read_styles(text(p)?.unwrap_or_default(), &theme, &mut b)?,
        None => Vec::new(),
    };
    let strings = match by_kind(&links, "sharedStrings") {
        Some(p) => read_strings(&text(p)?.unwrap_or_default(), &mut b)?,
        None => Vec::new(),
    };
    for i in 0..b.sheets.len() {
        let links = links_of(&zip, &b.sheets[i].own.path)?;
        for l in links.iter().filter(|l| l.kind == "table") {
            let t = text(&l.to)?.and_then(|s| Table::read(&s, b.sheets[i].id, &l.to));
            b.file.tables.extend(t);
        }
        b.sheets[i].own.links = links;
    }
    read_names(names, &tabs, &mut b);
    let mut left = CELLS;
    for i in 0..b.sheets.len() {
        let path = b.sheets[i].own.path.clone();
        let s = text(&path)?.ok_or(Broken::Damaged)?;
        let file = Reading {
            looks: &looks,
            strings: &strings,
            theme: &theme,
            from_1904,
        };
        read_sheet(&s, i, &mut b, &file, &mut left)?;
        count_links(&zip, &mut b, i)?;
    }
    keep_parts(&zip, &mut b, path, top, links)?;
    let mut tables = core::mem::take(&mut b.file.tables);
    for t in &mut tables {
        if let Some(i) = b.place(t.sheet) {
            t.see_heads(&b.sheets[i], &b.texts);
        }
    }
    b.file.tables = tables;
    b.work_all();
    Ok(b)
}

/// What the names of a book stand for.
fn read_names(names: Vec<Named>, tabs: &[Option<u16>], b: &mut Book) {
    for n in names {
        let sheet = match n.tab {
            None => 0,
            Some(i) => match tabs.get(i).copied().flatten() {
                Some(id) => id,
                None => continue, // of a sheet that is not a table
            },
        };
        let text = n.text.trim();
        let formula = add_formula(b, text, at(0, 0));
        b.names.push(Defined {
            name: n.name,
            sheet,
            formula,
            rest: n.rest,
        });
    }
}

/// The formula a file has for `here`; one that cannot be read is kept as it
/// is.
fn add_formula(b: &mut Book, text: &str, here: At) -> u32 {
    let known = SheetNames(&b.sheets, &b.file.tables);
    let mut read = |s: &str| formula::read(s, here, Way::FILE, &known, &mut b.texts).ok();
    let items = read(text).or_else(|| read(&spread(text, &b.sheets)?));
    let items = items.unwrap_or_else(|| {
        vec![Item {
            node: Node::Raw(b.texts.add(text)),
            len: 1,
        }]
    });
    b.formulas.add(&items)
}

/// `SUM(Jan:Mar!B5)` with each sheet by itself: `SUM(Jan!B5,Feb!B5,Mar!B5)`.
fn spread(s: &str, sheets: &[Sheet]) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('!') {
        let (before, after) = (&rest[..i], &rest[i + 1..]);
        let from = match before.strip_suffix('\'') {
            Some(b) => b.rfind('\'')?,
            None => {
                let inside = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | ':');
                before.rfind(|c| !inside(c)).map_or(0, |i| {
                    i + before[i..].chars().next().map_or(1, char::len_utf8)
                })
            }
        };
        let n = after.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '$' | ':')));
        let (cells, next) = after.split_at(n.unwrap_or(after.len()));
        out.push_str(&before[..from]);
        let name = before[from..].trim_matches('\'');
        let place = |n: &str| {
            let same = |s: &Sheet| crate::calc::same_text(&s.name, n);
            sheets.iter().position(same)
        };
        let ends = name
            .split_once(':')
            .and_then(|(a, b)| place(a).zip(place(b)));
        match ends {
            Some((a, b)) => {
                for (k, s) in sheets[a.min(b)..=a.max(b)].iter().enumerate() {
                    out.push_str(if k > 0 { "," } else { "" });
                    formula::write_sheet(&mut out, &s.name);
                    out.push_str(cells);
                }
            }
            None => {
                out.push_str(&before[from..]);
                out.push('!');
                out.push_str(cells);
            }
        }
        rest = next;
    }
    out.push_str(rest);
    (out != s).then_some(out)
}

/// Count what a sheet's other files hold.
fn count_links(zip: &Zip, b: &mut Book, i: usize) -> Result<(), Broken> {
    let id = b.sheets[i].id;
    let links = b.sheets[i].own.links.clone();
    // Where notes are drawn, and the buttons of old, are in one file.
    let has_notes = links.iter().any(|l| l.kind == "comments");
    for l in links {
        let count = |names: &[&str]| -> Result<u32, Broken> {
            let s = match zip.read(&l.to)? {
                Some(d) if !l.outside => xml::decode(d)?,
                _ => return Ok(0),
            };
            let (mut x, mut n) = (Xml::new(&s), 0);
            while let Some(e) = x.next()? {
                n += u32::from(matches!(e, Event::Start(t) if names.contains(&t.name)));
            }
            Ok(n)
        };
        match l.kind.as_str() {
            "drawing" => {
                let charts = count(&["graphicFrame"])?;
                let pictures = count(&["pic"])?;
                let shapes = count(&["sp", "cxnSp"])?;
                b.file.note(What::Chart, id, charts);
                b.file.note(What::Picture, id, pictures);
                b.file.note(What::Shape, id, shapes);
            }
            "comments" => {
                let n = count(&["comment"])?;
                b.file.note(What::Note, id, n);
            }
            "table" => b.file.note(What::Table, id, 1),
            "pivotTable" => b.file.note(What::Pivot, id, 1),
            "ctrlProp" | "control" | "oleObject" => b.file.note(What::Control, id, 1),
            "vmlDrawing" if has_notes => {}
            // Counted in the sheet, or not of its cells.
            "vmlDrawing" | "hyperlink" | "printerSettings" | "image" | "threadedComment"
            | "package" => {}
            other => b.file.note(What::Other(other.into()), id, 1),
        }
    }
    Ok(())
}

/// Keep every part that is not written anew.
fn keep_parts(
    zip: &Zip,
    b: &mut Book,
    path: String,
    top: Vec<Link>,
    mut links: Vec<Link>,
) -> Result<(), Broken> {
    // In what order things were worked out is not true any more.
    let gone = |l: &Link| l.kind == "calcChain";
    let mut anew: Vec<String> = ["[Content_Types].xml".into(), links_name("")].into();
    anew.extend([links_name(&path), path.clone()]);
    for l in &links {
        if gone(l) || matches!(l.kind.as_str(), "styles" | "sharedStrings") {
            anew.push(l.to.clone());
        }
        if l.kind == "vbaProject" {
            b.file.note(What::Macro, 0, 1);
        }
    }
    for s in &b.sheets {
        anew.extend([links_name(&s.own.path), s.own.path.clone()]);
    }
    links.retain(|l| !gone(l));
    for n in zip.names() {
        if !anew.iter().any(|a| a.eq_ignore_ascii_case(n))
            && let Some(r) = zip.raw(n)
        {
            b.file.parts.push((n.into(), r));
        }
    }
    if let Some(d) = zip.read("[Content_Types].xml")? {
        let s = xml::decode(d)?;
        let mut x = Xml::new(&s);
        while let Some(e) = x.next()? {
            let Event::Start(t) = e else { continue };
            let get = |n| t.get(n).unwrap_or_default().into_owned();
            match t.name {
                "Default" => b.file.ends.push((get("Extension"), get("ContentType"))),
                "Override" => {
                    let name = get("PartName");
                    let name = name.trim_start_matches('/');
                    b.file.kinds.push((name.into(), get("ContentType")));
                }
                _ => {}
            }
        }
    }
    (b.file.path, b.file.top, b.file.links) = (path, top, links);
    Ok(())
}

/// The colours of a theme, in the order styles count them.
fn read_theme(s: &str) -> Result<Vec<u32>, Broken> {
    let mut all = Vec::new();
    let mut x = Xml::new(s);
    while let Some(e) = x.next()? {
        let Event::Start(t) = e else { continue };
        if t.name != "clrScheme" {
            continue;
        }
        x.inside(&t, |_, t| {
            let v = match t.name {
                "srgbClr" => t.raw("val"),
                "sysClr" => t.raw("lastClr"),
                _ => return Ok(()),
            };
            all.push(v.and_then(|v| u32::from_str_radix(v, 16).ok()).unwrap_or(0));
            Ok(())
        })?;
        break;
    }
    // Dark and light stand the other way round.
    if all.len() >= 4 {
        all.swap(0, 1);
        all.swap(2, 3);
    }
    Ok(all)
}

/// The colours of before 2007, from number 8.
const OLD: [u32; 56] = [
    0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x800000,
    0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0x9999ff, 0x993366,
    0xffffcc, 0xccffff, 0x660066, 0xff8080, 0x0066cc, 0xccccff, 0x000080, 0xff00ff, 0xffff00,
    0x00ffff, 0x800080, 0x800000, 0x008080, 0x0000ff, 0x00ccff, 0xccffff, 0xccffcc, 0xffff99,
    0x99ccff, 0xff99cc, 0xcc99ff, 0xffcc99, 0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900,
    0xff6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366,
    0x333399, 0x333333,
];

/// None: the colour that is usual there.
fn color(t: &Tag, theme: &[u32]) -> Option<u32> {
    let base = if let Some(c) = t.raw("rgb") {
        u32::from_str_radix(c, 16).ok()? & 0xff_ffff
    } else if let Some(i) = t.int("theme") {
        *theme.get(i as usize)?
    } else {
        match t.int("indexed")? {
            i @ 0..8 => OLD[i as usize],
            i @ 8..64 => OLD[i as usize - 8],
            _ => return None,
        }
    };
    // The usual black of text follows the theme here.
    let tint = t.number("tint").unwrap_or(0.0).clamp(-1.0, 1.0);
    let part = |shift: u32| {
        // Lighter or darker, by part: near what is meant.
        let v = f64::from(base >> shift & 0xff);
        let v = if tint < 0.0 {
            v * (1.0 + tint)
        } else {
            v + (255.0 - v) * tint
        };
        (num::round(v, 0, num::Way::Near) as u32) << shift
    };
    Some(part(16) | part(8) | part(0))
}

#[derive(Clone, Default)]
struct Font {
    name: u16,
    size: u16,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<u32>,
}

/// The looks of a file by their numbers there.
fn read_styles(text: String, theme: &[u32], b: &mut Book) -> Result<Vec<u16>, Broken> {
    let mut kept = Styles::default();
    let s = text.as_str();
    let mut formats: Vec<(u32, u16)> = Vec::new();
    let (mut fonts, mut fills, mut edges) = (Vec::new(), Vec::new(), Vec::new());
    let mut looks = Vec::new();
    let mut many = false;
    let mut x = Xml::new(s);
    while let Some(e) = x.next()? {
        let Event::Start(t) = e else { continue };
        if matches!(t.name, "dxfs" | "cellStyleXfs" | "extLst") {
            x.skip(&t)?;
            continue;
        }
        let tag = x.place();
        let list = |x: &Xml, items: Vec<Range<usize>>| List {
            tag: tag.clone(),
            items,
            end: x.place().start,
        };
        let mut items = Vec::new();
        // The elements of a list, and where they are.
        let mut each = |x: &mut Xml, t: &Tag| {
            let from = x.place().start;
            let mut y = x.clone();
            y.skip(t)?;
            items.push(from..y.place().end);
            Ok::<_, Bad>(())
        };
        match t.name {
            "numFmts" => {
                x.clone().inside(&t, |x, t| each(x, &t))?;
                let mut y = x.clone();
                y.skip(&t)?;
                kept.formats = list(&y, items);
            }
            "numFmt" => {
                let code = t.get("formatCode").unwrap_or_default();
                let id = b
                    .looks
                    .add_format(if code.is_empty() { "General" } else { &code });
                formats.push((t.int("numFmtId").unwrap_or(0), id));
            }
            "fonts" => {
                x.inside(&t, |x, t| {
                    if t.name != "font" {
                        return Ok(());
                    }
                    each(x, &t)?;
                    let mut f = Font::default();
                    let on = |t: &Tag| t.raw("val").is_none_or(xml::yes);
                    x.inside(&t, |_, t| {
                        match t.name {
                            "name" => f.name = b.looks.add_font(&t.get("val").unwrap_or_default()),
                            "sz" => {
                                let v = t.number("val").unwrap_or(11.0).clamp(1.0, 409.0);
                                f.size = num::round(v * 10.0, 0, num::Way::Near) as u16;
                            }
                            "b" => f.bold = on(&t),
                            "i" => f.italic = on(&t),
                            "u" => f.underline = t.raw("val") != Some("none"),
                            "strike" => f.strike = on(&t),
                            // The colour text has by itself is not one.
                            "color" if t.int("theme") == Some(1) && t.raw("tint").is_none() => {}
                            "color" => f.color = color(&t, theme),
                            _ => {}
                        }
                        Ok(())
                    })?;
                    if f.size == 110 {
                        f.size = 0;
                    }
                    fonts.push(f);
                    Ok(())
                })?;
                if !t.empty {
                    kept.fonts = list(&x, items);
                }
            }
            "fills" => {
                x.inside(&t, |x, t| {
                    if t.name != "fill" {
                        return Ok(());
                    }
                    each(x, &t)?;
                    let mut fill = None;
                    let mut solid = false;
                    x.inside(&t, |_, t| {
                        match t.name {
                            "patternFill" => {
                                solid = t.raw("patternType").is_some_and(|p| p != "none");
                            }
                            // The first of a run of colours stands for them all.
                            "stop" => solid = true,
                            "fgColor" | "color" if solid && fill.is_none() => {
                                fill = color(&t, theme)
                            }
                            _ => {}
                        }
                        Ok(())
                    })?;
                    fills.push(fill);
                    Ok(())
                })?;
                if !t.empty {
                    kept.fills = list(&x, items);
                }
            }
            "borders" => {
                x.inside(&t, |x, t| {
                    if t.name != "border" {
                        return Ok(());
                    }
                    each(x, &t)?;
                    let mut e = [Edge::default(); 4];
                    let mut now = None;
                    x.inside(&t, |_, t| {
                        let side = match t.name {
                            "left" | "start" => 0,
                            "right" | "end" => 1,
                            "top" => 2,
                            "bottom" => 3,
                            "color" => {
                                if let Some(i) = now {
                                    let e: &mut Edge = &mut e[i];
                                    e.color = color(&t, theme).filter(|c| *c != 0);
                                }
                                return Ok(());
                            }
                            _ => {
                                now = None;
                                return Ok(());
                            }
                        };
                        now = Some(side);
                        e[side].line = match t.raw("style").unwrap_or("none") {
                            "none" => Line::None,
                            "medium" | "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" => {
                                Line::Medium
                            }
                            "thick" => Line::Thick,
                            "double" => Line::Double,
                            "dashed" | "dotted" | "hair" | "dashDot" | "dashDotDot"
                            | "slantDashDot" => Line::Dashed,
                            _ => Line::Thin,
                        };
                        Ok(())
                    })?;
                    for e in &mut e {
                        if e.line == Line::None {
                            *e = Edge::default();
                        }
                    }
                    edges.push(e);
                    Ok(())
                })?;
                if !t.empty {
                    kept.edges = list(&x, items);
                }
            }
            "cellXfs" => {
                x.inside(&t, |x, t| {
                    if t.name != "xf" {
                        return Ok(());
                    }
                    each(x, &t)?;
                    let of = |n| t.int(n).unwrap_or(0) as usize;
                    let f: Font = fonts.get(of("fontId")).cloned().unwrap_or_default();
                    let id = of("numFmtId") as u32;
                    let own = formats.iter().find(|f| f.0 == id).map(|f| f.1);
                    let format = own.unwrap_or_else(|| {
                        b.looks
                            .add_format(format::standard(id).unwrap_or("General"))
                    });
                    let mut l = Look {
                        format,
                        font: f.name,
                        size: f.size,
                        bold: f.bold,
                        italic: f.italic,
                        underline: f.underline,
                        strike: f.strike,
                        color: f.color,
                        fill: fills.get(of("fillId")).copied().flatten(),
                        edges: edges.get(of("borderId")).copied().unwrap_or_default(),
                        ..Look::default()
                    };
                    x.inside(&t, |_, t| {
                        if t.name != "alignment" {
                            return Ok(());
                        }
                        l.side = match t.raw("horizontal").unwrap_or_default() {
                            "left" => Side::Left,
                            "right" => Side::Right,
                            "center" | "centerContinuous" => Side::Middle,
                            _ => Side::Usual,
                        };
                        l.height = match t.raw("vertical").unwrap_or_default() {
                            "top" => Height::Top,
                            "center" => Height::Middle,
                            _ => Height::Usual,
                        };
                        l.wrap = t.is("wrapText");
                        l.indent = t.int("indent").unwrap_or(0).min(15) as u8;
                        Ok(())
                    })?;
                    if looks.len() >= LOOKS {
                        many = true;
                        return Ok(());
                    }
                    // The first is what cells have that say nothing.
                    let plain = looks.is_empty() && l == Look::default();
                    l.kin = looks.len() as u16 + 1;
                    looks.push(if plain { 0 } else { b.looks.add_new(l) });
                    Ok(())
                })?;
                if !t.empty {
                    kept.looks = list(&x, items);
                }
            }
            _ => {}
        }
    }
    if many {
        return Err(Broken::TooLarge);
    }
    kept.codes = formats;
    kept.ids = looks.clone();
    let lists = [&kept.fonts, &kept.fills, &kept.edges, &kept.looks];
    if lists.iter().all(|l| !l.items.is_empty()) {
        kept.text = text;
        b.file.styles = kept;
    }
    Ok(looks)
}

/// `_x000A_` is a letter XML cannot have.
pub(crate) fn letters(s: &str) -> Option<String> {
    let mut out = String::new();
    let (mut rest, mut any) = (s, false);
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let hex = rest
            .get(2..6)
            .filter(|_| rest.as_bytes().get(6) == Some(&b'_'));
        let c = hex
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| char::from_u32(u32::from_str_radix(h, 16).ok()?));
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[7..];
                any = true;
            }
            None => {
                out.push_str("_x");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    any.then_some(out)
}

/// A text of a cell: its own, or those of its differently written parts.
fn read_text<'a>(x: &mut Xml<'a>, t: &Tag<'a>, out: &mut String) -> Result<(), Bad> {
    out.clear();
    x.inside(t, |x, t| {
        match t.name {
            "t" => out.push_str(&x.text(&t)?),
            // How to pronounce it is not part of it.
            "rPh" => x.skip(&t)?,
            _ => {}
        }
        Ok(())
    })?;
    if let Some(s) = letters(out) {
        *out = s;
    }
    Ok(())
}

/// The text of `si` or `is`; one written in several ways is kept as it is.
fn add_text<'a>(
    x: &mut Xml<'a>,
    t: &Tag<'a>,
    b: &mut Book,
    now: &mut String,
) -> Result<(u32, bool), Bad> {
    let whole = x.clone().whole(t)?;
    read_text(x, t, now)?;
    let inner = whole.find('>').map_or("", |i| &whole[i + 1..]);
    let inner = inner.rfind("</").map_or("", |i| &inner[..i]);
    let plain = !inner.contains("<r>") && !inner.contains("<rPh");
    if plain || now.is_empty() {
        return Ok((b.texts.add(now), false));
    }
    let id = b.texts.add_apart(now);
    b.written.insert(id, inner.into());
    Ok((id, true))
}

fn read_strings(s: &str, b: &mut Book) -> Result<Vec<u32>, Broken> {
    let mut all = Vec::new();
    let mut now = String::new();
    let mut x = Xml::new(s);
    while let Some(e) = x.next()? {
        if let Event::Start(t) = e
            && t.name == "si"
        {
            all.push(add_text(&mut x, &t, b, &mut now)?.0);
        }
    }
    Ok(all)
}

/// Pixels of a file as those here.
fn from_file(v: f64) -> u16 {
    num::round(v * SCALE, 0, num::Way::Near).clamp(1.0, 4000.0) as u16
}

/// What reading a sheet needs of the rest of the file.
struct Reading<'a> {
    looks: &'a [u16],
    strings: &'a [u32],
    theme: &'a [u32],
    from_1904: bool,
}

fn read_sheet(
    s: &str,
    i: usize,
    b: &mut Book,
    file: &Reading,
    left: &mut usize,
) -> Result<(), Broken> {
    let mut cells = Cells::default();
    let mut x = Xml::new(s);
    let mut here = at(0, 0); // the next cell, for files that do not say
    let look = |n: Option<u32>| {
        let id = n.and_then(|n| file.looks.get(n as usize).copied());
        id.unwrap_or(0)
    };
    let mut next = 0; // the next row
    // Empty cells that say nothing of their look have the first, even where
    // their row or column has another.
    let first = b.looks.get(look(Some(0))).clone();
    let plain = b.looks.add(&Look { kin: 1, ..first });
    let mut viewed = false;
    let id = b.sheets[i].id;
    let mut after_merges = false;
    // What rows and columns have when the file says nothing.
    b.sheets[i].row = u32::from(from_file(20.0));
    b.sheets[i].col = u32::from(from_file(64.0));
    while let Some(e) = x.next()? {
        let Event::Start(t) = e else { continue };
        let sheet = &mut b.sheets[i];
        match t.name {
            "worksheet" => sheet.own.root = kept::others(&t, &[]),
            "sheetPr" => sheet.own.pr = kept::others(&t, &[]),
            "tabColor" => {
                sheet.color = color(&t, file.theme);
                sheet.own.tab = Some((sheet.color, x.whole(&t)?.into()));
            }
            "outlinePr" | "pageSetUpPr" => sheet.own.pr_kids.push_str(x.whole(&t)?),
            "sheetView" => {
                // Only the first window on it.
                if !viewed {
                    viewed = true;
                    sheet.rtl = t.is("rightToLeft");
                    sheet.grid = t.raw("showGridLines").is_none_or(xml::yes);
                    let known = [
                        "rightToLeft",
                        "showGridLines",
                        "tabSelected",
                        "topLeftCell",
                        "workbookViewId",
                    ];
                    sheet.own.view = kept::others(&t, &known);
                    x.inside(&t, |_, t| {
                        if t.name == "pane"
                            && t.raw("state").is_some_and(|s| s.starts_with("frozen"))
                        {
                            let n = |n| t.number(n).unwrap_or(0.0).clamp(0.0, 1000.0) as u32;
                            sheet.frozen = at(n("ySplit"), n("xSplit"));
                        }
                        Ok(())
                    })?;
                } else {
                    x.skip(&t)?;
                }
            }
            "sheetFormatPr" => {
                if let Some(h) = t.number("defaultRowHeight") {
                    sheet.row = from_file(h / 0.75).into();
                }
                // Of digits alone, a column has 5 pixels beside them, and is
                // a multiple of 8.
                let digits = t.number("baseColWidth").unwrap_or(8.0) * DIGIT + 5.0;
                let base = num::ceil(digits / 8.0) * 8.0;
                let w = t.number("defaultColWidth").map_or(base, |w| w * DIGIT);
                sheet.col = from_file(w).into();
                sheet.own.format = Some((kept::others(&t, &[]), sheet.row, sheet.col));
            }
            "col" => {
                let (Some(from), Some(to)) = (t.int("min"), t.int("max")) else {
                    continue;
                };
                if from == 0 || from > to || to > COLS {
                    continue;
                }
                let size = t.number("width").map_or(0, |w| from_file(w * DIGIT));
                if let Some(w) = t.raw("width").filter(|_| size > 0) {
                    let all = &mut sheet.own.widths;
                    all.entry(size).or_insert_with(|| w.into());
                }
                let size = if u32::from(size) == sheet.col {
                    0
                } else {
                    size
                };
                let (style, hidden) = (look(t.int("style")), t.is("hidden"));
                let (level, folded) = (t.int("outlineLevel").unwrap_or(0), t.is("collapsed"));
                sheet.cols.change(from - 1, to - 1, |r| {
                    (r.size, r.look, r.hidden) = (size, style, hidden);
                    r.chosen = size != 0;
                    (r.level, r.folded) = (level.min(7) as u8, folded);
                });
            }
            "row" => {
                let row = t.int("r").map_or(next, |r| r.wrapping_sub(1));
                if row >= ROWS {
                    return Err(Broken::Damaged);
                }
                here = at(row, 0);
                next = row + 1;
                cells.arrays.retain(|a| a.r1 >= row);
                let size = t.number("ht").map_or(0, |h| from_file(h / 0.75));
                if let Some(h) = t.raw("ht").filter(|_| size > 0) {
                    let all = &mut sheet.own.heights;
                    all.entry(size).or_insert_with(|| h.into());
                }
                let size = if u32::from(size) == sheet.row {
                    0
                } else {
                    size
                };
                let style = if t.is("customFormat") {
                    look(t.int("s"))
                } else {
                    0
                };
                let (hidden, chosen) = (t.is("hidden"), t.is("customHeight"));
                let level = t.int("outlineLevel").unwrap_or(0).min(7) as u8;
                let folded = t.is("collapsed");
                if size != 0 || style != 0 || hidden || chosen || level != 0 || folded {
                    sheet.rows.change(row, row, |r| {
                        (r.size, r.look, r.hidden, r.chosen) = (size, style, hidden, chosen);
                        (r.level, r.folded) = (level, folded);
                    });
                }
            }
            "c" => {
                if let Some(p) = t.raw("r") {
                    here = refs::read(p).ok_or(Broken::Damaged)?;
                }
                if here.row >= ROWS || here.col >= COLS {
                    return Err(Broken::Damaged);
                }
                *left = left.checked_sub(1).ok_or(Broken::TooLarge)?;
                let mut style = look(Some(t.int("s").unwrap_or(0)));
                let c = read_cell(&mut x, &t, here, b, i, file, &mut cells)?;
                if style == 0 && c.is_empty() && b.sheets[i].line_look(here) != 0 {
                    style = plain;
                }
                let mut c = Cell { look: style, ..c };
                if file.from_1904
                    && let Value::Num(v) = &mut c.value
                    && b.looks.format(b.looks.get(style).format).has_day()
                {
                    *v += 1462.0;
                }
                b.sheets[i].set(here, c);
                here.col += 1;
            }
            "sheetData" | "sheetViews" | "cols" => {}
            // Said anew.
            "dimension" => x.skip(&t)?,
            "mergeCells" => {
                x.inside(&t, |_, t| {
                    let a = t.raw("ref").and_then(kept::area).ok_or(Bad)?;
                    if !a.is_one() {
                        sheet.merges.push(a);
                    }
                    Ok(())
                })?;
                after_merges = true;
            }
            name => {
                if matches!(
                    name,
                    "phoneticPr" | "conditionalFormatting" | "dataValidations"
                ) || AFTER.contains(&name)
                {
                    after_merges = true;
                }
                if name == "autoFilter" {
                    sheet.own.filter = t.raw("ref").and_then(kept::area);
                }
                let whole = x.whole(&t)?;
                sheet.own.kids.push((after_merges, whole.into()));
                count_kid(whole, name, id, b)?;
            }
        }
    }
    // Two that share a cell are not two.
    let m = core::mem::take(&mut b.sheets[i].merges);
    b.sheets[i].merges = crate::sheet::apart(m);
    Ok(())
}

/// Elements that come after the merged cells of a sheet.
const AFTER: [&str; 24] = [
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
    "singleXmlCells",
    "AlternateContent",
    "legacyDrawingHeaderFooter",
];

/// Note what an element after a sheet's cells is about.
fn count_kid(whole: &str, name: &str, id: u16, b: &mut Book) -> Result<(), Bad> {
    let count = |names: &[&str]| -> Result<u32, Bad> {
        let (mut x, mut n) = (Xml::new(whole), 0);
        while let Some(e) = x.next()? {
            n += u32::from(matches!(e, Event::Start(t) if names.contains(&t.name)));
        }
        Ok(n)
    };
    let (what, n) = match name {
        "conditionalFormatting" => (What::Rule, 1),
        "dataValidations" => (What::Check, count(&["dataValidation"])?),
        "hyperlinks" => (What::Link, count(&["hyperlink"])?),
        "autoFilter" => (What::Filter, 1),
        "sheetProtection" => (What::Closed, 1),
        "extLst" => {
            // Newer things: each of its own kind.
            for (names, what) in [
                (&["sparkline"][..], What::Sparkline),
                (&["dataValidation"], What::Check),
                (&["conditionalFormatting"], What::Rule),
                (&["slicer", "timelineRef"], What::Control),
            ] {
                let n = count(names)?;
                b.file.note(what, id, n);
            }
            return Ok(());
        }
        "controls" | "oleObjects" => return Ok(()), // counted by their files
        "AlternateContent" => (
            What::Control,
            u32::from(count(&["control", "oleObject"])? > 0),
        ),
        // How it is printed, and what is not of the cells; tables, notes and
        // drawings are counted by their files.
        n if AFTER.contains(&n) => return Ok(()),
        "sheetCalcPr" | "protectedRanges" | "sortState" | "dataConsolidate" | "phoneticPr"
        | "customSheetViews" | "scenarios" => return Ok(()),
        other => (What::Other(other.into()), 1),
    };
    b.file.note(what, id, n);
    Ok(())
}

/// What cells need of those before them.
#[derive(Default)]
struct Cells {
    /// Formulas for many cells, by their numbers.
    shared: Vec<(u32, u32)>,
    /// Cells one formula fills, that go on.
    arrays: Vec<Area>,
    text: String,
}

fn read_cell<'a>(
    x: &mut Xml<'a>,
    t: &Tag<'a>,
    here: At,
    b: &mut Book,
    sheet: usize,
    file: &Reading,
    cells: &mut Cells,
) -> Result<Cell, Broken> {
    let id = b.sheets[sheet].id;
    let mut c = Cell::default();
    let kind = t.raw("t").unwrap_or("n");
    let mut value = None;
    let mut inline = None;
    x.inside(t, |x, t| {
        match t.name {
            "v" => value = Some(x.text(&t)?),
            "is" => {
                let (n, written) = add_text(x, &t, b, &mut cells.text)?;
                b.file.note(What::Written, id, written.into());
                inline = Some(n);
            }
            "f" => {
                let group = t.int("si").filter(|_| t.raw("t") == Some("shared"));
                let f = x.text(&t)?;
                let kind = t.raw("t").unwrap_or_default();
                let area = t.raw("ref").and_then(kept::area);
                let area = area.filter(|a| !a.is_one() && a.first() == here);
                if let Some(a) = area.filter(|_| matches!(kind, "dataTable" | "array")) {
                    // One formula fills many cells, or a table of "what if":
                    // kept with all it says of itself.
                    let said = b
                        .texts
                        .add(&alloc::format!("{{{}}}", kept::others(&t, &[])));
                    let mut ours = kind == "array" && a.count() <= FILLED;
                    let mut items = if kind == "array" {
                        let f = add_formula(b, &f, here);
                        ours &= !b.formulas.is_strange(f);
                        b.formulas.get(f).to_vec()
                    } else {
                        // It needs the cells it tries values in, and those
                        // at its head.
                        let around = Area {
                            r0: a.r0.saturating_sub(1),
                            c0: a.c0.saturating_sub(1),
                            ..a
                        };
                        let of = |a: Area| {
                            let end = |p| Ref::to(0, here, p, true, true);
                            Item {
                                node: Node::Area(end(a.first()), end(a.last())),
                                len: 1,
                            }
                        };
                        let tried = ["r1", "r2"].map(|n| t.raw(n).and_then(kept::area));
                        let mut items = vec![of(around)];
                        for a in tried.into_iter().flatten() {
                            items.push(of(a));
                            let len = items.len() as u16;
                            let node = Node::Op(formula::Op::Join);
                            items.push(Item { node, len: len + 1 });
                        }
                        items
                    };
                    if items.is_empty() || items.len() > 60_000 {
                        return Ok(());
                    }
                    let len = items.len() as u16 + 1;
                    let node = Node::Unknown(said, 1);
                    items.push(Item { node, len });
                    c.formula = b.formulas.add(&items);
                    if !ours {
                        b.file.note(What::Array, id, 1);
                    }
                    let own = &mut b.sheets[sheet].own.arrays;
                    if own.len() < ARRAYS {
                        own.push(a);
                        cells.arrays.push(a);
                    }
                    return Ok(());
                }
                if f.trim().is_empty() {
                    let of = |g: u32| cells.shared.iter().rev().find(|s| s.0 == g).map(|s| s.1);
                    c.formula = group.and_then(of).unwrap_or(0);
                    return Ok(());
                }
                c.formula = add_formula(b, &f, here);
                if b.formulas.is_strange(c.formula) {
                    b.file.note(What::Function, id, 1);
                }
                if let Some(g) = group {
                    cells.shared.push((g, c.formula));
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    if c.formula == 0
        && let Some(a) = cells.arrays.iter().find(|a| a.has(here))
    {
        // One of the cells filled: it goes with the first.
        let first = Node::Ref(Ref::to(0, here, a.first(), true, true));
        let said = Node::Unknown(b.texts.add("{}"), 1);
        let items = [(first, 1), (said, 2)].map(|(node, len)| Item { node, len });
        c.formula = b.formulas.add(&items);
    }
    if let Some(t) = inline {
        c.value = Value::Text(t);
    }
    let Some(v) = value else {
        return Ok(c);
    };
    let v = v.as_ref();
    c.value = match kind {
        "s" => {
            let n = v.trim().parse::<usize>().ok();
            let n = *n.and_then(|i| file.strings.get(i)).ok_or(Broken::Damaged)?;
            b.file
                .note(What::Written, id, b.written.contains_key(&n).into());
            Value::Text(n)
        }
        "str" | "inlineStr" => {
            let own = letters(v);
            Value::Text(b.texts.add(own.as_deref().unwrap_or(v)))
        }
        "b" => Value::Bool(xml::yes(v)),
        "e" => Value::Error(Error::read(v.trim()).unwrap_or(Error::Value)),
        "d" => {
            let d = crate::input::date_time(v.trim_end_matches('Z'), 2000);
            d.map_or(Value::Empty, |d| Value::Num(d.0))
        }
        _ if v.trim().is_empty() => Value::Empty,
        _ => {
            let n: f64 = v.trim().parse().map_err(|_| Broken::Damaged)?;
            if n.is_finite() {
                Value::Num(n)
            } else {
                Value::Error(Error::Num)
            }
        }
    };
    Ok(c)
}
