// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Files: what is written is read again as it was, and what is broken is
//! told of.

use sheet_core::book::Book;
use sheet_core::csv;
use sheet_core::dates::Tongue;
use sheet_core::look::{Edge, Height, Line, Look, Side};
use sheet_core::refs::{self, Area, at};
use sheet_core::sheet::{Sheet, Value};
use sheet_core::xlsx;
use sheet_core::zip::Broken;

fn put(b: &mut Book, s: usize, place: &str, t: &str) {
    b.enter(s, refs::read(place).unwrap(), t).unwrap();
}

/// A book with something of everything.
pub fn sample() -> Book {
    let mut b = Book::new("ميزانية 2026", Tongue::Arabic);
    b.now = 46_383.5;
    b.add_sheet(1, "Notes & \"more\" <1>").unwrap();
    b.add_sheet(2, "مخفية").unwrap();
    let mut about = b.about(0);
    (about.rtl, about.color) = (true, Some(0x0b6e93));
    b.set_about(0, about).unwrap();
    let mut about = b.about(2);
    (about.hidden, about.grid) = (true, false);
    b.set_about(2, about).unwrap();
    for (place, t) in [
        ("A1", "البند"),
        ("B1", "المبلغ"),
        ("C1", "التاريخ"),
        ("A2", "أجور"),
        ("B2", "1 250 000,50 د.ج"),
        ("C2", "31/1/2026"),
        ("A3", " فراغ قبله وبعده "),
        ("B3", "12,5%"),
        ("C3", "14:30"),
        ("A4", "'=ليست معادلة"),
        ("B4", "=B2*B3"),
        ("A5", "سطر\nثان"),
        ("B5", "=SOMME(B2:B4)"),
        ("C5", "=C2+30"),
        ("A6", "_x0041_ <&> \" '"),
        ("B6", "=1/0"),
        ("C6", "vrai"),
        ("D6", "=\"نص \"&B1&\" <&>\""),
        ("D7", "=SUM(A1:A3*1)"),
        ("D8", "=TEXTJOIN(\";\";TRUE;A1:A2)"),
        ("D9", "=IF(C6;;5)"),
        ("D10", "=SUMPRODUCT((A1:A9=\"أجور\")*1)"),
        ("D11", "=-2^2%"),
        ("E1", "0,1"),
        ("E2", "1e-7"),
        ("E3", "123456789012345680"),
        ("E4", "=1/3"),
        ("XFD1048576", "آخر خلية"),
    ] {
        put(&mut b, 0, place, t);
    }
    put(&mut b, 1, "B2", "=SUM('ميزانية 2026'!B:B)");
    put(&mut b, 1, "C3", "=NA()");
    put(&mut b, 0, "F1", "='Notes & \"more\" <1>'!C3");
    let area = |s| refs::read_area(s).unwrap();
    let font = b.looks.add_font("Sakkal Majalla");
    b.restyle(0, area("A1:C1"), |l| {
        *l = Look {
            font,
            size: 140,
            bold: true,
            italic: true,
            underline: true,
            strike: true,
            color: Some(0xffffff),
            fill: Some(0x0b6e93),
            side: Side::Middle,
            height: Height::Top,
            wrap: true,
            indent: 2,
            ..l.clone()
        }
    })
    .unwrap();
    let e = |line, color| Edge { line, color };
    b.borders(0, area("A1:C6"), true, Some(e(Line::Thin, None)))
        .unwrap();
    b.borders(
        0,
        area("B3:C4"),
        false,
        Some(e(Line::Double, Some(0xff0000))),
    )
    .unwrap();
    b.restyle(0, area("G:H"), |l| l.fill = Some(0xffeecc))
        .unwrap();
    b.restyle(0, area("20:21"), |l| l.bold = true).unwrap();
    b.set_lines(0, false, 0, 0, |r| (r.size, r.chosen) = (217, true));
    b.set_lines(0, false, 3, 3, |r| r.hidden = true);
    b.set_lines(0, true, 4, 4, |r| (r.size, r.chosen) = (53, true));
    b.set_lines(0, true, 30, 32, |r| r.hidden = true);
    b.active = 1;
    b
}

fn same_sheet(a: &Book, x: &Sheet, b: &Book, y: &Sheet) {
    assert_eq!(
        (&x.name, x.rtl, x.grid, x.hidden, x.color),
        (&y.name, y.rtl, y.grid, y.hidden, y.color)
    );
    assert_eq!((x.row, x.col), (y.row, y.col));
    let look = |b: &Book, id: u16| {
        let l = b.looks.get(id).clone();
        (
            b.looks.code(l.format).to_string(),
            b.looks.font(l.font).to_string(),
            Look {
                format: 0,
                font: 0,
                kin: 0,
                ..l
            },
        )
    };
    let text = |b: &Book, v: Value| match v {
        Value::Text(t) => format!("{:?}", b.texts.get(t)),
        v => format!("{v:?}"),
    };
    let cells = |b: &Book, s: &Sheet| {
        let i = b.place(s.id).unwrap();
        let mut v = Vec::new();
        s.each_by_row(Area::ALL, |p, c| {
            v.push((p, text(b, c.value), b.typed(i, p), look(b, c.look)))
        });
        v
    };
    let (p, q) = (cells(a, x), cells(b, y));
    for (p, q) in p.iter().zip(&q) {
        assert_eq!(p, q);
    }
    assert_eq!(p.len(), q.len());
    for (p, q) in [(&x.rows, &y.rows), (&x.cols, &y.cols)] {
        let runs = |b: &Book, a: &sheet_core::sheet::Axis| {
            a.runs()
                .iter()
                .map(|r| (r.from, r.to, r.size, r.hidden, look(b, r.look)))
                .collect::<Vec<_>>()
        };
        assert_eq!(runs(a, p), runs(b, q));
    }
}

#[test]
fn a_file_is_read_as_it_was_written() {
    let b = sample();
    let d = xlsx::write(&b);
    std::fs::create_dir_all("target/files").unwrap();
    std::fs::write("target/files/sample.xlsx", &d).unwrap();
    let c = xlsx::read(&d, Tongue::Arabic, b.now).unwrap();
    assert_eq!(b.sheets.len(), c.sheets.len());
    assert_eq!(c.active, 1);
    for (x, y) in b.sheets.iter().zip(&c.sheets) {
        same_sheet(&b, x, &c, y);
    }
    // And once more, byte for byte.
    assert!(xlsx::write(&c) == d);
}

#[test]
fn a_broken_file_is_told_of() {
    let d = xlsx::write(&sample());
    let read = |d: &[u8]| xlsx::read(d, Tongue::Arabic, 46_383.0).map(|_| ());
    for n in (0..d.len()).step_by(37) {
        assert_eq!(read(&d[..n]), Err(Broken::Damaged), "cut at {n}");
        let mut bad = d.clone();
        bad[n] ^= 0xff;
        let _ = read(&bad);
    }
    assert_eq!(read(b"PK"), Err(Broken::Damaged));
    assert_eq!(read(b"a;b"), Err(Broken::Damaged));
}

/// A file of these parts, whatever is in them.
fn pack(sheet: &str) -> Vec<u8> {
    let mut z = sheet_core::zip::Pack::default();
    z.add(
        "xl/workbook.xml",
        b"<workbook xmlns:r='r'><sheets><sheet name='S' sheetId='1' r:id='x'/></sheets></workbook>",
    );
    z.add("xl/_rels/workbook.xml.rels", b"<Relationships><Relationship Id='x' Type='a/worksheet' Target='/xl/s.xml'/></Relationships>");
    z.add("xl/s.xml", sheet.as_bytes());
    z.finish()
}

#[test]
fn files_of_other_programs() {
    let read = |s: &str| xlsx::read(&pack(s), Tongue::English, 46_383.0);
    let show = |b: &Book, p: &str| {
        b.seen(0, refs::read(p).unwrap())
            .map(|s| s.text)
            .unwrap_or_default()
    };
    // Cells that do not say where they are, texts in parts, one formula for
    // many cells, one that is not understood, and an error in a value.
    let b = read(
        "<x:worksheet xmlns:x='m'><x:sheetData><x:row><x:c><x:v>1</x:v></x:c><x:c t='inlineStr'><x:is><x:r><x:t>a</x:t></x:r><x:r><x:t xml:space='preserve'> b</x:t></x:r><x:rPh><x:t>no</x:t></x:rPh></x:is></x:c></x:row>\
         <x:row><x:c><x:f t='shared' ref='A2:A4' si='0'>A1*2</x:f><x:v>99</x:v></x:c></x:row>\
         <x:row><x:c><x:f t='shared' si='0'/></x:c></x:row><x:row r='4'><x:c r='A4'><x:f t='shared' si='0'></x:f></x:c>\
         <x:c r='C4'><x:f>Table1[[#All],[x]]+1</x:f><x:v>7</x:v></x:c><x:c r='D4'><x:f>_xlfn.SEFAR(1,A1:A2,B1:B2)</x:f><x:v>8</x:v></x:c><x:c r='E4'><x:f>D4+1</x:f></x:c></x:row></x:sheetData></x:worksheet>",
    )
    .unwrap();
    assert_eq!(
        ["A2", "A3", "A4", "B1"].map(|p| show(&b, p)),
        ["2", "4", "8", "a b"]
    );
    assert_eq!(["C4", "D4", "E4"].map(|p| show(&b, p)), ["7", "8", "9"]);
    assert_eq!((b.sheets[0].row, b.sheets[0].col), (26, 83));
    // What is not understood goes back as it came.
    let c = xlsx::read(&xlsx::write(&b), Tongue::English, 46_383.0).unwrap();
    assert_eq!(
        c.typed(0, refs::read("C4").unwrap()),
        "=Table1[[#All],[x]]+1"
    );
    assert_eq!(["C4", "D4", "E4"].map(|p| show(&c, p)), ["7", "8", "9"]);
    // Its value goes when what it needs changes.
    let mut c = c;
    c.enter(0, at(0, 0), "5").unwrap();
    assert_eq!(["D4", "E4"].map(|p| show(&c, p)), ["#NAME?", "#NAME?"]);
    for bad in [
        "<worksheet><sheetData><row r='0'/></sheetData></worksheet>",
        "<worksheet><sheetData><row><c r='XFE1'/></row></sheetData></worksheet>",
        "<worksheet><sheetData><row><c r='A1048577'/></row></sheetData></worksheet>",
        "<worksheet><sheetData><row><c t='s'><v>4</v></c></row></sheetData></worksheet>",
        "<worksheet><sheetData><row><c><v>x</v></c></row></sheetData></worksheet>",
        "<worksheet><sheetData>",
        "<!DOCTYPE a [<!ENTITY b 'c'>]><worksheet/>",
    ] {
        assert_eq!(read(bad).err(), Some(Broken::Damaged), "{bad}");
    }
    let wide = "<worksheet><sheetData><row>".to_string()
        + &"<c><v>1</v></c>".repeat(16_385)
        + "</row></sheetData></worksheet>";
    assert_eq!(read(&wide).err(), Some(Broken::Damaged));
}

#[test]
fn what_files_ask_for() {
    // A ring is no value files know.
    let ring = "<worksheet><sheetData><row><c r='A1'><f>B1</f></c><c r='B1'><f>A1</f></c></row></sheetData></worksheet>";
    let b = xlsx::read(&pack(ring), Tongue::English, 46_383.0).unwrap();
    assert_eq!(b.circles.len(), 1);
    let part = |b: &Book, n: &str| {
        let d = xlsx::write(b);
        let zip = sheet_core::zip::Zip::open(&d).unwrap();
        String::from_utf8(zip.read(n).unwrap().unwrap()).unwrap()
    };
    let sheet = part(&b, "xl/s.xml");
    assert!(
        sheet.contains("<c r=\"A1\"><f>B1</f><v>0</v></c>"),
        "{sheet}"
    );
    // Spaces at the ends are kept only if the file says so.
    let mut b = Book::new("S", Tongue::English);
    put(&mut b, 0, "A1", " x");
    put(&mut b, 0, "A2", "y z");
    let t = part(&b, "xl/sharedStrings.xml");
    assert!(
        t.contains("<t xml:space=\"preserve\"> x</t>") && t.contains("<t>y z</t>"),
        "{t}"
    );
}

#[test]
fn rows_of_text() {
    let mut b = sample();
    assert_eq!(csv::write(&b, 0), None, "the last cell is far away");
    b.clear(0, Area::one(at(1_048_575, 16_383)), true).unwrap();
    let t = csv::write(&b, 0).unwrap();
    assert!(t.starts_with("\u{feff}البند;المبلغ;التاريخ;;0,1;"));
    let small = "a;1,5;31/12/2026\r\n\"x;\"\"y\"\"\nz\";;=1+1\r\n";
    assert_eq!(csv::mark(small), ';');
    let rows = csv::read(small, ';').unwrap();
    assert_eq!(
        rows,
        [["a", "1,5", "31/12/2026"], ["x;\"y\"\nz", "", "=1+1"]]
    );
    for (s, m) in [
        ("a,b\nc,d", ','),
        ("a\tb,c\nd\te", '\t'),
        ("1,5;2\n3;4", ';'),
        ("one", ';'),
        ("", ';'),
        ("\"a;b\",c", ','),
    ] {
        assert_eq!(csv::mark(s), m, "{s:?}");
    }
    let mut b = Book::new("S", Tongue::English);
    put(&mut b, 0, "A1", "two\nlines");
    put(&mut b, 0, "A2", "x");
    assert_eq!(
        csv::write(&b, 0).unwrap(),
        "\u{feff}\"two\nlines\"\r\nx\r\n"
    );
    // A file is opened with its marks, and formulas in it stay texts.
    let b = csv::open(small, "budget", Tongue::Arabic, 46_383.0).unwrap();
    assert_eq!(b.sheets[0].name, "budget");
    let show = |b: &Book, p: &str| {
        b.seen(0, refs::read(p).unwrap())
            .map(|s| s.text)
            .unwrap_or_default()
    };
    assert_eq!(
        ["B1", "C1", "A2", "C2"].map(|p| show(&b, p)),
        ["1,5", "31/12/2026", "x;\"y\"\nz", "=1+1"]
    );
    assert!(!b.can_undo());
    let rows = csv::write(&b, 0).unwrap();
    assert_eq!(rows, format!("\u{feff}{small}"));
    assert!(csv::read(&"\n".repeat(1_048_577), ';').is_none());
}

#[test]
fn a_hundred_thousand_cells() {
    let mut b = Book::new("كبير", Tongue::Arabic);
    let mut text = String::new();
    for r in 1..=20_000 {
        text += &format!(
            "بند {r}\t{}\t{}\t=B{r}*C{r}\t=SUM(B{r}:D{r})\n",
            r % 97,
            r * 3
        );
    }
    b.paste(0, Area::one(at(0, 0)), &text, false).unwrap();
    let t = std::time::Instant::now();
    let d = xlsx::write(&b);
    let wrote = t.elapsed();
    let c = xlsx::read(&d, Tongue::Arabic, b.now).unwrap();
    println!(
        "{} bytes, written in {wrote:?}, read in {:?}",
        d.len(),
        t.elapsed() - wrote
    );
    same_sheet(&b, &b.sheets[0], &c, &c.sheets[0]);
    std::fs::create_dir_all("target/files").unwrap();
    std::fs::write("target/files/large.xlsx", &d).unwrap();
}

/// LibreOffice reads our file and writes its own, which is read here: the
/// same values and formulas. `cargo test --release -- --ignored`.
#[test]
#[ignore = "needs LibreOffice"]
fn another_program_reads_our_file() {
    let soffice = std::env::var("SOFFICE")
        .unwrap_or("/Applications/LibreOffice.app/Contents/MacOS/soffice".into());
    let mut b = sample();
    // It has fewer digits, and no text of `1,5` in a formula's place.
    b.active = 0;
    std::fs::create_dir_all("target/files/other").unwrap();
    std::fs::write("target/files/ours.xlsx", xlsx::write(&b)).unwrap();
    let here = std::env::current_dir().unwrap();
    let ok = std::process::Command::new(soffice)
        .arg(
            format!(
                "-env:UserInstallation=file://{}/target/files/profile",
                here.display()
            )
            .replace(' ', "%20"),
        )
        .args([
            "--headless",
            "--convert-to",
            "xlsx",
            "--outdir",
            "target/files/other",
            "target/files/ours.xlsx",
        ])
        .output()
        .unwrap();
    assert!(ok.status.success(), "{ok:?}");
    let c = xlsx::read(
        &std::fs::read("target/files/other/ours.xlsx").unwrap(),
        Tongue::Arabic,
        b.now,
    )
    .unwrap();
    let mut wrong = Vec::new();
    for (i, (x, y)) in b.sheets.iter().zip(&c.sheets).enumerate() {
        assert_eq!(
            (&x.name, x.rtl, x.grid, x.hidden, x.color),
            (&y.name, y.rtl, y.grid, y.hidden, y.color)
        );
        x.each_by_row(Area::ALL, |p, _| {
            let (s, t) = (b.seen(i, p), c.seen(i, p));
            let (f, g) = (b.typed(i, p), c.typed(i, p));
            let (l, m) = (b.look(i, p), c.look(i, p));
            // It writes formats, letters and `TRUE` in its own way.
            let plain = |l: &Look| Look {
                format: 0,
                font: 0,
                kin: 0,
                ..l.clone()
            };
            let g = g.replace("TRUE()", "TRUE");
            if s.map(|s| s.text) != t.map(|s| s.text)
                || f != g.replace("=TRUE", "TRUE")
                || plain(l) != plain(m)
            {
                wrong.push(format!("{}: {f} is {g}", refs::name(p)));
            }
        });
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
