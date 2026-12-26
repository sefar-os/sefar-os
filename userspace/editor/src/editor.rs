// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The editor's window: the bar of buttons, the page, the line at the foot,
//! and what the keys and the mouse do. It reads and writes no file: the
//! desktop gives it the one the person opened, and saves what it sends.

use super::doc::{self, Doc, Pos, Refused};
use super::page::{Page, STYLE, Text};
use alloc::format;
use alloc::string::String;
use sefar_sdk::gui::{self, label_width, line_height, spans};
use sefar_sdk::{
    App, Ask, Field, Given, Held, Item, Key, Look, Menu, Question, Rect, Saved, Sign, Style, Ui,
    blend,
};

/// The inside of the window as it opens, and the smallest.
pub const OPENS: (i32, i32) = (898, 593);
pub const LEAST: (i32, i32) = (358, 293);
const BAR: i32 = 52;
const FOOT: i32 = 32;
/// The widest the text is set, in the middle of a wide window.
const COLUMN: i32 = 980;

/// What to do when the changes are saved, or are to be lost.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    Close,
    Open,
    New,
}

/// A line of the page's menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Cut,
    Copy,
    Paste,
    All,
    New,
    SaveAs,
}

const EDIT: [Act; 4] = [Act::Cut, Act::Copy, Act::Paste, Act::All];
const MORE: [Act; 3] = [Act::New, Act::SaveAs, Act::All];

#[derive(Default)]
pub struct Editor {
    doc: Doc,
    page: Page,
    /// The file's name; empty: it has none yet.
    name: String,
    read_only: bool,
    /// The first row shown.
    top: usize,
    /// The caret moved: show it.
    follow: bool,
    /// Where Up and Down try to stay.
    goal: Option<i32>,
    menu: Menu,
    /// The menu is of the page (cut, copy), not of the bar (save as).
    page_menu: bool,
    find: Field,
    finding: bool,
    /// The search found nothing.
    missed: bool,
    /// Where the search begins.
    find_from: Pos,
    /// Saving: what the text was when it was sent.
    sent: Option<usize>,
    /// The changes are not saved: ask before this.
    leaving: Option<Then>,
    /// Do this once it is saved.
    after: Option<Then>,
    note: Note,
    /// What the desktop was told last.
    told: bool,
}

/// What the foot has to say.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Note {
    #[default]
    None,
    Refused(Refused),
    Unread,
    SaveFailed,
    TooLong,
    ReadOnly,
}

/// The parts of the window, from its size.
struct Places {
    bar: Rect,
    page: Rect,
    foot: Rect,
    /// The text's column, without the numbers.
    text: Rect,
    row: i32,
    /// Icons without words.
    narrow: bool,
    find: Rect,
}

impl Editor {
    fn places(&self, ui: &Ui) -> Places {
        let (w, h) = (ui.width(), ui.height());
        let narrow = w <= 620;
        // A narrow window has no room for the field beside the buttons.
        let under = narrow && self.finding;
        let head = BAR + if under { 46 } else { 0 };
        let page = Rect::new(0, head, w, (h - head - FOOT).max(0));
        let side = if narrow { 8 } else { 16 };
        let col = w.min(COLUMN) - 2 * side;
        let (gutter, end) = if narrow { (44, 18) } else { (56, 20) };
        let left = (w - col) / 2;
        let x = if ui.arabic() {
            left + end
        } else {
            left + gutter
        };
        let find = if narrow {
            Rect::new(12, BAR + 2, w - 24, 36)
        } else if ui.arabic() {
            Rect::new(12 + 42, 8, 230, 36)
        } else {
            Rect::new(w - 12 - 42 - 230, 8, 230, 36)
        };
        Places {
            bar: Rect::new(0, 0, w, BAR),
            page,
            foot: Rect::new(0, h - FOOT, w, FOOT),
            text: Rect::new(
                x,
                page.y + if narrow { 10 } else { 14 },
                (col - gutter - end).max(20),
                page.h - if narrow { 10 } else { 14 },
            ),
            row: if narrow { 27 } else { 30 },
            narrow,
            find,
        }
    }

    fn load(&mut self, data: &[u8]) {
        let (doc, note) = match Doc::read(data) {
            Ok(d) => (d, Note::None),
            Err(e) => (Doc::default(), Note::Refused(e)),
        };
        // What was refused must not be saved over.
        self.read_only |= note != Note::None;
        self.doc = doc;
        self.note = note;
        self.page.reset();
        self.top = 0;
        self.goal = None;
        self.sent = None;
        self.missed = false;
    }

    fn save(&mut self, ui: &mut Ui, other: bool) {
        // One at a time: the answer says which state is on the disk.
        if self.sent.is_some() || self.read_only && !other {
            return;
        }
        self.sent = Some(self.doc.state());
        self.note = Note::None;
        let data = self.doc.bytes();
        ui.ask(if other || self.name.is_empty() {
            let name = if self.name.is_empty() {
                String::from(ui.tr("Untitled.txt", "بلا عنوان.txt"))
            } else {
                self.name.clone()
            };
            Ask::SaveAs(data, name)
        } else {
            Ask::Save(data)
        });
    }

    /// Do `what`, asking first when there is something to lose.
    fn leave(&mut self, ui: &mut Ui, what: Then) {
        if self.doc.is_changed() {
            self.leaving = Some(what);
        } else {
            self.go(ui, what);
        }
    }

    fn go(&mut self, ui: &mut Ui, what: Then) {
        match what {
            Then::Close => ui.quit(),
            Then::Open => ui.ask(Ask::Open),
            Then::New => {
                self.name.clear();
                self.read_only = false;
                self.load(b"");
                // The next save asks where.
                ui.ask(Ask::Fresh);
                self.told = false;
                let t = ui.tr("Untitled", "بلا عنوان");
                ui.title(t);
            }
        }
    }

    fn moved(&mut self) {
        self.follow = true;
        self.goal = None;
        self.missed = false;
    }

    fn insert(&mut self, text: &str) {
        if self.read_only {
            self.note = Note::ReadOnly;
        } else if !self.doc.insert(text) {
            self.note = Note::TooLong;
        } else if matches!(self.note, Note::TooLong) {
            self.note = Note::None;
        }
        self.moved();
    }

    fn erase(&mut self, forward: bool, word: bool) {
        if self.read_only {
            self.note = Note::ReadOnly;
            return;
        }
        self.doc.erase(forward, word);
        self.moved();
    }

    fn undo(&mut self, back: bool) {
        if back {
            self.doc.undo();
        } else {
            self.doc.redo();
        }
        self.moved();
    }

    fn act(&mut self, ui: &mut Ui, a: Act) {
        match a {
            Act::Cut | Act::Copy => {
                if let Some(s) = self.doc.selected() {
                    if a == Act::Cut && !self.read_only {
                        self.doc.erase(true, false);
                        self.moved();
                    }
                    ui.copy(s);
                }
            }
            Act::Paste => ui.paste(),
            Act::All => self.doc.select_all(),
            Act::New => self.leave(ui, Then::New),
            Act::SaveAs => self.save(ui, true),
        }
    }

    fn open_find(&mut self) {
        self.finding = true;
        self.find_from = self.doc.selection().0;
        // What is selected is likely what is looked for.
        if let Some(s) = self.doc.selected().filter(|s| !s.contains('\n')) {
            self.find.set(&s);
        }
        self.find.select_all();
    }

    fn search(&mut self, from: Pos, forward: bool) {
        match self.doc.find(self.find.text(), from, forward) {
            Some((a, b)) => {
                self.doc.select(a, b);
                self.moved();
            }
            None => self.missed = !self.find.is_empty(),
        }
    }

    fn keys(&mut self, ui: &mut Ui, p: &Places) {
        for (k, held) in ui.keys_held() {
            self.key(ui, p, k, held);
        }
    }

    fn key(&mut self, ui: &mut Ui, p: &Places, k: Key, held: Held) {
        let Held { shift, ctrl } = held;
        // Up and Down need the rows as they are after the last key.
        self.page.fit(&mut self.doc, p.text.w);
        let now = self.doc.caret();
        let rows = (p.text.h / p.row).max(1) as isize;
        let rtl = gui::is_rtl(self.doc.line(now.line));
        let forward = (k == Key::Right) != rtl;
        match k {
            Key::Ctrl('s') => self.save(ui, shift),
            Key::Ctrl('o') => self.leave(ui, Then::Open),
            Key::Ctrl('n') => self.leave(ui, Then::New),
            Key::Ctrl('f') => self.open_find(),
            Key::Ctrl('z') => self.undo(!shift),
            Key::Ctrl('y') => self.undo(false),
            Key::Ctrl('x') => self.act(ui, Act::Cut),
            Key::Ctrl('c') => self.act(ui, Act::Copy),
            Key::Ctrl('v') => self.act(ui, Act::Paste),
            Key::Ctrl('a') => self.act(ui, Act::All),
            Key::Ctrl(_) => {}
            Key::Char(c) => {
                let mut b = [0; 4];
                self.insert(c.encode_utf8(&mut b));
            }
            Key::Enter => self.insert("\n"),
            Key::Tab => self.insert("\t"),
            Key::Backspace => self.erase(false, ctrl),
            Key::Delete => self.erase(true, ctrl),
            Key::Left | Key::Right => {
                let (a, b) = self.doc.selection();
                // Without Shift a selection ends at its edge.
                let to = match (a < b && !shift, forward) {
                    (true, true) => b,
                    (true, false) => a,
                    _ => self.doc.step(now, forward, ctrl),
                };
                self.doc.place(to, shift);
                self.moved();
            }
            Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                let n = match k {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => 1 - rows,
                    _ => rows - 1,
                };
                let x = self.goal.unwrap_or_else(|| {
                    let (_, row) = self.page.row_of(&self.doc, now);
                    self.page.x_of(&self.doc, &row, now.at)
                });
                let to = self.page.move_rows(&self.doc, now, n, x);
                self.doc.place(to, shift);
                self.moved();
                self.goal = Some(x);
            }
            Key::Home | Key::End => {
                let end = k == Key::End;
                let to = match (ctrl, end) {
                    (true, false) => Pos::default(),
                    (true, true) => Pos {
                        line: usize::MAX,
                        at: usize::MAX,
                    },
                    _ => self.page.row_end(&self.doc, now, end),
                };
                self.doc.place(to, shift);
                self.moved();
            }
            Key::Escape => {
                self.finding = false;
                let caret = self.doc.caret();
                self.doc.place(caret, false);
            }
        }
    }

    /// The place under the mouse.
    fn under(&self, p: &Places, (x, y): (i32, i32)) -> Pos {
        let n = (y - p.text.y).div_euclid(p.row) as isize + self.top as isize;
        let rows = self.page.rows() as isize;
        let start = Pos::default();
        if n < 0 {
            return start;
        }
        self.page
            .move_rows(&self.doc, start, n.min(rows - 1), x - p.text.x)
    }

    fn mouse(&mut self, ui: &mut Ui, p: &Places) {
        let bar = self.scroll_bar(p);
        let most = self.most_top(p);
        if let Some((track, _)) = bar
            && let Some(d) = ui.drag(track.grow(3))
        {
            let y = (d.to.1 - track.y).clamp(0, track.h) as i64;
            self.top = (y * (most as i64 + 1) / i64::from(track.h.max(1))) as usize;
        }
        let turned = ui.wheel(p.page) * 3;
        self.top = (self.top as i64 + i64::from(turned)).clamp(0, most as i64) as usize;
        if let Some(at) = ui.right_click(p.page) {
            // Outside the selection, the caret goes there first.
            let to = self.under(p, at);
            let (a, b) = self.doc.selection();
            if !(a <= to && to <= b) || a == b {
                self.doc.place(to, false);
            }
            self.finding = false;
            self.page_menu = true;
            self.menu.open(at.0, at.1);
        }
        let shift = ui.holding().shift;
        if let Some(d) = ui.drag(p.page) {
            let (from, to) = (self.under(p, d.from), self.under(p, d.to));
            if d.start {
                self.finding = false;
                match d.times {
                    2 => self.doc.select_word(from),
                    3 => self.doc.select_line(from.line),
                    _ => self.doc.place(from, shift),
                }
                self.moved();
                self.follow = false;
            }
            if d.times == 1 && d.to != d.from {
                self.doc.place(to, true);
                // Past an edge, the page goes along.
                self.follow = d.to.1 < p.page.y || d.to.1 >= p.foot.y;
            }
        }
    }

    fn most_top(&self, p: &Places) -> usize {
        let fits = (p.text.h / p.row).max(1) as usize;
        // Room to write below the last line.
        let spare = fits / 3;
        let rows = self.page.rows();
        if rows <= fits { 0 } else { rows + spare - fits }
    }

    /// The scroll bar's track and handle, when the text is longer than the
    /// page.
    fn scroll_bar(&self, p: &Places) -> Option<(Rect, Rect)> {
        let most = self.most_top(p) as i64;
        if most == 0 {
            return None;
        }
        let track = Rect::new(p.page.x + p.page.w - 8, p.page.y + 4, 5, p.page.h - 8);
        let fits = i64::from((p.text.h / p.row).max(1));
        let h = (i64::from(track.h) * fits / (fits + most)).max(24) as i32;
        let y = i64::from(track.h - h) * (self.top as i64).min(most) / most;
        Some((track, Rect::new(track.x, track.y + y as i32, track.w, h)))
    }

    fn draw_bar(&mut self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        let rtl = ui.arabic();
        ui.canvas()
            .shade(Rect::new(0, BAR - 1, p.bar.w, 1), t.edge, t.edge_alpha / 2);
        // From the side the language begins at.
        let mut x = 12;
        let mut next = |w: i32| {
            let r = Rect::new(if rtl { p.bar.w - x - w } else { x }, 8, w, 36);
            x += w + 6;
            r
        };
        let word = |s: &str| {
            if p.narrow {
                38
            } else {
                label_width(Style::Body, s) + 28 + 26
            }
        };
        let (open, save) = (ui.tr("Open", "فتح"), ui.tr("Save", "حفظ"));
        let (open_w, save_w) = (word(open), word(save));
        let label = |s| if p.narrow { "" } else { s };
        if ui.tool(next(open_w), Sign::Open, label(open), Look::Plain) {
            self.leave(ui, Then::Open);
        }
        let can = !self.read_only && self.sent.is_none();
        let look = if can { Look::Raised } else { Look::Off };
        if ui.tool(next(save_w), Sign::Save, label(save), look) {
            self.save(ui, false);
        }
        let sep = next(13);
        ui.canvas()
            .shade(Rect::new(sep.x + 6, sep.y + 7, 1, 22), t.edge, t.edge_alpha);
        let look = |on| if on { Look::Plain } else { Look::Off };
        // The arrows point the way the text goes.
        let (back, forth) = if rtl {
            (Sign::Redo, Sign::Undo)
        } else {
            (Sign::Undo, Sign::Redo)
        };
        if ui.tool(next(36), back, "", look(self.doc.can_undo())) {
            self.undo(true);
        }
        if ui.tool(next(36), forth, "", look(self.doc.can_redo())) {
            self.undo(false);
        }
        let end = |x: i32, w: i32| Rect::new(if rtl { x } else { p.bar.w - x - w }, 8, w, 36);
        let more = end(12, 36);
        let on = self.menu.is_open() && !self.page_menu;
        let look = if on { Look::On } else { Look::Plain };
        if ui.tool(more, Sign::More, "", look) {
            self.page_menu = false;
            // Under the button, kept inside the window.
            self.menu.open(if rtl { 0 } else { p.bar.w }, 48);
        }
        if p.narrow {
            let look = if self.finding { Look::On } else { Look::Plain };
            if ui.tool(end(54, 38), Sign::Find, "", look) {
                if self.finding {
                    self.finding = false;
                } else {
                    self.open_find();
                }
            }
        }
        if !p.narrow || self.finding {
            self.draw_find(ui, p);
        }
    }

    fn draw_find(&mut self, ui: &mut Ui, p: &Places) {
        let hint = ui.tr("Find in text", "ابحث في النص");
        let was = self.finding;
        let typed = ui.field(p.find, &mut self.find, was, hint, Some(Sign::Find));
        if typed.clicked && !was {
            self.finding = true;
            self.find_from = self.doc.selection().0;
        }
        if typed.escape {
            self.finding = false;
        }
        if typed.changed {
            self.missed = false;
            if !self.find.is_empty() {
                self.search(self.find_from, true);
            }
        }
        if let Some(back) = typed.enter {
            let (a, b) = self.doc.selection();
            self.search(if back { a } else { b }, !back);
            self.find_from = self.doc.selection().0;
        }
        if self.missed {
            let red = ui.theme().danger;
            let r = p.find;
            ui.canvas().round_outline(r, 10, red, 255);
        }
    }

    fn draw_page(&mut self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        let rtl = ui.arabic();
        let count = (p.text.h / p.row + 2).max(0) as usize;
        let rows = self.page.visible(&self.doc, self.top, count);
        let caret = self.doc.caret();
        let (a, b) = self.doc.selection();
        let (caret_row, _) = self.page.row_of(&self.doc, caret);
        let what = if self.finding {
            doc::folded(self.find.text())
        } else {
            Default::default()
        };
        let mark = blend(t.bg, t.accent, 107);
        let pale = blend(t.bg, t.accent, 48);
        let down = (p.row - line_height(STYLE)) / 2;
        let clip = p.page;
        let c = ui.canvas();
        c.clip = clip;
        for (i, row) in rows.iter().enumerate() {
            let y = p.text.y + i as i32 * p.row;
            let text = Text::of(&self.doc, row);
            if row.line == caret.line {
                let (x, w) = if p.narrow {
                    (p.text.x - 36, p.text.w + 46)
                } else {
                    (p.text.x - 48, p.text.w + 58)
                };
                let x = if rtl { p.text.x - 10 } else { x };
                c.shade(Rect::new(x, y, w, p.row), t.text, 12);
            }
            let left = p.text.x + text.left(p.text.w);
            for (from, to) in doc::hits(self.doc.line(row.line), &what) {
                let (from, to) = (from.max(row.from), to.min(row.to));
                if from < to {
                    for (x, w) in spans(STYLE, &text.shown, text.to_shown(from), text.to_shown(to))
                    {
                        c.round_rect(Rect::new(left + x, y + 3, w, p.row - 6), 3, pale, 255);
                    }
                }
            }
            // The selection, with a little for the line's end.
            let line = row.line;
            if a < b && a.line <= line && line <= b.line {
                let from = if a.line == line { a.at } else { 0 }.max(row.from);
                let to = if b.line == line { b.at } else { usize::MAX };
                let past = to == usize::MAX && row.to == self.doc.line(line).len();
                let to = to.min(row.to);
                if from < to {
                    for (x, w) in spans(STYLE, &text.shown, text.to_shown(from), text.to_shown(to))
                    {
                        c.fill(Rect::new(left + x, y + 2, w, p.row - 4), mark);
                    }
                }
                if past {
                    let w = label_width(STYLE, &text.shown);
                    let x = if text.rtl { left - 6 } else { left + w };
                    c.fill(Rect::new(x, y + 2, 6, p.row - 4), mark);
                }
            }
            c.label(STYLE, left, y + down, &text.shown, t.text);
            if row.part == 0 {
                let n = format!("{}", row.line + 1);
                let ink = blend(t.bg, t.muted, 190);
                let y = y + (p.row - line_height(Style::Small)) / 2;
                let gap = if p.narrow { 18 } else { 20 };
                if rtl {
                    c.label(Style::Small, p.text.x + p.text.w + gap, y, &n, ink);
                } else {
                    c.label_right(Style::Small, p.text.x - gap, y, &n, ink);
                }
            }
            if self.top + i == caret_row && !self.finding {
                let x = p.text.x + self.page.x_of(&self.doc, row, caret.at);
                c.fill(Rect::new(x - 1, y + (p.row - 21) / 2, 2, 21), t.accent);
            }
        }
        if let Some((_, handle)) = self.scroll_bar(p) {
            c.round_rect(handle, 2, t.muted, 130);
        }
        c.reset_clip();
    }

    fn draw_foot(&self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        let f = p.foot;
        ui.canvas()
            .shade(Rect::new(0, f.y, f.w, 1), t.edge, t.edge_alpha / 2);
        let rtl = ui.arabic();
        let caret = self.doc.caret();
        let column = self.doc.line(caret.line)[..caret.at].chars().count() + 1;
        let line = caret.line + 1;
        let place = if rtl {
            format!("السطر {line}، العمود {column}")
        } else {
            format!("Line {line}, column {column}")
        };
        let note = match self.note {
            Note::None => "",
            Note::Refused(Refused::TooLarge) => ui.tr(
                "Larger than 4 MB: not opened",
                "أكبر من 4 ميغابايت: لم يُفتح",
            ),
            Note::Refused(Refused::NotText) => {
                ui.tr("Not a text file: not opened", "ليس ملف نص: لم يُفتح")
            }
            Note::Unread => ui.tr("The file could not be read", "تعذرت قراءة الملف"),
            Note::SaveFailed => ui.tr("It could not be saved", "تعذر الحفظ"),
            Note::TooLong => ui.tr("The text would be over 4 MB", "سيتجاوز النص 4 ميغابايت"),
            Note::ReadOnly => ui.tr("This file is read-only", "هذا الملف للقراءة فقط"),
        };
        let selected = self.doc.selected_count();
        let count = match (rtl, selected) {
            (_, 0) => String::new(),
            (false, 1) => "1 character selected".into(),
            (false, n) => format!("{n} characters selected"),
            (true, 1) => "حرف واحد محدد".into(),
            (true, 2) => "حرفان محددان".into(),
            (true, n @ 3..=10) => format!("{n} أحرف محددة"),
            (true, n) => format!("{n} حرفًا محددًا"),
        };
        let state = if self.sent.is_some() {
            ui.tr("Saving…", "يحفظ…")
        } else if self.missed {
            ui.tr("Not found", "غير موجود")
        } else if self.doc.is_changed() {
            ui.tr("Not saved", "لم يُحفظ")
        } else {
            ""
        };
        // From both sides to the middle, as long as there is room.
        let (mut near, mut far) = (16, 16);
        let mut put = |ui: &mut Ui, s: &str, end: bool, ink: u32| {
            let w = label_width(Style::Small, s);
            if s.is_empty() || near + far + w + 12 > f.w {
                return;
            }
            let from_left = if end { f.w - far - w } else { near };
            let x = if rtl { f.w - from_left - w } else { from_left };
            let y = f.y + (f.h - line_height(Style::Small)) / 2;
            ui.canvas().label(Style::Small, x, y, s, ink);
            *(if end { &mut far } else { &mut near }) += w + 20;
        };
        put(ui, note, false, t.danger);
        put(ui, &place, false, t.muted);
        if !p.narrow {
            put(ui, "UTF-8", true, t.muted);
        }
        put(ui, state, true, t.muted);
        if !p.narrow {
            put(ui, &count, false, t.muted);
        }
    }
}

impl App for Editor {
    fn min_size(&self) -> Option<(i32, i32)> {
        Some(LEAST)
    }

    fn draw(&mut self, ui: &mut Ui) {
        ui.clear();
        // The menu, and then a question, come before all else.
        let paste = ui.can_paste() && !self.read_only;
        let some = self.doc.has_selection();
        let shown: &[Act] = if self.page_menu { &EDIT } else { &MORE };
        let items: alloc::vec::Vec<Item> = shown
            .iter()
            .map(|a| match a {
                Act::Cut => Item::new(Sign::Cut, ui.tr("Cut", "قص"), "Ctrl X")
                    .enabled(some && !self.read_only),
                Act::Copy => Item::new(Sign::Copy, ui.tr("Copy", "نسخ"), "Ctrl C").enabled(some),
                Act::Paste => {
                    Item::new(Sign::Paste, ui.tr("Paste", "لصق"), "Ctrl V").enabled(paste)
                }
                Act::All => Item::new(Sign::All, ui.tr("Select all", "تحديد الكل"), "Ctrl A"),
                Act::New => Item::new(Sign::Plus, ui.tr("New", "جديد"), "Ctrl N"),
                Act::SaveAs => {
                    Item::new(Sign::Save, ui.tr("Save as…", "حفظ باسم…"), "Ctrl Shift S")
                }
            })
            .collect();
        if self.leaving.is_none()
            && let Some(i) = self.menu.take(ui, &items)
        {
            self.act(ui, shown[i]);
        }
        ui.hold(self.leaving.is_some() || self.menu.is_open());
        let p = self.places(ui);
        self.page.fit(&mut self.doc, p.text.w);
        self.draw_bar(ui, &p);
        if !self.finding {
            self.keys(ui, &p);
        }
        self.page.fit(&mut self.doc, p.text.w);
        self.mouse(ui, &p);
        self.page.fit(&mut self.doc, p.text.w);
        let fits = (p.text.h / p.row).max(1) as usize;
        if core::mem::take(&mut self.follow) {
            let (row, _) = self.page.row_of(&self.doc, self.doc.caret());
            self.top = self.top.clamp((row + 1).saturating_sub(fits), row);
        }
        self.top = self.top.min(self.most_top(&p));
        self.draw_page(ui, &p);
        self.draw_foot(ui, &p);
        self.menu.draw(ui, &items);
        if let Some(then) = self.leaving {
            let name = if self.name.is_empty() {
                String::from(ui.tr("This text", "هذا النص"))
            } else {
                self.name.clone()
            };
            let text = if ui.arabic() {
                format!("في \"{name}\" تغييرات لم تُحفظ. ستضيع إن لم تحفظها.")
            } else {
                format!(
                    "\"{name}\" has changes that are not saved. \
                     They are lost if you do not save them."
                )
            };
            let q = Question {
                title: ui.tr("Save the changes?", "حفظ التغييرات؟"),
                text: &text,
                buttons: &[
                    ui.tr("Save", "حفظ"),
                    ui.tr("Do not save", "عدم الحفظ"),
                    ui.tr("Cancel", "إلغاء"),
                ],
            };
            let answer = ui.question(&q);
            if answer.is_some() {
                self.leaving = None;
            }
            match answer {
                Some(0) => {
                    self.after = Some(then);
                    self.save(ui, self.read_only);
                }
                Some(1) => self.go(ui, then),
                _ => {}
            }
        }
        // Once saved, what was waiting for it.
        if self.sent.is_none()
            && let Some(then) = self.after.take()
            && !self.doc.is_changed()
        {
            self.go(ui, then);
        }
        let changed = self.doc.is_changed();
        if changed != self.told {
            self.told = changed;
            ui.ask(Ask::Changed(changed));
        }
        ui.hold(false);
    }

    fn pasted(&mut self, text: &str) {
        if self.finding {
            self.find.insert(text);
            self.search(self.find_from, true);
        } else {
            self.insert(text);
        }
    }

    fn given(&mut self, g: Given) {
        match g {
            Given::Document(d) => {
                self.name = d.name;
                self.read_only = d.read_only;
                let data = d.data;
                self.load(data.as_deref().unwrap_or(b""));
                self.told = false;
                if data.is_none() {
                    self.read_only = true;
                    self.note = Note::Unread;
                }
            }
            Given::Saved(how, name) => {
                let state = self.sent.take();
                match how {
                    Saved::Done => {
                        if let Some(s) = state {
                            self.doc.saved(s);
                        }
                        self.name = name;
                        self.read_only = false;
                        self.note = Note::None;
                    }
                    Saved::Failed => {
                        self.after = None;
                        self.note = Note::SaveFailed;
                    }
                    Saved::Cancelled => self.after = None,
                }
            }
            Given::Peek(..) => {}
        }
    }

    fn close(&mut self) -> bool {
        if self.doc.is_changed() {
            self.leaving = Some(Then::Close);
            return false;
        }
        true
    }
}
