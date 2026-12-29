// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The window with clicks and keys, on the developer's computer
//! (`python3 -I scripts/preview-app.py test`). No system is under it.

use super::*;
use sefar_sdk::preview::{Screen, Step};

/// A window of the app, and what the tests do to it.
struct Hand {
    s: Screen,
    w: Window,
    size: (i32, i32),
}

const CTRL: Held = Held {
    shift: false,
    ctrl: true,
};
const SHIFT: Held = Held {
    shift: true,
    ctrl: false,
};
const BOTH: Held = Held {
    shift: true,
    ctrl: true,
};

impl Hand {
    fn new(arabic: bool) -> Hand {
        Hand::sized(OPENS, arabic)
    }

    fn sized(size: (i32, i32), arabic: bool) -> Hand {
        let mut h = Hand {
            s: Screen::new(size, true, arabic),
            w: Window::new(),
            size,
        };
        h.go(&[]);
        h
    }

    fn go(&mut self, steps: &[Step]) {
        self.s.steps(&mut self.w, steps);
    }

    /// Typed one by one; `\n` is Enter, `\t` is Tab.
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            let k = match c {
                '\n' => Key::Enter,
                '\t' => Key::Tab,
                c => Key::Char(c),
            };
            self.go(&[Step::Key(k)]);
        }
    }

    fn key(&mut self, k: Key) {
        self.go(&[Step::Key(k)]);
    }

    fn held(&mut self, k: Key, held: Held) {
        self.go(&[Step::Held(k, held)]);
    }

    /// The middle of a cell in the window.
    fn at(&mut self, name: &str) -> (i32, i32) {
        let r = self.rect(name);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    fn grid(&mut self) -> Grid {
        let (w, h) = self.size;
        let top = self.w.top(w);
        let r = Rect::new(0, top, w, h - top - FOOT);
        Grid::new(&self.w.b, &mut self.w.v, &mut self.w.heights, r)
    }

    fn rect(&mut self, name: &str) -> Rect {
        let a = refs::read_area(name).unwrap();
        self.grid().rect(a).expect("the cell is not in view")
    }

    fn click(&mut self, name: &str) {
        let (x, y) = self.at(name);
        // Not twice at one place.
        libsefar::time_goes_on(1000);
        self.go(&[Step::Click(x, y)]);
    }

    fn drag(&mut self, from: &str, to: &str) {
        libsefar::time_goes_on(1000);
        let (from, to) = (self.at(from), self.at(to));
        self.go(&[Step::Drag(from, to)]);
    }

    /// What a cell of the sheet shown shows.
    fn get(&self, name: &str) -> String {
        let a = refs::read_area(name).unwrap().first();
        let seen = self
            .w
            .b
            .seen(self.w.s(), a)
            .map(|s| s.text)
            .unwrap_or_default();
        seen.replace('\u{a0}', " ")
    }

    fn typed(&self, name: &str) -> String {
        self.w
            .b
            .typed(self.w.s(), refs::read_area(name).unwrap().first())
    }

    fn cur(&self) -> String {
        refs::name(self.w.v.cur)
    }

    fn sel(&self) -> String {
        refs::area_name(self.w.v.sel)
    }

    fn asked(&mut self) -> Vec<Ask> {
        core::mem::take(&mut self.s.asks)
    }

    /// Click on what the question's button says: the places are the SDK's.
    fn answer(&mut self, i: usize) {
        // Enter is the first button, Escape the last one.
        match i {
            0 => self.key(Key::Enter),
            _ => self.key(Key::Escape),
        }
    }

    fn open(&mut self, name: &str, data: Vec<u8>) {
        self.w.given(Given::Document(Document {
            name: name.into(),
            data: Some(data),
            read_only: false,
            index: 0,
            count: 1,
        }));
        self.go(&[]);
    }

    fn saved(&mut self, how: Saved, name: &str) {
        self.w.given(Given::Saved(how, name.into()));
        self.go(&[]);
    }
}

#[test]
fn a_column_is_typed_and_added_up() {
    let mut h = Hand::new(false);
    h.keys("Rent\t45000\nPaper\t1250,5\nTotal\t");
    assert_eq!(h.cur(), "B3");
    h.keys("=SUM(B1:B2)\n");
    assert_eq!((h.get("B3"), h.cur()), ("46250,5".into(), "A4".into()));
    assert_eq!(
        (h.get("A2"), h.get("B2")),
        ("Paper".into(), "1250,5".into())
    );
    // Enter and Tab go back with Shift.
    h.held(Key::Enter, SHIFT);
    h.key(Key::Right);
    assert_eq!(h.cur(), "B3");
    h.keys("9");
    h.key(Key::Escape);
    assert_eq!(h.get("B3"), "46250,5");
    h.key(Key::Delete);
    assert_eq!(h.get("B3"), "");
    h.key(Key::Ctrl('z'));
    assert_eq!(h.get("B3"), "46250,5");
    h.key(Key::Ctrl('y'));
    assert_eq!(h.get("B3"), "");
    // One of each thing typed is taken back with one key.
    for _ in 0..7 {
        h.key(Key::Ctrl('z'));
    }
    assert!(!h.w.b.can_undo() && h.w.b.sheets[0].used().is_none());
}

#[test]
fn an_arabic_sheet_goes_to_the_left() {
    let mut h = Hand::new(true);
    assert!(h.w.b.sheets[0].rtl);
    h.key(Key::Left);
    assert_eq!(h.cur(), "B1");
    h.held(Key::Left, SHIFT);
    assert_eq!(h.sel(), "B1:C1");
    h.key(Key::Right);
    assert_eq!(h.cur(), "A1");
    let (a, b) = (h.at("A1"), h.at("B1"));
    assert!(b.0 < a.0);
    h.click("C4");
    h.keys("إيجار");
    // Keys while typing leave the cell.
    h.key(Key::Left);
    assert_eq!((h.get("C4"), h.cur()), ("إيجار".into(), "D4".into()));
    h.drag("B2", "D5");
    assert_eq!(h.sel(), "B2:D5");
    // The end of column B is its left edge.
    let r = h.rect("B1");
    h.go(&[Step::Drag((r.x, 100), (r.x - 40, 100))]);
    assert_eq!(h.w.b.sheets[0].cols.size(1, 96), 136);
    assert_eq!(h.rect("B1").w, 136);
}

#[test]
fn the_mouse_selects_and_makes_wider() {
    let mut h = Hand::new(false);
    h.drag("B2", "D6");
    assert_eq!((h.sel(), h.cur()), ("B2:D6".into(), "B2".into()));
    let (x, y) = h.at("E8");
    h.go(&[Step::ClickWith(x, y, SHIFT)]);
    assert_eq!((h.sel(), h.cur()), ("B2:E8".into(), "B2".into()));
    // Quicker than the pictures.
    let (from, to) = (h.at("C3"), h.at("D4"));
    h.go(&[Step::Flick(from, to)]);
    assert_eq!(h.sel(), "C3:D4");
    // A column by its letter, several by dragging, rows by their numbers.
    let (b, d) = (h.at("B1").0, h.at("D1").0);
    h.go(&[Step::Click(b, 100)]);
    assert_eq!((h.sel(), h.cur()), ("B:B".into(), "B1".into()));
    h.go(&[Step::Drag((d, 100), (b, 100))]);
    assert_eq!(h.sel(), "B:D");
    let y = h.at("A3").1;
    h.go(&[Step::Click(20, y)]);
    assert_eq!(h.sel(), "3:3");
    h.go(&[Step::Click(20, 100)]);
    assert_eq!(h.w.v.sel, Area::ALL);
    // Wider, for all the columns selected.
    h.go(&[Step::Drag((b, 100), (d, 100))]);
    let r = h.rect("C1");
    h.go(&[Step::Drag((r.x + r.w, 100), (r.x + r.w + 30, 100))]);
    let w = |h: &Hand, c| h.w.b.sheets[0].cols.size(c, 96);
    assert_eq!(
        (w(&h, 0), w(&h, 1), w(&h, 2), w(&h, 3), w(&h, 4)),
        (96, 126, 126, 126, 96)
    );
    h.key(Key::Ctrl('z'));
    assert_eq!((w(&h, 1), w(&h, 3)), (96, 96));
    // Twice on the edge: as wide as what is in it.
    h.click("A1");
    h.keys("a rather long text in here\n");
    let r = h.rect("A1");
    libsefar::time_goes_on(1000);
    h.go(&[Step::Click(r.x + r.w, 100), Step::Click(r.x + r.w, 100)]);
    assert!((150..260).contains(&w(&h, 0)), "{}", w(&h, 0));
    // To nothing: hidden, and shown again from the menu's own act.
    let r = h.rect("B1");
    h.go(&[Step::Drag((r.x + r.w, 100), (r.x - 20, 100))]);
    assert!(h.w.b.sheets[0].cols.get(1).hidden);
    h.click("A1");
    h.key(Key::Right);
    assert_eq!(h.cur(), "C1");
}

#[test]
fn the_little_square_fills() {
    let mut h = Hand::new(false);
    h.keys("1\n2\n");
    h.drag("A1", "A2");
    let r = h.rect("A2");
    let to = h.at("A6");
    h.go(&[Step::Drag((r.x + r.w - 1, r.y + r.h - 2), to)]);
    let all: Vec<String> = (1..8).map(|i| h.get(&format!("A{i}"))).collect();
    assert_eq!(all, ["1", "2", "3", "4", "5", "6", ""]);
    assert_eq!(h.sel(), "A1:A6");
    // The foot adds them up.
    let s = h.w.stats();
    assert_eq!((s.filled, s.numbers, s.sum), (6, 6, 21.0));
    h.keys("7\n");
    // In a selection Enter goes round in it.
    assert_eq!((h.cur(), h.sel()), ("A2".into(), "A1:A6".into()));
}

#[test]
fn cells_are_named_by_pointing_at_them() {
    let mut h = Hand::new(false);
    h.keys("10\n20\n30\n");
    h.click("C1");
    h.keys("=");
    h.click("A1");
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=A1");
    // Another one, in its place; then after a sign.
    h.click("A2");
    h.keys("+");
    h.click("A3");
    h.keys("*SUM(");
    h.drag("A1", "A3");
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=A2+A3*SUM(A1:A3");
    // The bracket left out is put in.
    h.key(Key::Enter);
    assert_eq!(
        (h.typed("C1"), h.get("C1"), h.cur()),
        ("=A2+A3*SUM(A1:A3)".into(), "1820".into(), "C2".into())
    );
    // With the arrows, from the cell itself.
    h.keys("=");
    h.key(Key::Left);
    h.key(Key::Left);
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=A2");
    h.held(Key::Down, SHIFT);
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=A2:A3");
    h.key(Key::Escape);
    // A whole column by its letter, and a cell of another sheet.
    h.w.add_sheet();
    h.go(&[]);
    assert_eq!(h.w.s(), 1);
    h.keys("=SUM(");
    // The first sheet's name, in the foot.
    h.go(&[Step::Click(30, h.size.1 - 18)]);
    assert_eq!(h.w.s(), 0);
    let x = h.at("A1").0;
    h.go(&[Step::Click(x, 100)]);
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=SUM(Sheet1!A:A");
    h.keys(")\n");
    assert_eq!(
        (h.w.s(), h.typed("A1"), h.get("A1")),
        (1, "=SUM(Sheet1!A:A)".into(), "60".into())
    );
}

#[test]
fn a_name_of_cells_is_fixed() {
    let mut h = Hand::new(false);
    h.keys("2\n3\n");
    h.click("C1");
    h.keys("=A1");
    let mut all = Vec::new();
    for _ in 0..3 {
        // The button that takes the place of `fx`.
        libsefar::time_goes_on(1000);
        h.go(&[Step::Click(121, 71)]);
        all.push(String::from(h.w.typing.as_ref().unwrap().text.text()));
    }
    assert_eq!(all, ["=$A$1", "=A$1", "=$A1"]);
    h.key(Key::Ctrl('t'));
    h.key(Key::Ctrl('t'));
    h.keys("*A1\n");
    assert_eq!(
        (h.typed("C1"), h.get("C1")),
        ("=$A$1*A1".into(), "4".into())
    );
    h.click("C1");
    let (r, to) = (h.rect("C1"), h.at("C2"));
    h.go(&[Step::Drag((r.x + r.w - 1, r.y + r.h - 2), to)]);
    assert_eq!(
        (h.typed("C2"), h.get("C2")),
        ("=$A$1*A2".into(), "6".into())
    );
    // An area of another sheet, and whole columns.
    h.w.add_sheet();
    h.click("B2");
    h.keys("=SUM(Sheet1!A1:B2");
    h.key(Key::Ctrl('t'));
    assert_eq!(
        h.w.typing.as_ref().unwrap().text.text(),
        "=SUM(Sheet1!$A$1:$B$2"
    );
    h.keys(";A:A");
    h.key(Key::Ctrl('t'));
    assert_eq!(
        h.w.typing.as_ref().unwrap().text.text(),
        "=SUM(Sheet1!$A$1:$B$2;$A:$A"
    );
}

#[test]
fn names_of_functions_are_finished() {
    let mut h = Hand::new(false);
    h.keys("=su");
    let (_, v) = h.w.typing.as_ref().unwrap().guesses(&h.w.b).unwrap();
    assert_eq!(v[0].en, "SUM");
    h.key(Key::Tab);
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=SUM(");
    h.keys("1;2)-vl");
    h.key(Key::Enter);
    assert_eq!(
        h.w.typing.as_ref().unwrap().text.text(),
        "=SUM(1;2)-VLOOKUP("
    );
    h.key(Key::Escape);
    // By the mouse: the second line of the list, under the cell.
    h.keys("=sum");
    let r = h.rect("A1");
    h.go(&[Step::Click(r.x + 60, r.y + r.h + 6 + 6 + 36 + 18)]);
    let t = h.w.typing.as_ref().unwrap();
    assert_eq!((t.text.text(), h.cur()), ("=SUMIF(", "A1".into()));
    h.key(Key::Escape);
    // A French name is understood, and kept in English.
    h.keys("=SOMME(2;3)\n");
    assert_eq!(
        (h.typed("A1"), h.get("A1")),
        ("=SUM(2;3)".into(), "5".into())
    );
    // The list is sent away, then the typing.
    h.keys("=su");
    h.key(Key::Escape);
    assert!(h.w.typing.is_some());
    h.key(Key::Escape);
    assert!(h.w.typing.is_none());
}

#[test]
fn a_formula_that_is_wrong_stays() {
    let mut h = Hand::new(true);
    h.keys("=1+)\n");
    assert!(h.w.typing.is_some() && h.w.note.is_some());
    // Neither a click elsewhere nor saving loses it.
    h.click("C3");
    h.key(Key::Ctrl('s'));
    assert_eq!((h.cur(), h.asked().len()), ("A1".into(), 0));
    h.key(Key::Escape);
    // A ring names its way.
    h.keys("=B1\n");
    h.click("B1");
    h.keys("=A1\n");
    let note = h.w.note.clone().unwrap();
    assert!(note.contains("A1") && note.contains("B1"), "{note}");
    h.key(Key::Escape);
    assert_eq!(h.get("B1"), "");
}

#[test]
fn text_is_changed_in_its_cell() {
    let mut h = Hand::new(false);
    h.keys("one two\n");
    h.click("A1");
    let (x, y) = h.at("A1");
    h.go(&[Step::Click(x, y)]);
    assert!(h.w.typing.as_ref().is_some_and(|t| t.stay));
    h.keys(" three");
    // The arrows move in the text.
    for _ in 0..3 {
        h.key(Key::Left);
    }
    h.keys("X\n");
    assert_eq!(h.get("A1"), "one two thXree");
    // A break in the line gives the row room.
    h.click("A1");
    h.key(Key::Ctrl('e'));
    h.key(Key::Char('\n'));
    h.keys("below\n");
    assert_eq!(h.typed("A1"), "one two thXree\nbelow");
    assert!(h.rect("A1").h > 40, "{}", h.rect("A1").h);
    // In the line over the cells, and to finish with a click elsewhere.
    h.click("B2");
    h.go(&[Step::Click(400, 70)]);
    h.keys("in the line");
    h.click("D4");
    assert_eq!((h.get("B2"), h.cur()), ("in the line".into(), "D4".into()));
    // Nothing changed, nothing to take back.
    let n = h.w.b.changes;
    h.click("B2");
    h.key(Key::Ctrl('e'));
    h.key(Key::Enter);
    assert_eq!(h.w.b.changes, n);
}

#[test]
fn looks_are_given_with_the_tools() {
    let mut h = Hand::new(false);
    h.keys("1500000\n2\n");
    h.drag("A1", "A2");
    // The list of formats: the third line is the dinar.
    h.go(&[Step::Click(240, 25)]);
    assert!(h.w.has(Pop::Formats));
    h.go(&[Step::Click(240, 44 + 5 + 6 + 2 * 36 + 18)]);
    assert!(!h.w.card.is_open());
    assert_eq!(
        (h.get("A1"), h.get("A2")),
        ("1 500 000,00 DA".into(), "2,00 DA".into())
    );
    // The column has room for it now, and one key takes all of it back.
    let wide = h.w.b.sheets[0].cols.size(0, 96);
    assert!(wide > 110, "{wide}");
    h.key(Key::Ctrl('z'));
    assert_eq!(
        (h.get("A1"), h.w.b.sheets[0].cols.size(0, 96)),
        ("1500000".into(), 96)
    );
    h.key(Key::Ctrl('y'));
    assert_eq!(h.w.b.sheets[0].cols.size(0, 96), wide);
    h.key(Key::Ctrl('b'));
    assert!(h.w.b.look(0, at(1, 0)).bold);
    // Without decimals.
    h.w.decimals(false);
    h.w.decimals(false);
    assert_eq!(h.get("A1"), "1 500 000 DA");
    // Several at once; the sum is under each column.
    h.click("B1");
    h.keys("3\n4\n");
    h.drag("A1", "B2");
    h.w.sum();
    assert_eq!(
        (h.typed("A3"), h.typed("B3"), h.get("B3")),
        ("=SUM(A1:A2)".into(), "=SUM(B1:B2)".into(), "7".into())
    );
    h.key(Key::Ctrl('z'));
    assert_eq!((h.typed("A3"), h.typed("B3")), ("".into(), "".into()));
    // From one cell: the numbers over it, to be looked at first.
    h.click("B3");
    h.w.sum();
    assert_eq!(h.w.typing.as_ref().unwrap().text.text(), "=SUM(B1:B2)");
    h.key(Key::Enter);
    assert_eq!(h.get("B3"), "7");
}

#[test]
fn cells_are_copied_and_moved() {
    let mut h = Hand::new(false);
    h.keys("5\n=A1*2\n");
    h.drag("A1", "A2");
    h.key(Key::Ctrl('c'));
    assert_eq!(h.s.copied.as_deref(), Some("5\n10\n"));
    h.click("C1");
    h.key(Key::Ctrl('v'));
    h.go(&[]);
    assert_eq!((h.typed("C2"), h.sel()), ("=C1*2".into(), "C1:C2".into()));
    h.click("D1");
    h.held(Key::Ctrl('v'), BOTH);
    h.go(&[]);
    assert_eq!(h.typed("D2"), "10");
    h.drag("A1", "A2");
    h.key(Key::Ctrl('x'));
    h.click("A5");
    h.key(Key::Ctrl('v'));
    h.go(&[]);
    assert_eq!((h.typed("A2"), h.typed("A6")), ("".into(), "=A5*2".into()));
    // From another program.
    h.click("F1");
    h.go(&[Step::Paste("a\t1\nb\t2\n")]);
    assert_eq!((h.get("F2"), h.get("G2")), ("b".into(), "2".into()));
    // Into a cell being typed: into its text.
    h.keys("x");
    h.go(&[Step::Paste("yz\n")]);
    h.key(Key::Enter);
    assert_eq!(h.get("F1"), "xyz");
}

#[test]
fn a_file_is_saved_and_opened_again() {
    let mut h = Hand::new(true);
    h.keys("إيجار\t45000 دج\nورق\t1250\n");
    assert!(matches!(h.asked()[..], [Ask::Changed(true)]));
    h.key(Key::Ctrl('s'));
    let mut asks = h.asked();
    let Some(Ask::SaveAs(data, name)) = asks.pop() else {
        panic!("not asked to save")
    };
    assert_eq!(name, "بلا عنوان.xlsx");
    // Changed again before the answer: still not saved then.
    h.keys("1\n");
    h.saved(Saved::Done, "ميزانية.xlsx");
    assert!(h.w.is_changed());
    h.key(Key::Ctrl('s'));
    assert!(matches!(h.asked()[..], [Ask::Save(_)]));
    h.saved(Saved::Done, "ميزانية.xlsx");
    assert!(!h.w.is_changed());
    assert!(matches!(h.asked()[..], [Ask::Changed(false)]));
    let mut again = Hand::new(true);
    again.open("ميزانية.xlsx", data);
    assert_eq!(
        (again.get("A1"), again.get("B1"), again.get("B2")),
        ("إيجار".into(), "45 000 د.ج".into(), "1250".into())
    );
    assert!(again.w.b.sheets[0].rtl && !again.w.is_changed() && !again.w.b.can_undo());
    again.key(Key::Ctrl('s'));
    assert!(matches!(again.asked()[..], [Ask::Save(_)]));
}

#[test]
fn nothing_is_lost_without_a_question() {
    let mut h = Hand::new(false);
    h.keys("1\n");
    h.asked();
    h.key(Key::Ctrl('o'));
    assert!(matches!(h.w.asked, Some(Asked::Leave(Then::Open))));
    // Left as it is.
    h.answer(2);
    assert!(h.w.asked.is_none() && h.asked().is_empty() && h.w.is_changed());
    // Saved first, then the other file.
    h.key(Key::Ctrl('o'));
    h.answer(0);
    assert!(matches!(h.asked()[..], [Ask::SaveAs(..)]));
    h.saved(Saved::Done, "a.xlsx");
    assert!(matches!(h.asked()[..], [Ask::Open, Ask::Changed(false)]));
    // The saving did not work: it stays.
    h.keys("2\n");
    assert!(!h.w.close());
    h.go(&[]);
    h.answer(0);
    h.saved(Saved::Failed, "");
    assert!(!h.s.quit && h.w.is_changed() && h.w.note.is_some());
    h.key(Key::Ctrl('s'));
    h.saved(Saved::Done, "a.xlsx");
    assert!(h.w.close());
    // A damaged file is told, and nothing can be saved over it.
    h.asked();
    h.open("b.xlsx", b"PK\x03\x04 not really".to_vec());
    assert!(matches!(h.w.asked, Some(Asked::Told(..))));
    assert!(h.asked().iter().any(|a| matches!(a, Ask::Fresh)));
    h.answer(0);
    h.key(Key::Ctrl('s'));
    assert!(matches!(h.asked().last(), Some(Ask::SaveAs(..))));
}

#[test]
fn a_text_file_keeps_values_only_and_says_so() {
    let mut h = Hand::new(false);
    h.open("list.csv", "name;amount\nrent;1500,5\n".into());
    assert_eq!((h.get("B2"), h.w.csv), ("1500,5".into(), true));
    h.click("B3");
    h.keys("7\n");
    h.asked();
    h.key(Key::Ctrl('s'));
    match &h.asked()[..] {
        [Ask::Save(d)] => assert!(String::from_utf8_lossy(d).contains("rent;1500,5")),
        _ => panic!("not saved"),
    }
    h.saved(Saved::Done, "list.csv");
    h.keys("=B2*2\n");
    h.asked();
    h.key(Key::Ctrl('s'));
    assert!(matches!(h.w.asked, Some(Asked::Text)) && h.asked().is_empty());
    h.answer(0);
    assert!(matches!(&h.asked()[..], [Ask::SaveAs(_, n)] if n == "list.xlsx"));
    h.saved(Saved::Done, "list.xlsx");
    assert!(!h.w.csv);
    // A copy as text changes nothing about the file.
    h.w.act_for_test(Act::SaveText);
    assert!(h.w.exporting);
    h.saved(Saved::Done, "copy.csv");
    assert!(!h.w.csv && h.w.name == "list.xlsx");
}

#[test]
fn unsaved_work_is_kept_and_found() {
    let mut h = Hand::new(false);
    h.keys("1\n");
    h.asked();
    libsefar::time_goes_on(DRAFTS + 1);
    h.go(&[]);
    let mut asks = h.asked();
    let Some(Ask::Draft(Some(d))) = asks.pop() else {
        panic!("not kept")
    };
    // Not again while nothing changes.
    libsefar::time_goes_on(DRAFTS + 1);
    h.go(&[]);
    assert!(h.asked().is_empty());
    let mut new = Hand::new(false);
    new.w.draft("2026-12-27 14:20".into(), d.clone());
    new.go(&[]);
    new.answer(0);
    assert_eq!(new.get("A1"), "1");
    assert!(new.w.is_changed(), "it is in no file yet");
    // Once it is in a file, the copy goes.
    new.asked();
    new.key(Key::Ctrl('s'));
    new.saved(Saved::Done, "a.xlsx");
    assert!(matches!(
        new.asked()[..],
        [Ask::SaveAs(..), Ask::Changed(false), Ask::Draft(None)]
    ));
    // Not wanted: the file stays as it is.
    let mut no = Hand::new(false);
    no.w.draft("14:20".into(), d);
    no.go(&[]);
    no.answer(1);
    assert!(no.get("A1").is_empty() && !no.w.is_changed());
    // And the copy stays, until something newer is saved.
    assert!(no.asked().is_empty());
    no.keys("2\n");
    no.key(Key::Ctrl('s'));
    no.saved(Saved::Done, "b.xlsx");
    assert!(matches!(
        no.asked()[..],
        [
            Ask::Changed(true),
            Ask::SaveAs(..),
            Ask::Changed(false),
            Ask::Draft(None)
        ]
    ));
}

#[test]
fn sheets_and_lines_come_and_go() {
    let mut h = Hand::new(false);
    h.keys("1\n2\n3\n");
    // The menu of a row's number: its fourth line puts one in.
    let y = h.at("A2").1;
    h.go(&[Step::Right(20, y)]);
    assert!(h.w.menu.is_open());
    assert_eq!(h.sel(), "2:2");
    h.go(&[Step::Click(20 + 60, y + 6 + 3 * 36 + 18)]);
    assert_eq!((h.get("A2"), h.get("A3")), ("".into(), "2".into()));
    h.w.act_for_test(Act::Delete(true));
    assert_eq!(h.get("A2"), "2");
    // The plus beside the names.
    h.go(&[Step::Click(10 + 76 + 14, h.size.1 - 18)]);
    assert_eq!(
        (h.w.b.sheets.len(), h.w.s()),
        (2, 1),
        "{}",
        h.w.b.sheets[0].name
    );
    h.w.act_for_test(Act::Rename);
    h.go(&[]);
    h.keys("Costs\n");
    assert_eq!(h.w.b.sheets[1].name, "Costs");
    assert!(h.w.naming.is_none());
    h.w.act_for_test(Act::Rename);
    h.go(&[]);
    h.keys("Sheet1\n");
    assert!(h.w.note.is_some() && h.w.b.sheets[1].name == "Costs");
    h.keys("8\n");
    h.w.act_for_test(Act::DeleteSheet);
    h.go(&[]);
    h.answer(0);
    assert_eq!((h.w.b.sheets.len(), h.w.s()), (1, 0));
    h.key(Key::Ctrl('z'));
    assert_eq!(
        (h.w.b.sheets.len(), h.w.b.sheets[1].name.as_str()),
        (2, "Costs")
    );
    h.w.show(h.w.b.sheets[1].id);
    h.w.act_for_test(Act::HideSheet);
    h.go(&[]);
    assert_eq!(h.w.s(), 0);
    h.w.act_for_test(Act::HideSheet);
    assert!(h.w.note.is_some(), "the last one stays");
}

#[test]
fn keys_go_far() {
    let mut h = Hand::new(false);
    h.keys("1\n2\n3\n\n5\n");
    h.held(Key::Home, CTRL);
    h.held(Key::Down, CTRL);
    assert_eq!(h.cur(), "A3");
    h.held(Key::Down, CTRL);
    assert_eq!(h.cur(), "A5");
    h.held(Key::Down, CTRL);
    assert_eq!(h.cur(), "A1048576");
    // The last cell of all can be typed in, and is seen.
    h.held(Key::Right, CTRL);
    assert_eq!(h.cur(), "XFD1048576");
    h.keys("end\n");
    let r = h.rect("XFD1048576");
    assert!(h.grid().cells().contains(r.x + r.w - 1, r.y + r.h - 1));
    h.held(Key::Home, CTRL);
    h.key(Key::Ctrl('g'));
    h.keys("");
    h.key(Key::Ctrl('a'));
    h.keys("c7:d9\n");
    assert_eq!(h.sel(), "C7:D9");
    h.key(Key::Ctrl('a'));
    assert_eq!(h.w.v.sel, Area::ALL);
    h.go(&[Step::Wheel(400, 300, 2)]);
    assert_eq!(h.w.v.top, 6);
    h.key(Key::PageDown);
    assert!(h.w.v.cur.row > 15);
}

/// Anything at all, at any size: it must not fall over, and the file it
/// makes is one it can read.
/// A file with a title over four columns, two rows and a column that stay,
/// names of its own, and things this program does not show.
fn strange() -> Vec<u8> {
    let mut b = Book::new("One", Tongue::English);
    for (p, t) in [
        ("A1", "A title that is over all of the columns"),
        ("A2", "No."),
        ("B2", "Item"),
        ("C2", "Amount"),
    ] {
        b.enter(0, refs::read(p).unwrap(), t).unwrap();
    }
    for r in 2..60 {
        let n = r - 1;
        b.enter(0, at(r, 0), &n.to_string()).unwrap();
        let name = if n % 10 == 0 { "Total" } else { "part" };
        b.enter(0, at(r, 1), &format!("{name} {n}")).unwrap();
        b.enter(0, at(r, 2), &format!("=A{}*10", r + 1)).unwrap();
    }
    b.merge(0, refs::read_area("A1:D1").unwrap()).unwrap();
    b.merge(0, refs::read_area("B5:B7").unwrap()).unwrap();
    let mut about = b.about(0);
    about.frozen = at(2, 1);
    b.set_about(0, about).unwrap();
    b.add_sheet(1, "Two").unwrap();
    b.enter(1, at(3, 3), "a part of the second").unwrap();
    // The rest is of another program.
    let d = xlsx::write(&b);
    let z = sheet_core::zip::Zip::open(&d).unwrap();
    let mut out = sheet_core::zip::Pack::default();
    for n in z.names() {
        let text = String::from_utf8(z.read(n).unwrap().unwrap()).unwrap();
        let text = match n {
            "xl/worksheets/sheet1.xml" => text.replace(
                "</mergeCells>",
                "</mergeCells><conditionalFormatting sqref=\"C3:C60\"><cfRule type=\"expression\" priority=\"1\"><formula>C3&gt;100</formula></cfRule></conditionalFormatting><conditionalFormatting sqref=\"C3:C60\"><cfRule type=\"expression\" priority=\"2\"><formula>C3&gt;200</formula></cfRule></conditionalFormatting><dataValidations count=\"1\"><dataValidation type=\"whole\" sqref=\"A3:A60\"><formula1>1</formula1></dataValidation></dataValidations>",
            ),
            "xl/workbook.xml" => text.replace(
                "</sheets>",
                "</sheets><definedNames><definedName name=\"Amounts\">One!$C$3:$C$60</definedName></definedNames>",
            ),
            _ => text,
        };
        out.add(n, text.as_bytes());
    }
    out.finish()
}

#[test]
fn the_tools_fit_every_width() {
    for arabic in [false, true] {
        for w in (LEAST.0..1500).step_by(13) {
            // It says so itself when they stand on each other.
            Hand::sized((w, 500), arabic);
        }
    }
}

#[test]
fn cells_are_made_one_and_apart() {
    let mut h = Hand::new(false);
    h.keys("Title\tlost\n1\t2\t3\n");
    h.drag("A1", "C1");
    // The tool after the one for sides.
    h.w.merge();
    h.go(&[]);
    assert_eq!(
        (h.typed("A1"), h.typed("B1")),
        ("Title".into(), String::new())
    );
    assert!(h.w.done.as_ref().unwrap().contains('1'), "one value went");
    assert_eq!((h.cur(), h.sel()), ("A1".into(), "A1:C1".into()));
    assert!(h.w.is_single());
    // One cell for the arrows, for Tab and for Enter.
    h.key(Key::Right);
    assert_eq!(h.cur(), "D1");
    h.key(Key::Left);
    assert_eq!((h.cur(), h.sel()), ("A1".into(), "A1:C1".into()));
    h.key(Key::Tab);
    assert_eq!(h.cur(), "D1");
    h.click("B1");
    assert_eq!(h.cur(), "A1");
    h.key(Key::Enter);
    assert_eq!(h.cur(), "A2");
    // Typed anywhere in it, it is in its first cell.
    h.click("C1");
    h.keys("New\n");
    assert_eq!(h.typed("A1"), "New");
    // A selection takes all of it, and goes round its first cell only.
    h.drag("B2", "B1");
    assert_eq!(h.sel(), "A1:C2");
    h.w.v.cur = refs::read("A1").unwrap();
    let mut round = Vec::new();
    for _ in 0..4 {
        h.key(Key::Tab);
        round.push(h.cur());
    }
    assert_eq!(round, ["A2", "B2", "C2", "A1"]);
    // What cuts it is refused, in words.
    h.drag("B2", "B3");
    h.held(Key::Ctrl('x'), CTRL);
    h.click("B1");
    h.drag("C1", "C4");
    h.click("E5");
    h.keys("=B1+1\n");
    h.click("A1");
    h.w.merge();
    h.go(&[]);
    assert!(h.w.b.sheets[0].merges.is_empty() && h.w.done.is_none());
    h.held(Key::Ctrl('z'), CTRL);
    assert_eq!(h.w.b.sheets[0].merges.len(), 1);
}

#[test]
fn what_is_frozen_stays_in_view() {
    for arabic in [false, true] {
        let mut h = Hand::new(arabic);
        h.open("a.xlsx", strange());
        assert!(h.w.unseen_told);
        for _ in 0..45 {
            h.key(Key::Down);
        }
        let g = h.grid();
        let rows: Vec<u32> = g.rows.iter().map(|l| l.i).collect();
        assert_eq!(rows[..2], [0, 1]);
        assert!(rows[2] > 10 && rows.contains(&h.w.v.cur.row), "{rows:?}");
        // What is under a pixel is what is drawn there.
        for name in ["A1", "A2", &h.cur()] {
            let p = h.at(name);
            assert_eq!(refs::name(h.grid().at(p)), name);
        }
        // Wheel and Ctrl Home.
        h.go(&[Step::Wheel(400, 400, -40)]);
        assert_eq!((h.w.v.top, h.w.v.left), (2, 1));
        h.held(Key::Home, CTRL);
        assert_eq!(h.cur(), "A1");
        // Away with it, and back.
        h.w.act_for_test(Act::Freeze);
        h.go(&[]);
        assert_eq!(h.w.b.sheets[0].frozen, at(0, 0));
        h.held(Key::Ctrl('z'), CTRL);
        assert_eq!(h.w.b.sheets[0].frozen, at(2, 1));
        // In a small window they would leave no room.
        h.w.act_for_test(Act::Freeze);
        h.click("C9");
        h.w.act_for_test(Act::Freeze);
        assert_eq!(h.w.b.sheets[0].frozen, at(8, 2));
        h.size = LEAST;
        h.s.resize(LEAST);
        h.go(&[]);
        h.go(&[Step::Wheel(200, 200, 5)]);
        assert!(h.grid().rows[0].i > 0);
    }
}

#[test]
fn texts_are_found_and_replaced() {
    let mut h = Hand::new(false);
    h.open("a.xlsx", strange());
    h.held(Key::Ctrl('f'), CTRL);
    h.keys("TOTAL");
    h.go(&[]);
    assert_eq!(h.cur(), "B12");
    h.keys("\n\n");
    h.go(&[]);
    assert_eq!(h.cur(), "B32");
    h.held(Key::Enter, SHIFT);
    h.go(&[]);
    assert_eq!(h.cur(), "B22");
    // It was not typed in the cell.
    assert_eq!(h.typed("B22"), "Total 20");
    h.held(Key::Ctrl('h'), CTRL);
    h.key(Key::Tab);
    h.keys("Sum\n");
    h.go(&[]);
    assert_eq!((h.typed("B22"), h.cur()), ("Sum 20".into(), "B32".into()));
    // All of them: the button after the other one.
    let mut f = h.w.finder.take().unwrap();
    f.found.start(&h.w.b, h.w.v.sheet, "total");
    while !f.found.is_done() {
        f.found.go_on(&h.w.b);
    }
    h.w.replace(&f, true);
    h.w.finder = Some(f);
    h.go(&[]);
    assert_eq!(
        (h.typed("B12"), h.typed("B52")),
        ("Sum 10".into(), "Sum 50".into())
    );
    assert!(h.w.done.as_ref().unwrap().contains('4'));
    // On to the next sheet, once there is none more here.
    let mut f = h.w.finder.take().unwrap();
    f.text.set("second");
    f.on = Some(false);
    h.w.finder = Some(f);
    h.go(&[]);
    h.key(Key::Enter);
    h.go(&[]);
    assert_eq!((h.w.s(), h.cur()), (1, "D4".into()));
    h.key(Key::Escape);
    h.go(&[]);
    assert!(h.w.finder.is_none());
    h.keys("x");
    assert!(h.w.typing.is_some());
}

#[test]
fn what_is_not_shown_is_told_and_kept() {
    for arabic in [false, true] {
        let mut h = Hand::new(arabic);
        h.open("a.xlsx", strange());
        let line = h.w.unseen.line(arabic, false);
        assert_eq!(
            line,
            if arabic {
                "في هذا الملف 3 أشياء لا نعرضها: قاعدتا تلوين وشرط إدخال. وستبقى فيه عند الحفظ."
            } else {
                "This file holds 3 things we do not show: 2 colour rules, 1 input rule. They stay in the file when you save."
            }
        );
        assert!(h.w.unseen.line(arabic, true).len() < line.len());
        let list = h.w.unseen.list(&h.w.b, arabic, 9);
        assert!(
            list.lines().count() == 2 && list.contains("— One"),
            "{list}"
        );
        assert_eq!(h.w.unseen.list(&h.w.b, arabic, 1).lines().count(), 1);
        // The button that tells more, and the one that puts it away.
        let w = h.size.0;
        let x = |x: i32| if arabic { w - 1 - x } else { x };
        h.go(&[Step::Click(x(w - 80), TOOLS + BAR + TOLD / 2)]);
        assert!(matches!(&h.w.asked, Some(Asked::Told(_, t)) if *t == list));
        h.key(Key::Enter);
        h.go(&[Step::Click(x(w - 27), TOOLS + BAR + TOLD / 2)]);
        assert!(!h.w.unseen_told && h.w.asked.is_none());
        // A name the file has, in the box of names.
        h.held(Key::Ctrl('g'), CTRL);
        h.keys("amounts\n");
        h.go(&[]);
        assert_eq!(h.sel(), "C3:C60");
        assert_eq!(h.w.name_of(h.w.v.sel).as_deref(), Some("Amounts"));
        // Saved, it is all there, with its places moved.
        h.click("C4");
        h.w.act_for_test(Act::Insert(true));
        h.held(Key::Ctrl('s'), CTRL);
        let asks = h.asked();
        let d = asks.into_iter().find_map(|a| match a {
            Ask::Save(d) => Some(d),
            _ => None,
        });
        let d = d.expect("it is saved in its file");
        let z = sheet_core::zip::Zip::open(&d).unwrap();
        let s = z.read("xl/worksheets/sheet1.xml").unwrap().unwrap();
        let s = String::from_utf8(s).unwrap();
        assert!(s.contains("sqref=\"C3:C61\"") && s.contains("sqref=\"A3:A61\""));
    }
}

#[test]
fn a_number_with_little_room_is_smaller() {
    let mut h = Hand::new(false);
    h.keys("1234567,5\n1234567,25\n");
    let code = h.w.b.looks.add_format("#,##0.00");
    let a1 = refs::read_area("A1").unwrap();
    h.w.b.restyle(0, a1, |l| l.format = code).unwrap();
    let text = h.get("A1");
    assert_eq!(text, "1 234 567,50");
    let g = h.grid();
    let t = sefar_sdk::Theme::desktop();
    let shown = |r: u32, room: i32| {
        let (text, style) = view::shown(&t, &h.w.b, &g, at(r, 0), room + 14);
        (text.replace('\u{a0}', " "), style)
    };
    let (wide, small) = (
        label_width(Style::Body, &text),
        label_width(Style::Small, &text),
    );
    assert!(small < wide - 10);
    assert_eq!(shown(0, wide), (text.clone(), Style::Body));
    assert_eq!(shown(0, wide - 10), (text.clone(), Style::Small));
    assert!(shown(0, small - 10).0.starts_with("##"));
    // One in no format has fewer places instead.
    assert_eq!(
        shown(1, label_width(Style::Body, "1234567,3")).1,
        Style::Body
    );
}

#[test]
fn functions_have_french_names_too() {
    let mut h = Hand::new(true);
    h.keys("4\n=SOMME(A1;2)\n");
    assert_eq!(
        (h.typed("A2"), h.get("A2")),
        ("=SUM(A1;2)".into(), "6".into())
    );
    h.w.act_for_test(Act::French);
    assert_eq!(h.typed("A2"), "=SOMME(A1;2)");
    // As a new book comes too.
    h.open("a.xlsx", strange());
    assert!(h.w.b.french);
}

#[test]
fn nothing_makes_it_fall() {
    let seeds: u64 = std::env::var("SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let from: u64 = std::env::var("FROM")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let small = core::array::from_fn::<char, 26, _>(|i| (b'a' + i as u8) as char);
    for seed in from..from + seeds {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut r = move |n: u32| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 33) as u32 % n
        };
        let sizes = [
            LEAST,
            OPENS,
            (626, 622),
            (1278, 726),
            (870, 400),
            (500, 900),
        ];
        let arabic = seed % 2 == 0;
        let mut h = Hand::sized(sizes[r(6) as usize], arabic);
        std::eprintln!("seed {seed}");
        if seed % 4 < 2 {
            h.open("a.xlsx", strange());
        }
        for _ in 0..250 {
            let (w, he) = h.size;
            let mut p = || (r(w as u32) as i32, r(he as u32) as i32);
            let (a, b) = (p(), p());
            let held = Held {
                shift: r(3) == 0,
                ctrl: r(4) == 0,
            };
            let step = match r(24) {
                0..=4 => Step::Click(a.0, a.1),
                5 => Step::Drag(a, b),
                6 => Step::Flick(a, b),
                7 => Step::Right(a.0, a.1),
                8 => Step::Wheel(a.0, a.1, r(9) as i32 - 4),
                9 => Step::ClickWith(a.0, a.1, held),
                10 => Step::Click(a.0, 25),
                11 => Step::Click(a.0, he - 18),
                12..=15 => {
                    let all = [
                        Key::Up,
                        Key::Down,
                        Key::Left,
                        Key::Right,
                        Key::PageUp,
                        Key::PageDown,
                        Key::Home,
                        Key::End,
                        Key::Enter,
                        Key::Tab,
                        Key::Escape,
                        Key::Delete,
                        Key::Backspace,
                    ];
                    Step::Held(all[r(13) as usize], held)
                }
                16 => Step::Key(Key::Ctrl(small[r(26) as usize])),
                17 => Step::Paste(
                    [
                        "1\t2\n3\t4\n",
                        "=A1\n",
                        "نص",
                        "",
                        "\n\n",
                        "\"a\nb\"\t=1/0\n",
                    ][r(6) as usize],
                ),
                _ => {
                    let texts = [
                        "=SUM(A1:C9)\n",
                        "=su",
                        "12,5",
                        "نص طويل بعض الشيء هنا\t",
                        "=A1+B2*",
                        "50%\n",
                        "27/12/2026\t",
                        "1500 د.ج\n",
                        "=IF(A1>2;\"x\";B2)\n",
                        "=1/0\n",
                        "(",
                        "\"",
                        "=B:B",
                        "=1:3\n",
                    ];
                    h.keys(texts[r(14) as usize]);
                    Step::Draw
                }
            };
            h.go(&[step]);
            if r(40) == 0 {
                h.size = sizes[r(6) as usize];
                h.s.resize(h.size);
            }
            libsefar::time_goes_on(u64::from(r(900)));
            for a in h.asked() {
                let how =
                    [Saved::Done, Saved::Done, Saved::Failed, Saved::Cancelled][r(4) as usize];
                match a {
                    Ask::Save(d) | Ask::SaveAs(d, _) | Ask::Draft(Some(d))
                        if d.starts_with(b"PK") =>
                    {
                        let b = xlsx::read(&d, Tongue::Arabic, 46_000.0).expect("its own file");
                        assert!(!b.sheets.is_empty());
                        h.w.given(Given::Saved(how, "a.xlsx".into()));
                    }
                    Ask::Save(_) | Ask::SaveAs(..) | Ask::Export(..) => {
                        h.w.given(Given::Saved(how, "a.csv".into()))
                    }
                    _ => {}
                }
            }
            // The cell typed into is in the selection, on a sheet that is.
            let v = &h.w.v;
            assert!(h.w.b.place(v.sheet).is_some() && v.sel.has(v.cur), "{v:?}");
            let one = h.w.b.sheets[h.w.s()].merged(v.cur);
            let whole = v.sel.whole_rows() || v.sel.whole_cols();
            assert!(
                whole || one.is_none_or(|m| m.first() == v.cur),
                "{v:?} in {one:?}"
            );
        }
    }
}
