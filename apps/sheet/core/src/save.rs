// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Writing `.xlsx` files. A book that came from a file goes back into it:
//! only its cells, looks and names are written anew, and the rest stays as
//! it was, with the places in it that have moved.

use crate::book::Book;
use crate::format;
use crate::formula::{self, Node, Way};
use crate::kept::{self, Link, List, Now, quoted};
use crate::look::{Edge, Height, Line, Look, Side};
use crate::refs::{self, Area, At, ROWS, at};
use crate::sheet::{Axis, Cell, Error, Value};
use crate::xlsx::{DIGIT, SCALE, links_name, read_links};
use crate::xml::{self, Event, Xml};
use crate::zip::{Pack, Raw};
use alloc::borrow::Cow;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;
use core::ops::Range;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACK: &str = "http://schemas.openxmlformats.org/package/2006";
const KIND: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// A text, so that `_x0041_` stays what it is.
fn put_text(out: &mut String, s: &str) {
    let mut rest = s;
    while let Some(i) = rest.find("_x") {
        let hex = rest.as_bytes().get(i + 2..i + 6);
        let like = rest.as_bytes().get(i + 6) == Some(&b'_')
            && hex.is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
        xml::put(out, &rest[..i]);
        out.push_str(if like { "_x005F_x" } else { "_x" });
        rest = &rest[i + 2..];
    }
    xml::put(out, rest);
}

/// Where the cells a file names are now.
pub struct Places<'a> {
    b: &'a Book,
    /// The sheet they are named in.
    own: Option<usize>,
}

impl<'a> Places<'a> {
    pub fn new(b: &'a Book, own: Option<usize>) -> Places<'a> {
        Places { b, own }
    }

    /// The sheet the file calls so; none if there is none any more.
    pub fn sheet(&self, name: &str) -> Option<usize> {
        self.called(name)?
    }

    fn called(&self, name: &str) -> Option<Option<usize>> {
        let mut all = self.b.file.sheets.iter();
        let same = |s: &&(String, u16)| crate::calc::same_text(&s.0, name);
        all.find(same).map(|s| self.b.place(s.1))
    }
}

impl Now for Places<'_> {
    fn name(&self, sheet: Option<&str>) -> Option<Option<String>> {
        let Some(n) = sheet else {
            return Some(None);
        };
        match self.called(n) {
            // Of another file.
            None => Some(Some(n.into())),
            Some(None) => None,
            Some(Some(i)) => Some(Some(self.b.sheets[i].name.clone())),
        }
    }

    fn place(&self, sheet: Option<&str>, a: Area) -> Option<Area> {
        let i = match sheet {
            None => self.own,
            Some(n) => self.called(n).flatten(),
        };
        i.map_or(Some(a), |i| self.b.sheets[i].own.after(a))
    }

    fn line(&self, down: bool, l: u32) -> u32 {
        self.own
            .map_or(l, |i| self.b.sheets[i].own.line_after(down, l))
    }
}

/// What is written of the file, and by what names.
struct Out<'a> {
    b: &'a Book,
    zip: Pack,
    /// The names of parts taken, in small letters.
    taken: BTreeSet<String>,
    /// The kinds of the parts written anew.
    kinds: Vec<(String, &'static str)>,
    /// What marks elements, and links, as a workbook's.
    main: String,
    links: String,
}

impl Out<'_> {
    fn add(&mut self, path: &str, body: &str) {
        self.zip.add(path, [HEAD, body].concat().as_bytes());
    }

    /// `start`, a number and `.xml`, that is no part's name yet.
    fn new_path(&mut self, start: &str) -> String {
        let name = |n: u32| alloc::format!("{start}{n}.xml");
        let free = |p: &String| !self.taken.contains(&p.to_lowercase());
        let p = (1..).map(name).find(free).unwrap_or_default();
        self.taken.insert(p.to_lowercase());
        p
    }

    fn links_part(&mut self, path: &str, links: &[Link]) {
        let mut s = alloc::format!("<Relationships xmlns=\"{PACK}/relationships\">");
        for l in links {
            let _ = write!(
                s,
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{}/>",
                quoted(&l.id),
                quoted(&l.full),
                quoted(&l.written),
                if l.outside {
                    " TargetMode=\"External\""
                } else {
                    ""
                }
            );
        }
        s.push_str("</Relationships>");
        self.add(&links_name(path), &s);
    }

    fn link(&self, id: String, kind: &str, to: &str, folder: &str) -> Link {
        let near = to.strip_prefix(folder).and_then(|t| t.strip_prefix('/'));
        Link {
            id,
            kind: kind.into(),
            full: alloc::format!("{}/{kind}", self.links),
            to: to.into(),
            written: near.map_or_else(|| alloc::format!("/{to}"), String::from),
            outside: false,
        }
    }
}

/// The first `rId1`, `rId2`… that `links` has not.
fn new_link(links: &[Link], used: &BTreeSet<String>) -> String {
    let name = |n: u32| alloc::format!("rId{n}");
    let free = |id: &String| !used.contains(id) && links.iter().all(|l| l.id != *id);
    (1..).map(name).find(free).unwrap_or_default()
}

/// How a sheet is written: where, its number, and its link in the book.
struct Tab {
    path: String,
    number: u32,
    link: String,
}

/// The book as a file.
pub fn write(b: &Book) -> Vec<u8> {
    let f = &b.file;
    let first = f.links.iter().find(|l| l.kind == "worksheet");
    let plain = |s: &&str| {
        s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b":/.-_".contains(&c))
    };
    let base = first
        .and_then(|l| l.full.strip_suffix("/worksheet"))
        .filter(plain);
    let mut o = Out {
        b,
        zip: Pack::default(),
        taken: f.parts.iter().map(|p| p.0.to_lowercase()).collect(),
        kinds: Vec::new(),
        main: kept::said(&f.root, "xmlns").unwrap_or(MAIN).into(),
        links: base.unwrap_or(LINKS).into(),
    };
    let path = if f.is_none() {
        "xl/workbook.xml"
    } else {
        &f.path
    };
    let folder = path.rsplit_once('/').map_or("", |p| p.0);
    let inside = |name: &str| {
        let sep = if folder.is_empty() { "" } else { "/" };
        alloc::format!("{folder}{sep}{name}")
    };
    o.taken.insert(path.to_lowercase());
    // The book's links: those it had, but to sheets.
    let sheets: Vec<&str> = f
        .links
        .iter()
        .filter(|l| l.kind == "worksheet")
        .map(|l| l.id.as_str())
        .collect();
    let mut links: Vec<Link> = f
        .links
        .iter()
        .filter(|l| !sheets.contains(&l.id.as_str()))
        .cloned()
        .collect();
    let mut tabs = Vec::new();
    let mut used: BTreeSet<String> = b.sheets.iter().map(|s| s.own.link.clone()).collect();
    let mut numbers: BTreeSet<u32> = b.sheets.iter().map(|s| s.own.number).collect();
    for l in &f.others {
        numbers.extend(kept::said(&l.1, "sheetId").and_then(|n| n.parse::<u32>().ok()));
        // A link it names may be missing: no new one takes its place.
        let tag = alloc::format!("<s{}/>", l.1);
        if let Ok(Some(Event::Start(t))) = Xml::new(&tag).next() {
            used.extend(t.relation().map(String::from));
        }
    }
    for s in &b.sheets {
        o.taken.insert(s.own.path.to_lowercase());
    }
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut sheet_links = Vec::new();
    for s in &b.sheets {
        // Two sheets of one part, in a damaged file, are two from now on.
        let own = !s.own.path.is_empty() && done.insert(&s.own.path);
        let was = f.links.iter().find(|l| own && l.id == s.own.link);
        let path = if own {
            s.own.path.clone()
        } else {
            o.new_path(&inside("worksheets/sheet"))
        };
        let link = match was {
            Some(l) => l.clone(),
            None => {
                let id = new_link(&f.links, &used);
                o.link(id, "worksheet", &path, folder)
            }
        };
        used.insert(link.id.clone());
        let number = if own && s.own.number > 0 {
            s.own.number
        } else {
            let n = (1..).find(|n| !numbers.contains(n)).unwrap_or(1);
            numbers.insert(n);
            n
        };
        o.kinds.push((path.clone(), "worksheet+xml"));
        tabs.push(Tab {
            path,
            number,
            link: link.id.clone(),
        });
        sheet_links.push(link);
    }
    links.splice(0..0, sheet_links);
    let mut own_part = |o: &mut Out, kind: &str, name: &str, what: &'static str| {
        let was = links.iter().find(|l| l.kind == kind && !l.outside);
        let path = was.map(|l| l.to.clone()).unwrap_or_else(|| {
            let path = inside(name);
            let path = if o.taken.contains(&path.to_lowercase()) {
                o.new_path(path.trim_end_matches(".xml"))
            } else {
                path
            };
            let id = new_link(&links, &used);
            links.push(o.link(id, kind, &path, folder));
            path
        });
        o.taken.insert(path.to_lowercase());
        o.kinds.push((path.clone(), what));
        path
    };
    let styles_path = own_part(&mut o, "styles", "styles.xml", "styles+xml");
    let strings_path = own_part(
        &mut o,
        "sharedStrings",
        "sharedStrings.xml",
        "sharedStrings+xml",
    );
    o.kinds.push((path.into(), "sheet.main+xml"));

    let others = walk(b, &tabs);
    write_kinds(&mut o, &others);
    if f.is_none() {
        let top = [Link {
            written: path.into(),
            ..o.link("rId1".into(), "officeDocument", path, "")
        }];
        o.links_part("", &top);
    } else {
        o.links_part("", &f.top);
    }
    write_book(&mut o, path, &tabs);
    o.links_part(path, &links);
    let (styles, looks) = if f.styles.text.is_empty() {
        let all = (0..b.looks.all().len() as u32).collect();
        ([HEAD, &new_styles(b)].concat(), all)
    } else {
        old_styles(b)
    };
    o.zip.add(&styles_path, styles.as_bytes());

    let mut strings = Strings {
        by_id: vec![u32::MAX; b.texts.count()],
        list: Vec::new(),
        used: 0,
    };
    let changed = has_moved(b);
    let mut s = String::new();
    for (i, t) in tabs.iter().enumerate() {
        s.clear();
        write_sheet(&mut o, &mut s, i, &mut strings, &looks, changed);
        o.add(&t.path, &s);
        let own = &b.sheets[i].own;
        // Tables that are none any more are not linked.
        let lost = |l: &&Link| l.kind != "table" || !is_lost(b, &l.to);
        let links: Vec<Link> = own.links.iter().filter(lost).cloned().collect();
        if !links.is_empty() {
            o.links_part(&t.path, &links);
        }
    }
    s.clear();
    let _ = write!(
        s,
        "<sst xmlns=\"{}\" count=\"{}\" uniqueCount=\"{}\">",
        o.main,
        strings.used,
        strings.list.len()
    );
    for t in &strings.list {
        if let Some(w) = b.written.get(t) {
            let _ = write!(s, "<si>{w}</si>");
            continue;
        }
        let t = b.texts.get(*t);
        s.push_str("<si><t");
        s.push_str(spaces(t));
        s.push('>');
        put_text(&mut s, t);
        s.push_str("</t></si>");
    }
    s.push_str("</sst>");
    o.add(&strings_path, &s);
    for (path, raw, own) in others {
        let new = if changed {
            told(b, path, raw, own)
        } else {
            None
        };
        match new {
            Some(new) => o.zip.add(path, new.as_bytes()),
            None => o.zip.add_raw(path, raw),
        }
    }
    o.zip.finish()
}

fn is_lost(b: &Book, path: &str) -> bool {
    let mut tables = b.file.tables.iter();
    tables.any(|t| t.path == path && t.now.is_none())
}

/// Whether places in the file's other parts may not be true any more.
fn has_moved(b: &Book) -> bool {
    let f = &b.file;
    let same = |(name, id): &(String, u16)| {
        let now = b.place(*id).map(|i| &b.sheets[i].name);
        now == Some(name)
    };
    // Heads of tables are words of cells.
    !f.sheets.iter().all(same)
        || !f.tables.is_empty()
        || b.sheets.iter().any(|s| !s.own.moves.is_empty())
}

/// The parts of the file that go back into it, each with the sheet it is of:
/// all but those of sheets and tables that are no more.
fn walk<'a>(b: &'a Book, tabs: &[Tab]) -> Vec<(&'a str, &'a Raw, Option<usize>)> {
    let f = &b.file;
    let parts: BTreeMap<String, &(String, Raw)> =
        f.parts.iter().map(|p| (p.0.to_lowercase(), p)).collect();
    let mut found: BTreeMap<String, Option<usize>> = BTreeMap::new();
    let mut todo: Vec<(String, Option<usize>)> = Vec::new();
    let from = |links: &[Link], own: Option<usize>, todo: &mut Vec<(String, Option<usize>)>| {
        for l in links.iter().filter(|l| !l.outside) {
            let gone = l.kind == "table" && is_lost(b, &l.to);
            if !gone {
                todo.push((l.to.to_lowercase(), own));
            }
        }
    };
    from(&f.top, None, &mut todo);
    from(&f.links, None, &mut todo);
    for (i, _) in tabs.iter().enumerate() {
        from(&b.sheets[i].own.links, Some(i), &mut todo);
    }
    while let Some((path, own)) = todo.pop() {
        if found.contains_key(&path) {
            continue;
        }
        let Some(p) = parts.get(&path) else { continue };
        let links = links_name(&p.0).to_lowercase();
        if let Some(l) = parts.get(&links) {
            let l = read_links(l.1.open(), &p.0).unwrap_or_default();
            from(&l, own, &mut todo);
            found.insert(links, None);
        }
        found.insert(path, own);
    }
    // What nothing names stays, unless what named it is gone.
    let all =
        f.sheets.iter().all(|s| b.place(s.1).is_some()) && f.tables.iter().all(|t| t.now.is_some());
    let own = |p: &'a (String, Raw)| {
        let own = found.get(&p.0.to_lowercase());
        (all || own.is_some()).then(|| (p.0.as_str(), &p.1, own.copied().flatten()))
    };
    f.parts.iter().filter_map(own).collect()
}

/// A part with the places of now; none if it is as it was, or no text.
fn told(b: &Book, path: &str, raw: &Raw, own: Option<usize>) -> Option<String> {
    let end = path.rsplit_once('.')?.1.to_ascii_lowercase();
    if !matches!(end.as_str(), "xml" | "vml") {
        return None;
    }
    let s = xml::decode(raw.open()?).ok()?;
    let places = Places::new(b, own);
    let table = b.file.tables.iter().find(|t| t.path == path);
    let new = match table {
        Some(t) => t.write(&s, &places)?,
        None => kept::retell(&s, &places).ok()??,
    };
    (new != s).then_some(new)
}

/// What kind each part is.
fn write_kinds(o: &mut Out, others: &[(&str, &Raw, Option<usize>)]) {
    let f = &o.b.file;
    let mut s = alloc::format!("<Types xmlns=\"{PACK}/content-types\">");
    let mut ends = f.ends.clone();
    for (end, kind) in [
        (
            "rels",
            "application/vnd.openxmlformats-package.relationships+xml",
        ),
        ("xml", "application/xml"),
    ] {
        if !ends.iter().any(|e| e.0.eq_ignore_ascii_case(end)) {
            ends.push((end.into(), kind.into()));
        }
    }
    for (end, kind) in ends {
        let (end, kind) = (quoted(&end), quoted(&kind));
        let _ = write!(s, "<Default Extension=\"{end}\" ContentType=\"{kind}\"/>");
    }
    let there: BTreeSet<String> = others
        .iter()
        .map(|p| p.0.to_lowercase())
        .chain(o.kinds.iter().map(|k| k.0.to_lowercase()))
        .collect();
    let mut said = BTreeSet::new();
    let mut put = |s: &mut String, name: &str, kind: &str| {
        if said.insert(name.to_lowercase()) {
            let (name, kind) = (quoted(name), quoted(kind));
            let _ = write!(s, "<Override PartName=\"/{name}\" ContentType=\"{kind}\"/>");
        }
    };
    for (name, kind) in &f.kinds {
        if there.contains(&name.to_lowercase()) {
            put(&mut s, name, kind);
        }
    }
    for (name, kind) in &o.kinds {
        put(&mut s, name, &alloc::format!("{KIND}.{kind}"));
    }
    s.push_str("</Types>");
    o.add("[Content_Types].xml", &s);
}

/// The part that is about the book as a whole.
fn write_book(o: &mut Out, path: &str, tabs: &[Tab]) {
    let (b, f) = (o.b, &o.b.file);
    let mut s = String::from("<workbook");
    let mut root = f.root.clone();
    if f.is_none() {
        let _ = write!(root, " xmlns=\"{}\" xmlns:r=\"{}\"", o.main, o.links);
    }
    let mark = match kept::mark_of(&root, &o.links) {
        Some(m) => String::from(m),
        None => {
            let m = if root.contains(" xmlns:r=") {
                "links"
            } else {
                "r"
            };
            let _ = write!(root, " xmlns:{m}=\"{}\"", o.links);
            m.into()
        }
    };
    // The tabs, those that are no tables among them.
    let mut order: Vec<Result<usize, &str>> = Vec::new();
    let after = |id: Option<u16>| {
        let of = move |o: &&(u16, String)| b.place(o.0).is_some().then_some(o.0) == id;
        f.others.iter().filter(of).map(|o| Err(o.1.as_str()))
    };
    order.extend(after(None));
    for (i, s) in b.sheets.iter().enumerate() {
        order.push(Ok(i));
        order.extend(after(Some(s.id)));
    }
    let tab_of = |i: usize| order.iter().position(|o| *o == Ok(i)).unwrap_or(0);
    let _ = write!(
        s,
        "{root}>{}<workbookPr{}/>{}<bookViews><workbookView{} activeTab=\"{}\"/></bookViews><sheets>",
        f.said[0],
        f.pr,
        f.said[1],
        f.view,
        tab_of(b.active.min(b.sheets.len() - 1))
    );
    for t in &order {
        match t {
            Err(said) => {
                let _ = write!(s, "<sheet{said}/>");
            }
            Ok(i) => {
                let (sheet, t) = (&b.sheets[*i], &tabs[*i]);
                let _ = write!(
                    s,
                    "<sheet name=\"{}\" sheetId=\"{}\"{} {mark}:id=\"{}\"/>",
                    quoted(&sheet.name),
                    t.number,
                    if sheet.hidden {
                        " state=\"hidden\""
                    } else {
                        ""
                    },
                    quoted(&t.link)
                );
            }
        }
    }
    let _ = write!(s, "</sheets>{}", f.said[2]);
    let mut names = String::new();
    for d in &b.names {
        let own = match d.sheet {
            0 => None,
            id => match b.place(id) {
                Some(i) => Some(i),
                None => continue,
            },
        };
        let _ = write!(names, "<definedName name=\"{}\"", quoted(&d.name));
        if let Some(i) = own {
            let _ = write!(names, " localSheetId=\"{}\"", tab_of(i));
        }
        let mut text = b.formula(d.formula, at(0, 0), Way::FILE);
        if matches!(b.formulas.get(d.formula), [i] if matches!(i.node, Node::Raw(_))) {
            text = kept::retold(&text, &Places::new(b, own));
        }
        let _ = write!(names, "{}>", d.rest);
        xml::put(&mut names, &text);
        names.push_str("</definedName>");
    }
    if !names.is_empty() {
        let _ = write!(s, "<definedNames>{names}</definedNames>");
    }
    // Worked out again when opened: programs differ in small things.
    let _ = write!(
        s,
        "<calcPr{} fullCalcOnLoad=\"1\"/>{}</workbook>",
        f.calc, f.said[3]
    );
    o.add(path, &s);
}

/// Spaces at a text's ends are part of it.
fn spaces(t: &str) -> &'static str {
    let edge = |c: char| c.is_whitespace();
    if t.starts_with(edge) || t.ends_with(edge) {
        " xml:space=\"preserve\""
    } else {
        ""
    }
}

struct Strings {
    /// The number in the file of each text of the book.
    by_id: Vec<u32>,
    list: Vec<u32>,
    used: u32,
}

/// The looks of a book that comes from no file, by their numbers here.
fn new_styles(b: &Book) -> String {
    let looks = b.looks.all();
    let mut s = String::new();
    let _ = write!(s, "<styleSheet xmlns=\"{MAIN}\">");
    // Formats: those files know by a number, and the others from 164.
    let codes: Vec<&str> = b.looks.formats().collect();
    let known: Vec<Option<u32>> = codes
        .iter()
        .map(|c| (0..50).find(|id| *id != 14 && format::standard(*id) == Some(c)))
        .collect();
    let own = known.iter().filter(|k| k.is_none()).count();
    if own > 0 {
        let _ = write!(s, "<numFmts count=\"{own}\">");
        for (i, c) in codes.iter().enumerate().filter(|c| known[c.0].is_none()) {
            let _ = write!(s, "<numFmt numFmtId=\"{}\" formatCode=\"", 164 + i);
            s.push_str(&kept::quoted(c));
            s.push_str("\"/>");
        }
        s.push_str("</numFmts>");
    }
    let mut fonts: Vec<Look> = Vec::new();
    let mut fills: Vec<Option<u32>> = vec![None, None];
    let mut edges = vec![[Edge::default(); 4]];
    let mut rows = Vec::new();
    for l in looks {
        let f = Look {
            font: l.font,
            size: l.size,
            bold: l.bold,
            italic: l.italic,
            underline: l.underline,
            strike: l.strike,
            color: l.color,
            ..Look::default()
        };
        let font = place(&mut fonts, f);
        let fill = if l.fill.is_none() {
            0
        } else {
            place(&mut fills, l.fill)
        };
        rows.push((font, fill, place(&mut edges, l.edges)));
    }
    let _ = write!(s, "<fonts count=\"{}\">", fonts.len());
    for f in &fonts {
        s.push_str(&font(
            b,
            "<font/>",
            &Look {
                size: 1,
                ..Look::default()
            },
            f,
        ));
    }
    let _ = write!(s, "</fonts><fills count=\"{}\">", fills.len());
    for (i, f) in fills.iter().enumerate() {
        // The second is always this one.
        let _ = match f {
            Some(c) => write!(s, "{}", solid(*c)),
            None => write!(
                s,
                "<fill><patternFill patternType=\"{}\"/></fill>",
                if i == 1 { "gray125" } else { "none" }
            ),
        };
    }
    let _ = write!(s, "</fills><borders count=\"{}\">", edges.len());
    for e in &edges {
        s.push_str("<border>");
        for (e, name) in e.iter().zip(["left", "right", "top", "bottom"]) {
            s.push_str(&edge_of(*e, name));
        }
        s.push_str("<diagonal/></border>");
    }
    let _ = write!(
        s,
        "</borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">",
        looks.len()
    );
    for (l, (font, fill, edge)) in looks.iter().zip(&rows) {
        let i = usize::from(l.format);
        let id = known.get(i).copied().flatten().unwrap_or(164 + i as u32);
        let _ = write!(
            s,
            "<xf numFmtId=\"{id}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{edge}\" xfId=\"0\""
        );
        for (on, what) in [
            (id != 0, "NumberFormat"),
            (*font != 0, "Font"),
            (*fill != 0, "Fill"),
            (*edge != 0, "Border"),
        ] {
            if on {
                let _ = write!(s, " apply{what}=\"1\"");
            }
        }
        match alignment(l, None) {
            Some(a) => {
                let _ = write!(s, " applyAlignment=\"1\">{a}</xf>");
            }
            None => s.push_str("/>"),
        }
    }
    s.push_str("</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>");
    s
}

fn place<T: PartialEq>(all: &mut Vec<T>, v: T) -> usize {
    all.iter().position(|x| *x == v).unwrap_or_else(|| {
        all.push(v);
        all.len() - 1
    })
}

/// The elements right inside one: their names, and all of each.
fn parts(s: &str) -> Vec<(&str, Cow<'_, str>)> {
    let all = crate::table::kids(s).unwrap_or_default();
    all.into_iter()
        .map(|(n, s)| (n, Cow::Borrowed(s)))
        .collect()
}

/// What the outermost element of `s` says, but for `but`.
fn words_of(s: &str, but: &[&str]) -> String {
    match Xml::new(s).next() {
        Ok(Some(Event::Start(t))) => kept::others(&t, but),
        _ => String::new(),
    }
}

fn solid(c: u32) -> String {
    alloc::format!(
        "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{c:06X}\"/><bgColor indexed=\"64\"/></patternFill></fill>"
    )
}

fn edge_of(e: Edge, name: &str) -> String {
    let style = match e.line {
        Line::None => return alloc::format!("<{name}/>"),
        Line::Thin => "thin",
        Line::Medium => "medium",
        Line::Thick => "thick",
        Line::Dashed => "dashed",
        Line::Double => "double",
    };
    let color = match e.color {
        Some(c) => alloc::format!("rgb=\"FF{c:06X}\""),
        None => "auto=\"1\"".into(),
    };
    alloc::format!("<{name} style=\"{style}\"><color {color}/></{name}>")
}

/// The letters of `l`, whose look comes from `was` with the letters `from`:
/// what is the same stays as it is written there.
fn font(b: &Book, from: &str, was: &Look, l: &Look) -> String {
    // In the order other programs write them.
    const ORDER: [&str; 15] = [
        "b",
        "i",
        "strike",
        "condense",
        "extend",
        "outline",
        "shadow",
        "u",
        "vertAlign",
        "sz",
        "color",
        "name",
        "family",
        "charset",
        "scheme",
    ];
    let mut all = parts(from);
    let mut set = |name: &'static str, v: Option<String>| {
        all.retain(|p| p.0 != name);
        all.extend(v.map(|v| (name, Cow::Owned(v))));
    };
    for (name, was, now) in [
        ("b", was.bold, l.bold),
        ("i", was.italic, l.italic),
        ("strike", was.strike, l.strike),
        ("u", was.underline, l.underline),
    ] {
        if was != now {
            set(name, now.then(|| alloc::format!("<{name}/>")));
        }
    }
    if was.size != l.size {
        let size = if l.size == 0 { 110 } else { l.size };
        let size = f64::from(size) / 10.0;
        set("sz", Some(alloc::format!("<sz val=\"{size}\"/>")));
    }
    if was.color != l.color {
        let color = l
            .color
            .map(|c| alloc::format!("<color rgb=\"FF{c:06X}\"/>"));
        set("color", color);
    }
    if was.font != l.font || from == "<font/>" {
        let name = quoted(b.looks.font(l.font));
        set("name", Some(alloc::format!("<name val=\"{name}\"/>")));
        for n in ["family", "charset", "scheme"] {
            set(n, None);
        }
    }
    all.sort_by_key(|p| ORDER.iter().position(|o| *o == p.0).unwrap_or(ORDER.len()));
    let all: String = all.iter().map(|p| &*p.1).collect();
    alloc::format!("<font>{all}</font>")
}

/// Lines around cells; those that are the same stay as they are written.
fn border(from: &str, was: &Look, l: &Look) -> String {
    let mut all = parts(from);
    let mut out = alloc::format!("<border{}>", words_of(from, &[]));
    for (i, names) in [
        ["left", "start"],
        ["right", "end"],
        ["top", "top"],
        ["bottom", "bottom"],
    ]
    .iter()
    .enumerate()
    {
        let old = all.iter().position(|p| names.contains(&p.0));
        let old = old.map(|k| all.remove(k).1);
        match old.filter(|_| was.edges[i] == l.edges[i]) {
            Some(old) => out.push_str(&old),
            None => out.push_str(&edge_of(l.edges[i], names[0])),
        }
    }
    for p in all {
        out.push_str(&p.1);
    }
    out.push_str("</border>");
    out
}

/// Where in its cell a text stands; `from` is what the file has of it.
fn alignment(l: &Look, from: Option<&str>) -> Option<String> {
    let known = ["horizontal", "vertical", "wrapText", "indent"];
    let mut s = from.map_or(String::new(), |f| words_of(f, &known));
    s.push_str(match l.side {
        Side::Usual => "",
        Side::Left => " horizontal=\"left\"",
        Side::Middle => " horizontal=\"center\"",
        Side::Right => " horizontal=\"right\"",
    });
    s.push_str(match l.height {
        Height::Usual => "",
        Height::Top => " vertical=\"top\"",
        Height::Middle => " vertical=\"center\"",
    });
    if l.wrap {
        s.push_str(" wrapText=\"1\"");
    }
    if l.indent > 0 {
        let _ = write!(s, " indent=\"{}\"", l.indent);
    }
    (!s.is_empty()).then(|| alloc::format!("<alignment{s}/>"))
}

/// The styles of the file with the looks the book has got since, and the
/// number there of every look.
fn old_styles(b: &Book) -> (String, Vec<u32>) {
    let st = &b.file.styles;
    let looks = b.looks.all();
    let mut used = vec![false; looks.len()];
    for s in &b.sheets {
        s.each(Area::ALL, |_, c| used[usize::from(c.look)] = true);
        for r in s.rows.runs().iter().chain(s.cols.runs()) {
            used[usize::from(r.look)] = true;
        }
    }
    let part = |r: &Range<usize>| &st.text[r.clone()];
    let mut new: [Vec<String>; 4] = Default::default();
    let mut codes: Vec<(u32, u16)> = st.codes.clone();
    let mut new_codes = String::new();
    let mut new_count = 0;
    let mut out = vec![0; looks.len()];
    let plain = Look::default();
    for (i, l) in looks.iter().enumerate().skip(1).filter(|l| used[l.0]) {
        let kin = usize::from(l.kin.max(1)) - 1;
        let was = if l.kin == 0 {
            &plain
        } else {
            b.looks.get(st.ids.get(kin).copied().unwrap_or(0))
        };
        if l.kin != 0
            && (Look {
                kin: 0,
                ..l.clone()
            } == Look {
                kin: 0,
                ..was.clone()
            })
        {
            out[i] = kin as u32;
            continue;
        }
        let Some(from) = st.looks.items.get(kin).map(part) else {
            continue;
        };
        let words = words_of(from, &[]);
        let of = |n: &str| {
            let n = kept::said(&words, n).and_then(|v| v.parse::<usize>().ok());
            n.unwrap_or(0)
        };
        let mut add = |k: usize, list: &List, s: String| {
            let n = new[k].iter().position(|o| *o == s).unwrap_or_else(|| {
                new[k].push(s);
                new[k].len() - 1
            });
            list.items.len() + n
        };
        let letters = |l: &Look| {
            let Look {
                bold,
                italic,
                underline,
                strike,
                color,
                size,
                font,
                ..
            } = *l;
            (bold, italic, underline, strike, color, size, font)
        };
        let old = |list: &List, n: usize| list.items.get(n).map_or("", part);
        let mut ids = [of("numFmtId"), of("fontId"), of("fillId"), of("borderId")];
        let mut anew = String::new();
        if l.format != was.format {
            let code = b.looks.code(l.format);
            let standard = (0..50).find(|id| *id != 14 && format::standard(*id) == Some(code));
            let known = codes.iter().find(|c| c.1 == l.format).map(|c| c.0);
            let id = known.or(standard).unwrap_or_else(|| {
                let id = codes.iter().map(|c| c.0).max().unwrap_or(0).max(163) + 1;
                codes.push((id, l.format));
                let code = quoted(code);
                let _ = write!(
                    new_codes,
                    "<numFmt numFmtId=\"{id}\" formatCode=\"{code}\"/>"
                );
                new_count += 1;
                id
            });
            ids[0] = id as usize;
            anew.push_str(" applyNumberFormat=\"1\"");
        }
        if letters(l) != letters(was) {
            ids[1] = add(0, &st.fonts, font(b, old(&st.fonts, ids[1]), was, l));
            anew.push_str(" applyFont=\"1\"");
        }
        if l.fill != was.fill {
            ids[2] = l.fill.map_or(0, |c| add(1, &st.fills, solid(c)));
            anew.push_str(" applyFill=\"1\"");
        }
        if l.edges != was.edges {
            ids[3] = add(2, &st.edges, border(old(&st.edges, ids[3]), was, l));
            anew.push_str(" applyBorder=\"1\"");
        }
        let mut kids = parts(from);
        let stands = |l: &Look| (l.side, l.height, l.wrap, l.indent);
        if stands(l) != stands(was) {
            let at = kids.iter().position(|k| k.0 == "alignment");
            let old = at.map(|k| kids.remove(k).1);
            if let Some(a) = alignment(l, old.as_deref()) {
                kids.insert(0, ("alignment", Cow::Owned(a)));
            }
            anew.push_str(" applyAlignment=\"1\"");
        }
        let mut but = vec!["numFmtId", "fontId", "fillId", "borderId"];
        let applied = ["NumberFormat", "Font", "Fill", "Border", "Alignment"];
        let flags = [
            "applyNumberFormat",
            "applyFont",
            "applyFill",
            "applyBorder",
            "applyAlignment",
        ];
        for (a, f) in applied.iter().zip(flags) {
            if anew.contains(&alloc::format!("apply{a}=")) {
                but.push(f);
            }
        }
        let mut x = alloc::format!(
            "<xf numFmtId=\"{}\" fontId=\"{}\" fillId=\"{}\" borderId=\"{}\"{}{anew}",
            ids[0],
            ids[1],
            ids[2],
            ids[3],
            words_of(from, &but)
        );
        if kids.is_empty() {
            x.push_str("/>");
        } else {
            let kids: String = kids.iter().map(|k| &*k.1).collect();
            let _ = write!(x, ">{kids}</xf>");
        }
        out[i] = add(3, &st.looks, x) as u32;
    }
    // The new ones go at the ends of the lists.
    let mut text = String::with_capacity(st.text.len() + 1024);
    let mut done = 0;
    let mut grow = |list: &List, more: &str, n: usize| {
        if n == 0 {
            return;
        }
        let tag = part(&list.tag);
        let name = tag[1..].split(|c: char| !c.is_alphanumeric()).next();
        text.push_str(&st.text[done..list.tag.start]);
        let _ = write!(
            text,
            "<{} count=\"{}\"{}>{}{more}",
            name.unwrap_or_default(),
            list.items.len() + n,
            words_of(tag, &["count"]),
            &st.text[list.tag.end..list.end]
        );
        done = list.end;
    };
    if st.formats.items.is_empty() && new_count > 0 {
        let at = st.fonts.tag.start;
        text.push_str(&st.text[..at]);
        let _ = write!(text, "<numFmts count=\"{new_count}\">{new_codes}</numFmts>");
        done = at;
    } else {
        grow(&st.formats, &new_codes, new_count);
    }
    let mut grow = |list: &List, more: &[String]| {
        if more.is_empty() {
            return;
        }
        let tag = part(&list.tag);
        let name = tag[1..].split(|c: char| !c.is_alphanumeric()).next();
        text.push_str(&st.text[done..list.tag.start]);
        let _ = write!(
            text,
            "<{} count=\"{}\"{}>{}{}",
            name.unwrap_or_default(),
            list.items.len() + more.len(),
            words_of(tag, &["count"]),
            &st.text[list.tag.end..list.end],
            more.concat()
        );
        done = list.end;
    };
    for (list, more) in [&st.fonts, &st.fills, &st.edges, &st.looks]
        .iter()
        .zip(&new)
    {
        grow(list, more);
    }
    text.push_str(&st.text[done..]);
    (text, out)
}

/// Pixels here as those of a file.
fn to_file(px: u32) -> f64 {
    f64::from(px) / SCALE
}

fn write_sheet(
    o: &mut Out,
    s: &mut String,
    i: usize,
    strings: &mut Strings,
    looks: &[u32],
    changed: bool,
) {
    let b = o.b;
    let sheet = &b.sheets[i];
    let own = &sheet.own;
    if own.root.is_empty() {
        let _ = write!(
            s,
            "<worksheet xmlns=\"{}\" xmlns:r=\"{}\">",
            o.main, o.links
        );
    } else {
        let _ = write!(s, "<worksheet{}>", own.root);
    }
    let tab = match (&own.tab, sheet.color) {
        (Some((was, said)), now) if *was == now => said.clone(),
        (_, Some(c)) => alloc::format!("<tabColor rgb=\"FF{c:06X}\"/>"),
        _ => String::new(),
    };
    if !tab.is_empty() || !own.pr.is_empty() || !own.pr_kids.is_empty() {
        let _ = write!(s, "<sheetPr{}>{tab}{}</sheetPr>", own.pr, own.pr_kids);
    }
    let used = sheet.used().map_or(at(0, 0), |a| a.last());
    let _ = write!(
        s,
        "<dimension ref=\"{}\"/>",
        refs::area_name(Area::new(at(0, 0), used))
    );
    let grid = if sheet.grid {
        ""
    } else {
        " showGridLines=\"0\""
    };
    let rtl = if sheet.rtl { " rightToLeft=\"1\"" } else { "" };
    let active = if i == b.active {
        " tabSelected=\"1\""
    } else {
        ""
    };
    let _ = write!(
        s,
        "<sheetViews><sheetView{grid}{rtl}{active}{} workbookViewId=\"0\"",
        own.view
    );
    let f = sheet.frozen;
    if f == at(0, 0) {
        s.push_str("/></sheetViews>");
    } else {
        s.push_str("><pane");
        for (n, name) in [(f.col, "xSplit"), (f.row, "ySplit")] {
            if n > 0 {
                let _ = write!(s, " {name}=\"{n}\"");
            }
        }
        let pane = match (f.row, f.col) {
            (0, _) => "topRight",
            (_, 0) => "bottomLeft",
            _ => "bottomRight",
        };
        let _ = write!(
            s,
            " topLeftCell=\"{}\" activePane=\"{pane}\" state=\"frozen\"/></sheetView></sheetViews>",
            refs::name(f)
        );
    }
    match &own.format {
        Some((said, row, col)) if (*row, *col) == (sheet.row, sheet.col) => {
            let _ = write!(s, "<sheetFormatPr{said}/>");
        }
        _ => {
            let _ = write!(
                s,
                "<sheetFormatPr defaultColWidth=\"{:.6}\" defaultRowHeight=\"{:.6}\" customHeight=\"1\"/>",
                to_file(sheet.col) / DIGIT,
                to_file(sheet.row) * 0.75
            );
        }
    }
    if !sheet.cols.runs().is_empty() {
        s.push_str("<cols>");
        for r in sheet.cols.runs() {
            let px = if r.size == 0 {
                sheet.col
            } else {
                r.size.into()
            };
            let _ = write!(s, "<col min=\"{}\" max=\"{}\"", r.from + 1, r.to + 1);
            let _ = match own.widths.get(&(px as u16)) {
                Some(w) => write!(s, " width=\"{w}\""),
                None => write!(s, " width=\"{:.6}\"", to_file(px) / DIGIT),
            };
            if r.look != 0 {
                let _ = write!(s, " style=\"{}\"", looks[usize::from(r.look)]);
            }
            if r.size != 0 {
                s.push_str(" customWidth=\"1\"");
            }
            if r.hidden {
                s.push_str(" hidden=\"1\"");
            }
            if r.level > 0 {
                let _ = write!(s, " outlineLevel=\"{}\"", r.level);
            }
            if r.folded {
                s.push_str(" collapsed=\"1\"");
            }
            s.push_str("/>");
        }
        s.push_str("</cols>");
    }
    s.push_str("<sheetData>");
    let mut rows = Rows {
        axis: &sheet.rows,
        heights: &own.heights,
        looks,
        next: 0,
        open: None,
    };
    sheet.each_by_row(Area::ALL, |p, c| {
        rows.to(s, p.row);
        write_cell(s, b, i, p, &c, strings, looks);
    });
    rows.end(s);
    s.push_str("</sheetData>");
    let places = Places::new(b, Some(i));
    let kid = |s: &mut String, k: &str| {
        // Tables that are none any more are not named.
        if k.starts_with("<tableParts") {
            s.push_str(&tables(b, i, k));
        } else if !changed {
            s.push_str(k);
        } else if let Ok(k) = kept::retell(k, &places) {
            s.push_str(&k.unwrap_or_default());
        } else {
            s.push_str(k);
        }
    };
    for k in own.kids.iter().filter(|k| !k.0) {
        kid(s, &k.1);
    }
    if !sheet.merges.is_empty() {
        let _ = write!(s, "<mergeCells count=\"{}\">", sheet.merges.len());
        for m in &sheet.merges {
            let ends = (refs::name(m.first()), refs::name(m.last()));
            let _ = write!(s, "<mergeCell ref=\"{}:{}\"/>", ends.0, ends.1);
        }
        s.push_str("</mergeCells>");
    }
    for k in own.kids.iter().filter(|k| k.0) {
        kid(s, &k.1);
    }
    s.push_str("</worksheet>");
}

/// The links to a sheet's tables, without those that are none any more.
fn tables(b: &Book, i: usize, s: &str) -> String {
    let lost: Vec<&str> = b.sheets[i]
        .own
        .links
        .iter()
        .filter(|l| l.kind == "table" && is_lost(b, &l.to))
        .map(|l| l.id.as_str())
        .collect();
    if lost.is_empty() {
        return s.into();
    }
    let mut left = Vec::new();
    let mut x = Xml::new(s);
    while let Ok(Some(e)) = x.next() {
        if let Event::Start(t) = e
            && t.name == "tablePart"
            && t.relation().is_some_and(|r| !lost.contains(&r))
        {
            left.push(x.last());
        }
    }
    if left.is_empty() {
        return String::new();
    }
    let n = left.len();
    let words = words_of(s, &["count"]);
    alloc::format!(
        "<tableParts count=\"{n}\"{words}>{}</tableParts>",
        left.concat()
    )
}

/// The rows, those with a size or a look of their own among them.
struct Rows<'a> {
    axis: &'a Axis,
    heights: &'a BTreeMap<u16, String>,
    looks: &'a [u32],
    /// The first row not written yet.
    next: u32,
    open: Option<u32>,
}

impl Rows<'_> {
    fn head(&self, s: &mut String, row: u32) {
        let r = self.axis.get(row);
        let _ = write!(s, "<row r=\"{}\"", row + 1);
        if r.look != 0 {
            let look = self.looks[usize::from(r.look)];
            let _ = write!(s, " s=\"{look}\" customFormat=\"1\"");
        }
        if r.size != 0 {
            let _ = match self.heights.get(&r.size) {
                Some(h) => write!(s, " ht=\"{h}\""),
                None => write!(s, " ht=\"{:.6}\"", to_file(r.size.into()) * 0.75),
            };
        }
        if r.chosen {
            s.push_str(" customHeight=\"1\"");
        }
        if r.hidden {
            s.push_str(" hidden=\"1\"");
        }
        if r.level > 0 {
            let _ = write!(s, " outlineLevel=\"{}\"", r.level);
        }
        if r.folded {
            s.push_str(" collapsed=\"1\"");
        }
        s.push('>');
    }

    /// The empty rows before `row` that are not as usual.
    fn before(&mut self, s: &mut String, row: u32) {
        for r in self.axis.runs() {
            for k in r.from.max(self.next)..(r.to + 1).min(row) {
                self.head(s, k);
                s.push_str("</row>");
            }
        }
        self.next = row;
    }

    fn to(&mut self, s: &mut String, row: u32) {
        if self.open == Some(row) {
            return;
        }
        if self.open.is_some() {
            s.push_str("</row>");
        }
        self.before(s, row);
        self.head(s, row);
        self.open = Some(row);
        self.next = row + 1;
    }

    fn end(&mut self, s: &mut String) {
        if self.open.take().is_some() {
            s.push_str("</row>");
        }
        self.before(s, ROWS);
    }
}

fn write_cell(
    s: &mut String,
    b: &Book,
    i: usize,
    p: At,
    c: &Cell,
    strings: &mut Strings,
    looks: &[u32],
) {
    s.push_str("<c r=\"");
    refs::col_name(s, p.col);
    let _ = write!(s, "{}\"", p.row + 1);
    let look = looks[usize::from(c.look)];
    if look != 0 {
        let _ = write!(s, " s=\"{look}\"");
    }
    let f = formula_of(b, i, p, c.formula);
    let formula = f.is_some();
    // A ring is no error files know.
    let value = if c.value == Value::Error(Error::Circle) {
        Value::Num(0.0)
    } else {
        c.value
    };
    s.push_str(match value {
        Value::Empty | Value::Num(_) => "",
        Value::Bool(_) => " t=\"b\"",
        Value::Error(_) => " t=\"e\"",
        Value::Text(_) if formula => " t=\"str\"",
        Value::Text(_) => " t=\"s\"",
    });
    if value == Value::Empty && !formula {
        s.push_str("/>");
        return;
    }
    s.push('>');
    s.push_str(&f.unwrap_or_default());
    match value {
        Value::Empty => {}
        Value::Num(n) => {
            s.push_str("<v>");
            formula::write_num(s, n, Way::FILE);
            s.push_str("</v>");
        }
        Value::Bool(v) => {
            let _ = write!(s, "<v>{}</v>", u8::from(v));
        }
        Value::Error(e) => {
            let _ = write!(s, "<v>{}</v>", e.text());
        }
        Value::Text(t) if formula => {
            s.push_str("<v>");
            put_text(s, b.texts.get(t));
            s.push_str("</v>");
        }
        Value::Text(t) => {
            let n = &mut strings.by_id[t as usize];
            if *n == u32::MAX {
                *n = strings.list.len() as u32;
                strings.list.push(t);
            }
            strings.used += 1;
            let _ = write!(s, "<v>{n}</v>");
        }
    }
    s.push_str("</c>");
}

/// The formula of a cell as an element; none if it has none, or if the
/// formula of another cell fills it.
fn formula_of(b: &Book, i: usize, p: At, formula: u32) -> Option<String> {
    let items = b.formulas.get(formula);
    let last = items.last()?;
    let mut s = String::from("<f");
    let told = |t: &str| kept::retold(t, &Places::new(b, Some(i)));
    let text = match last.node {
        Node::Unknown(t, _) if b.texts.get(t).starts_with('{') => {
            let said = b.texts.get(t);
            let said = &said[1..said.len() - 1];
            if said.is_empty() {
                return None;
            }
            // Where it is, and the cells it tries values in.
            let whole = alloc::format!("<f{said}/>");
            let Ok(Some(Event::Start(t))) = Xml::new(&whole).next() else {
                return None;
            };
            for (name, value) in t.each() {
                let v = match name {
                    "ref" | "r1" | "r2" => told(value),
                    _ => value.into(),
                };
                let _ = write!(s, " {name}=\"{v}\"");
            }
            if t.raw("t") == Some("dataTable") {
                s.push_str("/>");
                return Some(s);
            }
            let inner = &items[..items.len() - 1];
            match inner {
                [one] if matches!(one.node, Node::Raw(_)) => {
                    told(&formula::write(inner, p, Way::FILE, b, &b.texts))
                }
                _ => formula::write(inner, p, Way::FILE, b, &b.texts),
            }
        }
        Node::Raw(t) => told(b.texts.get(t)),
        _ => {
            if needs_array(items) {
                let _ = write!(s, " t=\"array\" ref=\"{}\"", refs::name(p));
            }
            b.formula(formula, p, Way::FILE)
        }
    };
    s.push('>');
    xml::put(&mut s, &text);
    s.push_str("</f>");
    Some(s)
}

/// Other programs work out `SUM(A1:A3*B1:B3)` cell by cell only if the file
/// says so; `SUMPRODUCT` always does.
fn needs_array(items: &[formula::Item]) -> bool {
    use crate::funcs::{F, Takes};
    // From the outside in: whether it is a value of something that takes one,
    // whether areas are taken whole there, and whether it is already worked
    // out cell by cell.
    let mut todo = vec![(items.len().wrapping_sub(1), false, false, false)];
    if items.is_empty() {
        return false;
    }
    while let Some((i, one, whole, each)) = todo.pop() {
        let (one, whole, each) = match &items[i].node {
            Node::Area(..) if one && whole && !each => return true,
            Node::Call(f, _) => match f.info().takes {
                Takes::Areas => (false, true, each || *f == F::SumProduct),
                Takes::Ones | Takes::Itself => (true, whole, each),
            },
            Node::Op(_) | Node::Neg | Node::Percent => (true, whole, each),
            Node::Told(_) => (one, whole, each),
            _ => (false, whole, each),
        };
        for k in formula::kids(items, i) {
            todo.push((k, one, whole, each));
        }
    }
    false
}
