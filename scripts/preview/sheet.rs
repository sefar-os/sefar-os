// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The pictures of the spreadsheet: every size, both themes, both languages,
// and what opens over it. APP is replaced by the app's folder. With a name
// after the folder, only the pictures with it in their name.
extern crate alloc;
#[path = "APP/src/typing.rs"]
mod typing;
#[path = "APP/src/view.rs"]
mod view;
#[path = "APP/src/window.rs"]
mod window;
#[path = "APP/src/words.rs"]
mod words;
use sefar_sdk::{App, Document, Given, Held, Key, preview::{Step, render}};
use sheet_core::{book::Book, dates::Tongue, look::{Edge, Line, Look, Side}, refs::{at, read_area}, xlsx};

/// The table in the approved drawings: invented figures.
const ROWS: [(&str, &str, u32, u32); 8] = [
    ("Salaries", "أجور الموظفين", 48500000, 41230500),
    ("Bonuses and benefits", "منح وتعويضات", 12800000, 11944200),
    ("Office supplies", "لوازم المكاتب", 3200000, 2187450),
    ("Maintenance", "صيانة العتاد", 2450000, 2612300),
    ("Training", "التكوين", 1900000, 845000),
    ("Transport and missions", "النقل والمهمات", 2750000, 2101600),
    ("Electricity and gas", "الكهرباء والغاز", 4100000, 3688920),
    ("Internet and telephone", "الإنترنت والهاتف", 1350000, 1296000),
];

/// The table as another program would have written it: a title over all the
/// columns, rows that stay, and things that are not shown.
fn foreign(arabic: bool) -> Vec<u8> {
    let mut b = xlsx::read(&budget(arabic), Tongue::Arabic, 46_000.0).unwrap();
    b.merge(0, read_area("A1:F1").unwrap()).unwrap();
    b.merge(0, read_area("A2:F2").unwrap()).unwrap();
    b.merge(0, read_area("B7:B8").unwrap()).unwrap();
    let mut about = b.about(0);
    about.frozen = at(4, 2);
    b.set_about(0, about).unwrap();
    let d = xlsx::write(&b);
    let z = sheet_core::zip::Zip::open(&d).unwrap();
    let mut out = sheet_core::zip::Pack::default();
    for n in z.names() {
        let text = String::from_utf8(z.read(n).unwrap().unwrap()).unwrap();
        let text = if n == "xl/worksheets/sheet1.xml" {
            text.replace("</mergeCells>", "</mergeCells><conditionalFormatting sqref=\"E5:E12\"><cfRule type=\"expression\" priority=\"1\"><formula>E5&lt;0</formula></cfRule></conditionalFormatting><conditionalFormatting sqref=\"F5:F12\"><cfRule type=\"expression\" priority=\"2\"><formula>F5&gt;1</formula></cfRule></conditionalFormatting><dataValidations count=\"1\"><dataValidation type=\"whole\" sqref=\"A5:A12\"><formula1>1</formula1></dataValidation></dataValidations>")
        } else { text };
        out.add(n, text.as_bytes());
    }
    out.finish()
}

fn budget(arabic: bool) -> Vec<u8> {
    let t = |en: &'static str, ar: &'static str| if arabic { ar } else { en };
    let mut b = Book::new(t("Budget", "الميزانية"), if arabic { Tongue::Arabic } else { Tongue::English });
    b.sheets[0].rtl = arabic;
    let mut put = |a: &str, s: &str| {
        let a = read_area(a).unwrap().first();
        b.enter(0, a, s).unwrap();
    };
    put("A1", t("Operating budget 2026", "ميزانية التسيير 2026"));
    put("A2", t("Example figures only", "أرقام للعرض فقط"));
    for (i, h) in [t("No.", "الباب"), t("Item", "البيان"), t("Approved", "المعتمد"), t("Spent", "المستهلك"), t("Left", "الباقي"), t("Used", "النسبة")].iter().enumerate() {
        put(&format!("{}4", (b'A' + i as u8) as char), h);
    }
    for (i, r) in ROWS.iter().enumerate() {
        let n = i + 5;
        put(&format!("A{n}"), &format!("{}", i + 1));
        put(&format!("B{n}"), t(r.0, r.1));
        put(&format!("C{n}"), &r.2.to_string());
        put(&format!("D{n}"), &r.3.to_string());
        put(&format!("E{n}"), &format!("=C{n}-D{n}"));
        put(&format!("F{n}"), &format!("=D{n}/C{n}"));
    }
    put("B13", t("Total", "المجموع"));
    for c in ["C", "D", "E"] {
        put(&format!("{c}13"), &format!("=SUM({c}5:{c}12)"));
    }
    put("F13", "=D13/C13");
    let money = b.looks.add_format(&format!("#,##0.00\\ \"{}\"", t("DA", "د.ج")));
    let percent = b.looks.add_format("0.0%");
    let mut look = |a: &str, f: &dyn Fn(&mut Look)| b.restyle(0, read_area(a).unwrap(), f).unwrap();
    look("A1", &|l| (l.size, l.bold) = (sheet_core::look::SIZES[2], true));
    look("A2", &|l| (l.size, l.color) = (sheet_core::look::SIZES[0], Some(0x7a8696)));
    look("A4:F4", &|l| (l.bold, l.fill, l.side) = (true, Some(0xcfe3f5), Side::Middle));
    look("A5:A12", &|l| l.side = Side::Middle);
    look("C5:E13", &|l| l.format = money);
    look("F5:F13", &|l| l.format = percent);
    look("A13:F13", &|l| (l.bold, l.edges[2]) = (true, Edge { line: Line::Medium, color: None }));
    look("E8", &|l| l.color = Some(0xc62828));
    for (c, w) in [52, 190, 165, 165, 165, 96].into_iter().enumerate() {
        b.set_lines(0, false, c as u32, c as u32, |r| (r.size, r.chosen) = (w, true));
    }
    b.add_sheet(1, t("Expenses", "المصاريف")).unwrap();
    b.add_sheet(2, t("Employees", "الموظفون")).unwrap();
    for (i, s) in [t("Name", "الاسم"), "2026-01-15", "12:30", "TRUE", "=1/0", "3,14159265358979", "12345678901234", t("A text that is long enough to go over the next cells", "نص طويل بما يكفي ليمتد فوق الخلايا المجاورة له"), "=A8&\"!\""].iter().enumerate() {
        b.enter(1, at(i as u32, 0), s).unwrap();
        b.enter(1, at(i as u32, 6), s).unwrap();
    }
    b.enter(1, at(9, 1), t("Several\nlines", "عدة\nأسطر")).unwrap();
    for i in 1..3 { b.sheets[i].rtl = arabic; }
    xlsx::write(&b)
}

fn main() {
    let out = std::env::args().nth(1).unwrap();
    let only = std::env::args().nth(2).unwrap_or_default();
    let sizes = [("small", window::LEAST), ("normal", window::OPENS), ("half", (626, 622)), ("full", (1278, 726))];
    let none = Held::default();
    let shift = Held { shift: true, ctrl: false };
    let ctrl = Held { shift: false, ctrl: true };
    for (name, size) in sizes {
        for what in ["sheet", "empty", "formula", "guess", "format", "ink", "borders", "more", "cell", "column", "tab", "sheets", "ask", "wrong", "other", "size", "fill", "copied", "dark-fill", "far", "rename", "foreign", "details", "find", "replace", "merge", "frozen"] {
            for light in [false, true] {
                for arabic in [false, true] {
                    let f = format!("{name}-{what}-{}-{}", if light { "light" } else { "dark" }, if arabic { "ar" } else { "en" });
                    if !f.contains(&only) { continue; }
                    if only.is_empty() && what != "sheet" && (light != arabic || !["small", "normal"].contains(&name)) { continue; }
                    let mut app = window::Window::new();
                    if what != "empty" {
                        app.given(Given::Document(Document {
                            name: if arabic { "ميزانية 2026.xlsx" } else { "Budget 2026.xlsx" }.into(),
                            data: Some(if ["foreign", "details", "merge", "frozen"].contains(&what) { foreign(arabic) } else { budget(arabic) }), read_only: false, index: 0, count: 1,
                        }));
                    }
                    let (w, h) = size;
                    // From the start of the page, as it reads.
                    let x = |x: i32| if arabic { w - 1 - x } else { x };
                    let text = |s: &str| s.chars().map(|c| Step::Key(Key::Char(c))).collect::<Vec<_>>();
                    let col = 44 + 52 + 190;
                    let mut steps = vec![Step::Draw];
                    // C5, and down to C12.
                    let go = |steps: &mut Vec<Step>, a: &str| {
                        steps.push(Step::Key(Key::Ctrl('g')));
                        steps.push(Step::Draw);
                        steps.push(Step::Key(Key::Ctrl('a')));
                        steps.extend(a.chars().map(|c| Step::Key(Key::Char(c))));
                        steps.push(Step::Key(Key::Enter));
                        steps.push(Step::Draw);
                    };
                    match what {
                        "empty" => {}
                        "sheet" => go(&mut steps, "E5:E12"),
                        "formula" => {
                            go(&mut steps, "E13");
                            steps.extend(text("=SUM(C5:C12)-SUM("));
                            steps.push(Step::Draw);
                            for _ in 0..8 { steps.push(Step::Held(Key::Up, none)); }
                            steps.push(Step::Draw);
                        }
                        "guess" => {
                            go(&mut steps, "E13");
                            steps.extend(text("=SUM(C5:C12)-SU"));
                        }
                        "format" => {
                            go(&mut steps, "C5");
                            steps.push(Step::Click(x(if w < 560 { 210 } else { 250 }), 25));
                        }
                        "ink" if w >= 800 => { go(&mut steps, "C5"); steps.push(Step::Click(x(638), 25)); }
                        "borders" if w >= 800 => { go(&mut steps, "B5:D9"); steps.push(Step::Click(x(714), 25)); }
                        "more" => steps.push(Step::Click(x(w - 29), 25)),
                        "cell" => steps.push(Step::Right(x(col + 40), 92 + 22 + 90)),
                        "column" => steps.push(Step::Right(x(col + 40), 92 + 10)),
                        "tab" => steps.push(Step::Right(x(50), h - 18)),
                        "sheets" if w < 560 => steps.push(Step::Click(x(50), h - 18)),
                        "ask" => { steps.extend(text("5")); steps.push(Step::Key(Key::Enter)); steps.push(Step::Draw); steps.push(Step::Key(Key::Ctrl('o'))); }
                        "wrong" => { go(&mut steps, "E13"); steps.extend(text("=SUM(C5:C12)-)")); steps.push(Step::Key(Key::Enter)); steps.push(Step::Draw);}
                        "other" if w >= 560 => steps.push(Step::Click(x(130), h - 18)),
                        "size" => steps.push(Step::Holding((x(44 + 51), 100), (x(44 + 51 + 60), 100))),
                        "fill" => {
                            go(&mut steps, "B5");
                            // The handle is at the end of B5.
                            steps.push(Step::Holding((x(col - 1), 92 + 22 + 34 + 4 * 26 - 1), (x(col - 20), 92 + 22 + 34 + 6 * 26 + 10)));
                        }
                        "copied" => { go(&mut steps, "B5:C8"); steps.push(Step::Key(Key::Ctrl('c'))); steps.push(Step::Draw); steps.push(Step::Held(Key::Down, none)); }
                        "dark-fill" => { go(&mut steps, "B5:C8"); steps.push(Step::Held(Key::Down, shift)); }
                        "far" => steps.push(Step::Held(Key::Down, ctrl)),
                        "rename" if w >= 560 => { steps.push(Step::Click(x(50), h - 18)); steps.push(Step::Draw); steps.extend(text("2027")); }
                        "foreign" => go(&mut steps, "E5:E12"),
                        "details" => steps.push(Step::Click(x(w - 80), 92 + 19)),
                        "merge" => { steps.push(Step::Click(x(w - 27), 92 + 19)); go(&mut steps, "A1:F1"); }
                        "frozen" => { steps.push(Step::Click(x(w - 27), 92 + 19)); go(&mut steps, "H40"); }
                        "find" | "replace" => {
                            steps.push(Step::Key(Key::Ctrl(if what == "find" { 'f' } else { 'h' })));
                            steps.push(Step::Draw);
                            steps.extend(text(if arabic { "ال" } else { "an" }));
                            if what == "replace" { steps.push(Step::Key(Key::Tab)); steps.extend(text("X")); }
                        }
                        _ => continue,
                    }
                    let px = render(&mut app, size, light, arabic, &steps);
                    let raw: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    std::fs::write(format!("{out}/{f}.{}x{}.rgb", size.0, size.1), raw).unwrap();
                }
            }
        }
    }
}
