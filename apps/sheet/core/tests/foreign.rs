// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Files of other programs: what this one does not show goes back into them,
//! and names the right cells.

use sheet_core::book::Book;
use sheet_core::dates::Tongue;
use sheet_core::edit::Refused;
use sheet_core::kept::What;
use sheet_core::look::Look;
use sheet_core::refs::{self, Area, at};
use sheet_core::xlsx;
use sheet_core::xml::{Event, Xml};
use sheet_core::zip::{Pack, Zip};
use std::collections::{BTreeMap, BTreeSet};

mod known_file;
use known_file::parts;

fn pack(parts: &[(&str, String)]) -> Vec<u8> {
    let mut z = Pack::default();
    for (n, s) in parts {
        z.add(n, s.as_bytes());
    }
    z.finish()
}

fn open() -> Book {
    xlsx::read(&pack(&parts()), Tongue::English, 46_383.0).unwrap()
}

fn unpack(d: &[u8]) -> BTreeMap<String, String> {
    let z = Zip::open(d).unwrap();
    let all: Vec<String> = z.names().map(String::from).collect();
    let n = all.len();
    let out: BTreeMap<String, String> = all
        .into_iter()
        .map(|n| {
            let d = z.read(&n).unwrap().unwrap();
            (n, String::from_utf8(d).unwrap())
        })
        .collect();
    assert_eq!(out.len(), n, "two files of one name");
    out
}

/// Whether the file holds together: every file named is there, every file is
/// of some kind, and every look and text is in its list.
fn sound(d: &[u8]) -> BTreeMap<String, String> {
    let all = unpack(d);
    let words = |s: &str, name: &str, word: &str| -> Vec<String> {
        let mut x = Xml::new(s);
        let mut v = Vec::new();
        while let Some(e) = x.next().unwrap() {
            if let Event::Start(t) = e
                && t.name == name
            {
                v.extend(t.get(word).map(|w| w.into_owned()));
            }
        }
        v
    };
    for (n, s) in all.iter().filter(|a| a.0.ends_with(".rels")) {
        let base = n.replace("_rels/", "").replace(".rels", "");
        assert!(
            base.is_empty() || all.contains_key(&base),
            "{n} is of nothing"
        );
        let folder = base.rsplit_once('/').map_or("", |f| f.0);
        for to in words(s, "Relationship", "Target") {
            if to.contains("://") {
                continue;
            }
            let mut p: Vec<&str> = folder.split('/').collect();
            if to.starts_with('/') {
                p.clear();
            }
            for w in to.split('/') {
                match w {
                    ".." => {
                        p.pop();
                    }
                    w => p.push(w),
                }
            }
            let p: Vec<&str> = p.into_iter().filter(|p| !p.is_empty()).collect();
            assert!(all.contains_key(&p.join("/")), "{n} names {to}");
        }
        let ids = words(s, "Relationship", "Id");
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len(), "{n}");
        // And every link used in the file is one of them.
        if let Some(s) = all.get(&base) {
            for i in s.match_indices("r:id=\"") {
                let id = s[i.0 + 6..].split('"').next().unwrap();
                assert!(ids.iter().any(|x| x == id), "{base} uses {id}");
            }
        }
    }
    let types = &all["[Content_Types].xml"];
    let ends = words(types, "Default", "Extension");
    let named = words(types, "Override", "PartName");
    for n in &named {
        assert!(all.contains_key(&n[1..]), "{n} has a kind and is not there");
    }
    for n in all.keys().filter(|n| *n != "[Content_Types].xml") {
        let end = n.rsplit_once('.').unwrap().1;
        let known = ends.iter().any(|e| e == end) || named.iter().any(|x| x[1..] == **n);
        assert!(known, "{n} is of no kind");
    }
    let styles = &all["xl/styles.xml"];
    for (list, one) in [
        ("fonts", "font"),
        ("fills", "fill"),
        ("borders", "border"),
        ("cellXfs", "xf"),
    ] {
        let from = styles.find(&format!("<{list}")).unwrap();
        let part = &styles[from..styles.find(&format!("</{list}>")).unwrap()];
        let n =
            part.matches(&format!("<{one} ")).count() + part.matches(&format!("<{one}>")).count();
        assert_eq!(words(styles, list, "count"), [n.to_string()], "{list}");
    }
    let looks: usize = words(styles, "cellXfs", "count")[0].parse().unwrap();
    let texts = all["xl/sharedStrings.xml"].matches("<si>").count();
    for (n, s) in all
        .iter()
        .filter(|a| a.0.starts_with("xl/worksheets/sheet"))
    {
        for l in words(s, "c", "s").iter().chain(&words(s, "col", "style")) {
            assert!(l.parse::<usize>().unwrap() < looks, "{n}: look {l}");
        }
        for i in s.match_indices(" t=\"s\"><v>") {
            let t = s[i.0 + 10..].split('<').next().unwrap();
            assert!(t.parse::<usize>().unwrap() < texts, "{n}: text {t}");
        }
    }
    all
}

fn show(b: &Book, s: usize, p: &str) -> String {
    b.seen(s, refs::read(p).unwrap())
        .map(|s| s.text)
        .unwrap_or_default()
}

fn typed(b: &Book, s: usize, p: &str) -> String {
    b.typed(s, refs::read(p).unwrap())
}

fn area(s: &str) -> Area {
    sheet_core::kept::area(s).unwrap()
}

#[test]
fn what_is_not_shown_goes_back() {
    let b = open();
    let was: BTreeMap<_, _> = parts().into_iter().collect();
    let d = xlsx::write(&b);
    let now = sound(&d);
    // Files nothing changed in are the same, byte for byte.
    for (n, s) in &was {
        let anew = n.contains("worksheets/")
            || matches!(
                *n,
                "[Content_Types].xml"
                    | "_rels/.rels"
                    | "xl/workbook.xml"
                    | "xl/sharedStrings.xml"
                    | "xl/_rels/workbook.xml.rels"
            );
        if *n == "xl/calcChain.xml" {
            assert!(!now.contains_key(*n));
        } else if !anew {
            assert_eq!(&now[*n], s, "{n}");
        }
    }
    let sheet = &now["xl/worksheets/sheet1.xml"];
    let old = &was["xl/worksheets/sheet1.xml"];
    // All after the cells is as it was.
    let tail = |s: &str| {
        let s = &s[s.find("</sheetData>").unwrap()..];
        s.to_string()
    };
    assert_eq!(
        tail(sheet),
        tail(old).replace("<dataValidations count=\"2\">", "<dataValidations>")
    );
    for s in [
        "<sheetPr codeName=\"S1\"><tabColor theme=\"4\"/><outlinePr summaryBelow=\"0\"/>",
        " zoomScale=\"90\"",
        "<pane xSplit=\"1\" ySplit=\"2\" topLeftCell=\"B3\" activePane=\"bottomRight\" state=\"frozen\"/>",
        "<sheetFormatPr baseColWidth=\"10\" defaultRowHeight=\"15\" outlineLevelRow=\"1\"/>",
        "outlineLevel=\"1\" collapsed=\"1\"",
        "<f>Table1[[#This Row],[Amount]]*(1-Rate)</f>",
        "<f>SUBTOTAL(109,Table1[Amount])</f><v>30</v>",
        "<f>SUM(Table1[[#Data],[Amount]:[Net of tax]])</f><v>54.3",
        "<c r=\"F7\"><f t=\"array\" ref=\"F7:F8\">B3:B4*2</f><v>20</v></c>",
        "<c r=\"F8\"><v>40</v></c>",
        "<f>[1]Other!$A$1+B3</f><v>5</v>",
        "<f>Twice</f><v>0.38</v>",
    ] {
        assert!(sheet.contains(s), "{s} is not in {sheet}");
    }
    let book = &now["xl/workbook.xml"];
    for s in [
        "<fileVersion appName=\"xl\" lastEdited=\"7\"/><workbookPr defaultThemeVersion=\"166925\" codeName=\"Book\"/><mc:AlternateContent>",
        "<workbookProtection lockStructure=\"0\"/><bookViews><workbookView xWindow=\"0\" yWindow=\"5\" activeTab=\"2\"/>",
        "<sheet name=\"Sales\" sheetId=\"4\" r:id=\"rId1\"/><sheet name=\"Graph\" sheetId=\"9\" r:id=\"rId7\"/><sheet name=\"Two words\" sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Third\" sheetId=\"3\" state=\"hidden\" r:id=\"rId3\"/>",
        "<definedName name=\"_xlnm.Print_Titles\" localSheetId=\"2\">'Two words'!$A:$A,'Two words'!$1:$2</definedName>",
        "<definedName name=\"Rate\" comment=\"tax\">Sales!$H$1</definedName><definedName name=\"Twice\" hidden=\"1\">Rate*2</definedName>",
        "<calcPr calcId=\"191029\" fullCalcOnLoad=\"1\"/><extLst>",
    ] {
        assert!(book.contains(s), "{s} is not in {book}");
    }
    let texts = &now["xl/sharedStrings.xml"];
    assert!(
        texts.contains("<vertAlign val=\"subscript\"/>") && texts.contains("<si><t>H2O</t></si>")
    );
    // Read and written again it is the same file.
    let c = xlsx::read(&d, Tongue::English, 46_383.0).unwrap();
    assert!(xlsx::write(&c) == d);
}

#[test]
fn it_is_told_of() {
    let b = open();
    let mut all: Vec<(What, usize, u32)> = b
        .not_shown()
        .into_iter()
        .map(|f| (f.what, b.place(f.sheet).map_or(0, |i| i + 1), f.count))
        .collect();
    all.sort();
    assert_eq!(
        all,
        [
            (What::Chart, 1, 1),
            (What::Picture, 1, 1),
            (What::Note, 1, 2),
            (What::Rule, 1, 1),
            (What::Check, 1, 2),
            (What::Table, 1, 1),
            (What::Sparkline, 1, 1),
            (What::Filter, 2, 1),
            (What::Link, 1, 2),
            (What::Written, 1, 1),
            (What::Function, 1, 1),
            (What::Function, 2, 1),
            (What::Closed, 1, 1),
            (What::ChartSheet, 0, 1),
        ]
    );
}

#[test]
fn what_is_understood() {
    let mut b = open();
    assert_eq!(b.sheets.len(), 3);
    assert_eq!(b.active, 1);
    assert_eq!(
        ["A1", "B5", "C5", "G7", "I7", "H7"].map(|p| show(&b, 0, p)),
        ["H2O", "30", "54,3", "11", "0,38", "5"]
    );
    assert_eq!(b.sheets[0].merges, [area("A1:C1")]);
    assert_eq!(b.sheets[0].frozen, at(2, 1));
    assert_eq!(typed(&b, 0, "C3"), "=Table1[[#This Row],[Amount]]*(1-Rate)");
    assert_eq!(typed(&b, 0, "G7"), "=SUM('Two words'!A1;Third!A1)");
    assert_eq!(typed(&b, 0, "F7"), "{=B3:B4*2}");
    assert_eq!(
        b.named_cells("rate", b.sheets[0].id),
        Some((b.sheets[0].id, area("H1:H1")))
    );
    // It is worked out again when what it needs changes.
    b.enter(0, at(2, 1), "110").unwrap();
    assert_eq!(
        ["B5", "C3", "C5"].map(|p| show(&b, 0, p)),
        ["130", "89,1", "235,3"]
    );
    assert_eq!(show(&b, 1, "A3"), "#NAME?");
    assert_eq!(
        ["F7", "F8", "H7"].map(|p| show(&b, 0, p)),
        ["220", "40", "#NAME?"]
    );
    b.undo().unwrap();
    assert_eq!(show(&b, 0, "C5"), "54,3");
    b.enter(0, at(0, 7), "50%").unwrap();
    assert_eq!(["C3", "C5", "I7"].map(|p| show(&b, 0, p)), ["5", "45", "1"]);
    // A table's names can be typed too.
    b.enter(0, at(9, 0), "=sum(table1[amount])+Table1[@Amount]")
        .unwrap_err();
    b.enter(0, at(9, 0), "=sum(table1[amount])").unwrap();
    assert_eq!(show(&b, 0, "A10"), "30");
    b.enter(0, at(3, 9), "=table1[@amount]").unwrap();
    assert_eq!(show(&b, 0, "J4"), "20");
}

#[test]
fn places_move_in_every_file() {
    let mut b = open();
    b.insert_lines(0, true, 3, 2).unwrap(); // in the table
    b.insert_lines(0, false, 0, 1).unwrap();
    let mut about = b.about(1);
    about.name = "Newest".into();
    b.set_about(1, about).unwrap();
    let all = sound(&xlsx::write(&b));
    let has = |part: &str, s: &str| {
        assert!(all[part].contains(s), "{s} is not in {}", all[part]);
    };
    let sheet = "xl/worksheets/sheet1.xml";
    has(sheet, "<mergeCell ref=\"B1:D1\"/>");
    has(sheet, "<conditionalFormatting sqref=\"C3:C6 E3\">");
    has(sheet, "<formula>AND($C3&gt;Rate,Newest!$A$1=1)</formula>");
    has(
        sheet,
        "sqref=\"B3:B6\"><formula1>Newest!$A$1:$A$3</formula1>",
    );
    has(
        sheet,
        "<hyperlink ref=\"E6\" location=\"Newest!A3\" display=\"x\"/>",
    );
    has(sheet, "<xm:f>Sales!C3:C6</xm:f><xm:sqref>K3</xm:sqref>");
    has(sheet, "<f t=\"array\" ref=\"G9:G10\">C3:C6*2</f>");
    has(sheet, "<f>[1]Other!$A$1+C3</f>");
    has(sheet, "<f>Table1[[#This Row],[Amount]]*(1-Rate)</f>");
    has("xl/charts/chart1.xml", "<c:f>Sales!$B$3:$B$6</c:f>");
    has(
        "xl/charts/chart1.xml",
        "<c:f>(Sales!$C$3:$C$6,Newest!$A$1)</c:f>",
    );
    has(
        "xl/drawings/drawing1.xml",
        "<xdr:from><xdr:col>5</xdr:col><xdr:colOff>9</xdr:colOff><xdr:row>7</xdr:row>",
    );
    has(
        "xl/drawings/drawing1.xml",
        "<xdr:to><xdr:col>9</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>22</xdr:row>",
    );
    has(
        "xl/comments1.xml",
        "<comment ref=\"B3\" authorId=\"0\"><text><t xml:space=\"preserve\">look </t>",
    );
    has("xl/comments1.xml", "<comment ref=\"J9\"");
    has(
        "xl/drawings/vmlDrawing1.vml",
        " 2, 15, 2, 4, 4, 15, 8, 9</x:Anchor><x:Row>2</x:Row><x:Column>1</x:Column>",
    );
    has(
        "xl/tables/table1.xml",
        "ref=\"B2:D7\" totalsRowCount=\"1\"><autoFilter ref=\"B2:D6\"><filterColumn colId=\"1\">",
    );
    has("xl/tables/table1.xml", "<calculatedColumnFormula>");
    has(
        "xl/workbook.xml",
        "localSheetId=\"0\">Sales!$B$1:$E$10</definedName>",
    );
    has(
        "xl/workbook.xml",
        "localSheetId=\"2\">Newest!$A:$A,Newest!$1:$2</definedName>",
    );
    has(
        "xl/workbook.xml",
        "<definedName name=\"Rate\" comment=\"tax\">Sales!$I$1</definedName>",
    );
    has("xl/worksheets/sheet2.xml", "<f>Sales!C6</f>");
    // Taken back, all is as it was.
    while b.undo().is_some() {}
    assert!(xlsx::write(&b) == xlsx::write(&open()));
}

#[test]
fn a_table_with_new_columns() {
    let mut b = open();
    b.insert_lines(0, false, 1, 1).unwrap();
    // A column without a name makes it no table: formulas say cells.
    assert_eq!(b.lost_tables(), ["Table1"]);
    assert_eq!(
        typed(&b, 0, "D3"),
        "=$C3*(1-Rate)".replace("$C3", "Sales!$C3")
    );
    let all = sound(&xlsx::write(&b));
    assert!(!all.contains_key("xl/tables/table1.xml"));
    assert!(!all["xl/worksheets/sheet1.xml"].contains("tablePart"));
    b.enter(0, at(1, 1), "Price & <b>").unwrap();
    assert!(b.lost_tables().is_empty());
    assert_eq!(typed(&b, 0, "D3"), "=Table1[[#This Row],[Amount]]*(1-Rate)");
    b.enter(0, at(1, 2), "Sum").unwrap();
    assert_eq!(typed(&b, 0, "D3"), "=Sales!$C3*(1-Rate)");
    let all = sound(&xlsx::write(&b));
    let t = &all["xl/tables/table1.xml"];
    assert!(t.contains("<tableColumns count=\"4\"><tableColumn name=\"Item\" id=\"1\" totalsRowLabel=\"Total\"/><tableColumn id=\"4\" name=\"Price &amp; &lt;b&gt;\"/><tableColumn name=\"Sum\" id=\"2\"/><tableColumn name=\"Net of tax\" id=\"3\" dataDxfId=\"0\"/></tableColumns>"), "{t}");
    assert!(t.contains("<filterColumn colId=\"2\">"), "{t}");
    // Without its first row it is none; without all it is not missed.
    b.delete_lines(0, true, 1, 1).unwrap();
    assert_eq!(b.lost_tables().len(), 1);
    sound(&xlsx::write(&b));
}

#[test]
fn sheets_that_go_and_come() {
    let mut b = open();
    b.copy_sheet(0, "Copy").unwrap();
    b.delete_lines(1, true, 2, 1).unwrap();
    let all = sound(&xlsx::write(&b));
    let s = &all["xl/worksheets/sheet4.xml"];
    // The rule's formula, told from a row that is gone, is told from the next.
    assert!(s.contains("<conditionalFormatting sqref=\"B3\">"), "{s}");
    assert!(
        s.contains("<formula>AND($B3&gt;Rate,'Two words'!$A$1=1)</formula>"),
        "{s}"
    );
    assert!(!s.contains("r:id="), "{s}");
    let book = &all["xl/workbook.xml"];
    assert!(
        book.contains(
            "<definedName name=\"_xlnm.Print_Area\" localSheetId=\"2\">Copy!$A$1:$D$7</definedName>"
        ),
        "{book}"
    );
    b.remove_sheet(0).unwrap();
    let all = sound(&xlsx::write(&b));
    for n in [
        "xl/charts/chart1.xml",
        "xl/media/image1.png",
        "xl/tables/table1.xml",
        "xl/comments1.xml",
    ] {
        assert!(!all.contains_key(n), "{n}");
    }
    assert!(all.contains_key("xl/theme/theme1.xml"));
    b.undo().unwrap();
    b.undo().unwrap();
    b.undo().unwrap();
    assert!(xlsx::write(&b) == xlsx::write(&open()));
    // Without the first, the names of the others' places are right.
    b.add_sheet(0, "First").unwrap();
    let all = sound(&xlsx::write(&b));
    let book = &all["xl/workbook.xml"];
    assert!(
        book.contains("<sheet name=\"First\" sheetId=\"1\" r:id=\"rId8\"/><sheet name=\"Sales\""),
        "{book}"
    );
    assert!(all["xl/workbook.xml"].contains("localSheetId=\"1\">Sales!$A$1:$D$8"));
}

#[test]
fn looks_change_only_in_what_was_changed() {
    let mut b = open();
    let one = |p: &str| Area::one(refs::read(p).unwrap());
    b.restyle(0, one("A1"), |l| l.italic = true).unwrap();
    b.restyle(0, one("H1"), |l| l.fill = Some(0x112233))
        .unwrap();
    b.restyle(0, one("K9"), |l| l.bold = true).unwrap();
    b.restyle(0, one("K9"), |l| l.wrap = true).unwrap();
    b.restyle(0, one("K8"), |l| l.format = 0).unwrap();
    let code = b.looks.add_format("0.0000");
    b.restyle(0, one("B3"), |l| l.format = code).unwrap();
    let e = sheet_core::look::Edge {
        line: sheet_core::look::Line::Thin,
        color: None,
    };
    b.restyle(0, one("B9"), |l| l.edges[3] = e).unwrap();
    let d = xlsx::write(&b);
    let all = sound(&d);
    let s = &all["xl/styles.xml"];
    for want in [
        "<numFmts count=\"2\"><numFmt numFmtId=\"170\" formatCode=\"0.000\"/><numFmt numFmtId=\"171\" formatCode=\"0.0000\"/></numFmts>",
        // Its colour, by the theme, and its other words are as they were.
        "<font><b/><i/><sz val=\"11\"/><color theme=\"4\"/><name val=\"Calibri\"/><family val=\"2\"/><scheme val=\"minor\"/></font>",
        "<xf numFmtId=\"170\" fontId=\"3\" fillId=\"2\" borderId=\"1\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\"><alignment horizontal=\"center\" textRotation=\"45\"/><protection locked=\"0\"/></xf>",
        "<xf numFmtId=\"9\" fontId=\"0\" fillId=\"3\" borderId=\"0\" xfId=\"1\" applyFill=\"1\"/>",
        // One of a cell that had none: the file's usual letters.
        "<font><b/><sz val=\"10\"/><name val=\"Arial\"/><family val=\"2\"/></font>",
        "<alignment wrapText=\"1\"/>",
        "<border diagonalUp=\"1\"><left style=\"mediumDashDot\"><color theme=\"4\"/></left><right/><top/><bottom style=\"thin\"><color auto=\"1\"/></bottom><diagonal style=\"thin\"/></border>",
    ] {
        assert!(s.contains(want), "{want} is not in {s}");
    }
    let c = xlsx::read(&d, Tongue::English, 46_383.0).unwrap();
    let look = |b: &Book, p: &str| Look {
        kin: 0,
        format: 0,
        font: 0,
        ..b.look(0, refs::read(p).unwrap()).clone()
    };
    for p in ["A1", "B1", "H1", "B3", "B9"] {
        assert_eq!(look(&b, p), look(&c, p), "{p}");
    }
    assert!(xlsx::write(&c) == d);
}

#[test]
fn cells_that_are_one() {
    let mut b = Book::new("S", Tongue::English);
    for (p, t) in [
        ("B2", ""),
        ("C2", "5"),
        ("B3", "=C2*2"),
        ("C3", "x"),
        ("E1", "7"),
    ] {
        b.enter(0, refs::read(p).unwrap(), t).unwrap();
    }
    assert_eq!(b.merge(0, area("B2:C3")), Ok(2));
    assert_eq!(typed(&b, 0, "B2"), "5");
    assert_eq!(show(&b, 0, "C3"), "");
    assert_eq!(b.sheets[0].merged(at(2, 2)), Some(area("B2:C3")));
    // A formula goes on needing the same cells.
    b.undo().unwrap();
    b.enter(0, at(1, 2), "").unwrap();
    b.enter(0, at(4, 4), "=E1").unwrap();
    assert_eq!(b.merge(0, area("D4:E5")), Ok(0));
    assert_eq!(typed(&b, 0, "D4"), "=E1");
    // Lines put in or taken out.
    b.insert_lines(0, true, 4, 2).unwrap();
    assert_eq!(b.sheets[0].merges, [area("D4:E7")]);
    b.delete_lines(0, false, 4, 1).unwrap();
    assert_eq!(b.sheets[0].merges, [area("D4:D7")]);
    b.delete_lines(0, true, 3, 3).unwrap();
    assert!(b.sheets[0].merges.is_empty());
    for _ in 0..3 {
        b.undo().unwrap();
    }
    assert_eq!(b.sheets[0].merges, [area("D4:E5")]);
    // What would leave a part of it is not done.
    let t = b.copy(0, area("A1:B1"), false).unwrap();
    assert_eq!(b.paste(0, area("C4:C4"), &t, false), Err(Refused::Merged));
    assert_eq!(
        b.fill(0, area("D3:E3"), area("D3:E5")),
        Err(Refused::Merged)
    );
    assert_eq!(b.merge(0, area("E5:F6")), Err(Refused::Merged));
    assert_eq!(b.whole_area(0, area("E5:F6")), area("D4:F6"));
    // One value goes into it, and it is copied as it is.
    let t = b.copy(0, area("E1:E1"), false).unwrap();
    b.paste(0, area("D4:E5"), &t, false).unwrap();
    assert_eq!(
        (show(&b, 0, "D4"), show(&b, 0, "E5")),
        ("7".into(), "".into())
    );
    assert_eq!(b.sheets[0].merges, [area("D4:E5")]);
    let t = b.copy(0, area("D4:E5"), false).unwrap();
    b.paste(0, area("G1:H4"), &t, false).unwrap();
    assert_eq!(
        b.sheets[0].merges,
        [area("D4:E5"), area("G1:H2"), area("G3:H4")]
    );
    // Cut, it goes.
    let t = b.copy(0, area("D4:E5"), true).unwrap();
    b.paste(0, area("E5:E5"), &t, false).unwrap();
    assert_eq!(
        b.sheets[0].merges,
        [area("G1:H2"), area("G3:H4"), area("E5:F6")]
    );
    assert_eq!(show(&b, 0, "E5"), "7");
    b.unmerge(0, area("A1:H2"));
    assert_eq!(b.sheets[0].merges.len(), 2);
    let d = xlsx::write(&b);
    let c = xlsx::read(&d, Tongue::English, 46_383.0).unwrap();
    assert_eq!(b.sheets[0].merges, c.sheets[0].merges);
    while b.undo().is_some() {}
    assert!(b.sheets[0].merges.is_empty() && b.sheets[0].used().is_none());
}

#[test]
fn one_formula_for_many_cells_is_not_cut() {
    let mut b = open();
    let no = Err(Refused::Array);
    assert_eq!(b.enter(0, at(7, 5), "1"), no);
    assert_eq!(b.clear(0, area("F8:G9"), false), no);
    assert_eq!(b.insert_lines(0, true, 7, 1), no);
    assert_eq!(b.delete_lines(0, true, 7, 1), no);
    b.insert_lines(0, true, 6, 1).unwrap();
    assert_eq!(b.enter(0, at(8, 5), "1"), no);
    // A copy has only the values.
    let t = b.copy(0, area("F8:F9"), false).unwrap();
    b.paste(0, area("M1:M1"), &t, false).unwrap();
    assert_eq!(
        (typed(&b, 0, "M1"), typed(&b, 0, "M2")),
        ("20".into(), "40".into())
    );
    b.clear(0, area("F8:F9"), false).unwrap();
    b.enter(0, at(8, 5), "1").unwrap();
    let all = sound(&xlsx::write(&b));
    assert!(!all["xl/worksheets/sheet1.xml"].contains("t=\"array\""));
}

#[test]
fn a_rule_told_from_a_column_that_goes() {
    // Of B3:B4 and D3, told from B3: "the cell after it is more than 1".
    let mut all = parts();
    let sheet = all
        .iter_mut()
        .find(|p| p.0 == "xl/worksheets/sheet1.xml")
        .unwrap();
    let rule = "<formula>AND($B3&gt;Rate,";
    assert!(sheet.1.contains(rule));
    sheet.1 = sheet.1.replace(rule, "<formula>AND(C3&gt;$A4,");
    let mut b = xlsx::read(&pack(&all), Tongue::English, 46_383.0).unwrap();
    b.delete_lines(0, false, 1, 1).unwrap();
    let all = sound(&xlsx::write(&b));
    let s = &all["xl/worksheets/sheet1.xml"];
    // Only D3 is left of it, now C3, and the cell after it is D3.
    assert!(s.contains("<conditionalFormatting sqref=\"C3\">"), "{s}");
    assert!(s.contains("<formula>AND(D3&gt;$A4,"), "{s}");
}

#[test]
fn one_formula_fills_many_cells() {
    let mut all = parts();
    let sheet = &mut all
        .iter_mut()
        .find(|p| p.0 == "xl/worksheets/sheet1.xml")
        .unwrap()
        .1;
    // A row over a column: every one with every other; two of them are
    // beyond what there is. And one row, the same in all rows.
    let row = |r: u32, first: &str, more: &str| {
        let cells: String = more
            .split(' ')
            .map(|p| format!("<c r=\"{p}{r}\"><v>0</v></c>"))
            .collect();
        format!("<row r=\"{r}\">{first}{cells}</row>")
    };
    let array = |p: &str, a: &str, f: &str| {
        format!("<c r=\"{p}\"><f t=\"array\" ref=\"{a}\">{f}</f><v>0</v></c>")
    };
    let rows = [
        row(20, &array("K20", "K20:M22", "K30:L30*N20:N21"), "L M"),
        row(21, "", "K L M"),
        row(22, "", "K L M"),
        row(24, &array("K24", "K24:L25", "K30:L30+1"), "L"),
        row(25, "", "K L"),
        row(26, &array("K26", "K26:K27", "NOBODY(K30:K31)"), "L"),
        row(27, "", "K"),
        // More than are worked out, and a table of "what if": their last
        // values stay until something they need changes.
        row(36, &array("Q36", "Q36:Q536", "K30:K530+1"), "R"),
        row(
            38,
            "<c r=\"K38\"><f t=\"dataTable\" ref=\"K38:L39\" dt2D=\"1\" dtr=\"1\" r1=\"K30\" r2=\"L30\"/><v>7</v></c>",
            "L",
        ),
    ];
    *sheet = sheet.replace("</sheetData>", &format!("{}</sheetData>", rows.concat()));
    let mut b = xlsx::read(&pack(&all), Tongue::English, 46_383.0).unwrap();
    // As the file has them, until something they need changes.
    assert_eq!(
        (show(&b, 0, "K20"), show(&b, 0, "L24")),
        ("0".into(), "0".into())
    );
    for (p, t) in [("K30", "2"), ("L30", "3"), ("N20", "10"), ("N21", "100")] {
        b.enter(0, refs::read(p).unwrap(), t).unwrap();
    }
    let line = |b: &Book, r: u32, cols: &str| -> Vec<String> {
        cols.chars()
            .map(|c| show(b, 0, &format!("{c}{r}")))
            .collect()
    };
    assert_eq!(line(&b, 20, "KLM"), ["20", "30", "#N/A"]);
    assert_eq!(line(&b, 21, "KLM"), ["200", "300", "#N/A"]);
    assert_eq!(line(&b, 22, "KLM"), ["#N/A", "#N/A", "#N/A"]);
    assert_eq!(
        (line(&b, 24, "KL"), line(&b, 25, "KL")),
        (vec!["3".into(), "4".into()], vec!["3".into(), "4".into()])
    );
    assert_eq!(show(&b, 0, "K26"), "#NAME?");
    assert_eq!(show(&b, 0, "Q36"), "#NAME?");
    assert_eq!(show(&b, 0, "K38"), "#NAME?");
    // Told of: those that are not worked out, and no other.
    let told = |b: &Book| {
        b.not_shown()
            .iter()
            .filter(|f| f.what == What::Array)
            .map(|f| f.count)
            .sum::<u32>()
    };
    assert_eq!(told(&b), 3);
    // What another formula needs of it is worked out after it.
    b.enter(0, refs::read("P1").unwrap(), "=SUM(K20:L21)")
        .unwrap();
    b.enter(0, refs::read("K30").unwrap(), "1").unwrap();
    assert_eq!(show(&b, 0, "P1"), "440");
    // A row put in above, and all is found at its new place, also when read again.
    b.insert_lines(0, true, 10, 1).unwrap();
    b.enter(0, refs::read("L31").unwrap(), "5").unwrap();
    assert_eq!(line(&b, 21, "KLM"), ["10", "50", "#N/A"]);
    let mut b = xlsx::read(&xlsx::write(&b), Tongue::English, 46_383.0).unwrap();
    assert_eq!(line(&b, 22, "KL"), ["100", "500"]);
    b.enter(0, refs::read("N22").unwrap(), "1000").unwrap();
    assert_eq!(line(&b, 22, "KL"), ["1000", "5000"]);
}
