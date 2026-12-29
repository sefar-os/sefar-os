// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The spreadsheet's window: its tools, the line a cell is typed in, the
//! cells and the sheets' names, and what the keys and the mouse do.

use super::typing::Typing;
use super::view::{self, Grid, Heights, View};
use super::words::Unseen;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use sefar_sdk::gui::{FieldInk, label_width};
use sefar_sdk::{
    Align, App, Ask, Document, Drag, Field, Given, Held, Item, Key, Look as Tool, MOST_SAVED, Menu,
    Popover, Question, Rect, Saved, ScrollBar, Sign, Style, Typed, Ui, blend, libsefar,
};
use sheet_core::book::{Book, Spot};
use sheet_core::csv;
use sheet_core::dates::{self, Tongue};
use sheet_core::edit::{Refused, lines};
use sheet_core::find::{Found, Text};
use sheet_core::format;
use sheet_core::formula::Wrong;
use sheet_core::funcs::Func;
use sheet_core::input;
use sheet_core::look::{Edge, Line as Stroke, Look, SIZES, Side};
use sheet_core::num;
use sheet_core::refs::{self, Area, At, COLS, ROWS, at};
use sheet_core::sheet::Value;
use sheet_core::xlsx;
use sheet_core::xml;
use sheet_core::zip::Broken;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// The inside of the window as it opens, and the smallest.
pub const OPENS: (i32, i32) = (978, 574);
pub const LEAST: (i32, i32) = (420, 294);
const TOOLS: i32 = 50;
const BAR: i32 = 42;
const FOOT: i32 = 38;
/// The line that tells what a file holds and is not shown, and a row of the
/// one for finding.
const TOLD: i32 = 38;
const FIND: i32 = 42;
/// From these widths on there is room for more tools.
const HALF: i32 = 612;
const WIDE: i32 = 940;
const FULL: i32 = 1230;
/// How often what is not saved is kept in safety, in milliseconds.
const DRAFTS: u64 = 20_000;

/// The colours to choose from: greys, then eight colours from dark to light.
#[rustfmt::skip]
const COLORS: [u32; 40] = [
    0x000000, 0x303a4a, 0x5b6675, 0x8a95a3, 0xb5bdc9, 0xd5deea, 0xedf0f4, 0xffffff,
    0x7f1d1d, 0x7c2d12, 0x713f12, 0x14532d, 0x134e4a, 0x1e3a8a, 0x4c1d95, 0x831843,
    0xc62828, 0xd9600b, 0xe0a100, 0x2e7d32, 0x0b7a75, 0x2459b0, 0x6d3bbf, 0xc2185b,
    0xef7373, 0xf5a25d, 0xffd166, 0x7cc47f, 0x5cbdb5, 0x6fa0e8, 0xa98be3, 0xec7baa,
    0xfac9c9, 0xfddcc0, 0xffefc2, 0xcdebcf, 0xc5e8e5, 0xcfdff5, 0xe1d6f6, 0xf9cfe0,
];

/// What to do when the changes are saved, or are to be lost.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    Close,
    Open,
    New,
}

/// A question that is open.
enum Asked {
    Leave(Then),
    /// Unsaved work of last time: when it was kept, and the file.
    Found(String, Vec<u8>),
    /// A text file keeps values only.
    Text,
    Delete(usize),
    /// Something to be read, with a heading.
    Told(String, String),
}

/// What is open under a tool.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pop {
    Formats,
    Sizes,
    Ink,
    Fill,
    Borders,
    Sides,
    More,
    Sheets,
    /// All of them, in a small window.
    Format,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Cut,
    Copy,
    Paste,
    PasteValues,
    Clear,
    /// Rows (or columns: false).
    Insert(bool),
    Delete(bool),
    Hide(bool),
    Show(bool),
    Fit(bool),
    New,
    SaveAs,
    SaveText,
    Redo,
    Direction,
    Lines,
    Rename,
    CopySheet,
    Before,
    After,
    HideSheet,
    ShowSheets,
    DeleteSheet,
    Merge,
    /// The rows and columns before the cell stay in view.
    Freeze,
    French,
}

/// Finding a text, and putting another in its place.
#[derive(Default)]
struct Finder {
    text: Field,
    new: Field,
    /// Whether the second is there too.
    replace: bool,
    /// Which of them the keys go to: the second?
    on: Option<bool>,
    found: Found,
    /// Once all are found: to the one here or after it, or the next one, or
    /// the one before.
    seek: Option<Seek>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seek {
    Here,
    Next,
    Before,
}

/// What the held button of the mouse is doing.
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    None,
    Cells,
    /// Rows, or columns, from this one.
    Lines(bool, u32),
    /// The size of a line: which, where the drag began, its size then and
    /// now.
    Size(bool, u32, i32, i32),
    /// Filling from the first area to the second.
    Fill(Area, Area),
    /// Naming cells in a formula; whole rows or columns.
    Point(Option<bool>),
    /// The caret, in the cell or in the line over the cells.
    Caret(bool),
    /// Nothing until it is let go.
    Idle,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Stats {
    filled: u64,
    numbers: u64,
    sum: f64,
    /// The look of the first number.
    look: u16,
}

pub struct Window {
    b: Book,
    /// The language is known, and the first book made.
    ready: bool,
    arabic: bool,
    /// The file's name; empty: it has none yet.
    name: String,
    /// It is a text file (CSV).
    csv: bool,
    read_only: bool,
    v: View,
    others: Vec<View>,
    heights: Heights,
    typing: Option<Typing>,
    /// The text as last drawn in the cell, to find the caret by the mouse.
    in_cell: Field,
    cell_text: Rect,
    /// A place being typed in the box of the cell's name.
    going: Option<Field>,
    /// The name of a sheet being typed.
    naming: Option<(u16, Field)>,
    hold: Hold,
    /// The column Tab was first pressed in: Enter goes back there.
    tab_from: Option<u32>,
    pop: Option<Pop>,
    card: Popover,
    menu: Menu,
    acts: Vec<Act>,
    paste_values: bool,
    asked: Option<Asked>,
    down_bar: ScrollBar,
    across_bar: ScrollBar,
    stats: Option<(u64, u16, Area, Stats)>,
    /// What the foot has to say, until something else is done: what went
    /// wrong, or what was done.
    note: Option<String>,
    done: Option<String>,
    /// What the file holds and is not shown; whether it is still told.
    unseen: Unseen,
    unseen_told: bool,
    finder: Option<Finder>,
    /// Functions are shown by their French names.
    french: bool,
    inbox: Option<Document>,
    /// The state of the book that is saved, and the one being saved.
    saved: u64,
    sent: Option<u64>,
    exporting: bool,
    after: Option<Then>,
    told: bool,
    /// The state of the last safety copy, when it was made, and whether the
    /// desktop has one.
    drafted: u64,
    draft_at: u64,
    draft_every: u64,
    kept: bool,
    /// One was found and not taken: it stays until something newer is saved.
    left: bool,
    text_is_fine: bool,
}

/// The time here, as a number of days.
fn now() -> f64 {
    let (y, m, d, h, min, s) = libsefar::local_time();
    dates::number(y, m, d) as f64 + f64::from(h * 3600 + min * 60 + s) / 86_400.0
}

/// The tools from the start of a row to its end.
struct Strip {
    w: i32,
    at: i32,
    end: i32,
    rtl: bool,
}

impl Strip {
    fn place(&self, x: i32, w: i32) -> Rect {
        let x = if self.rtl { self.w - x - w } else { x };
        Rect::new(x, 7, w, 36)
    }

    fn next(&mut self, w: i32) -> Rect {
        let r = self.place(self.at, w);
        self.at += w + 4;
        r
    }

    fn last(&mut self, w: i32) -> Rect {
        self.end -= w;
        let r = self.place(self.end, w);
        self.end -= 4;
        r
    }

    fn line(&mut self, ui: &mut Ui) {
        let x = self.at + 5;
        let x = if self.rtl { self.w - x - 1 } else { x };
        let t = *ui.theme();
        ui.canvas().shade(Rect::new(x, 14, 1, 22), t.text, 46);
        self.at += 15;
    }
}

/// A button with a word or two instead of an icon.
fn word(ui: &mut Ui, r: Rect, label: &str, style: Style, on: bool) -> bool {
    let t = *ui.theme();
    let touch = ui.touch(r);
    if on {
        ui.canvas().round_rect(r, t.radius, t.selected, 255);
    } else if touch.hover {
        ui.canvas().round_rect(r, t.radius, t.text, 18);
    }
    let ink = if on { t.text } else { t.soft };
    ui.text_color(r, label, style, Align::Center, ink);
    touch.clicked
}

impl Window {
    pub fn new() -> Window {
        let b = Book::new("Sheet1", Tongue::English);
        let v = View::new(b.sheets[0].id);
        Window {
            b,
            ready: false,
            arabic: false,
            name: String::new(),
            csv: false,
            read_only: false,
            v,
            others: Vec::new(),
            heights: Heights::default(),
            typing: None,
            in_cell: Field::default(),
            cell_text: Rect::new(0, 0, 0, 0),
            going: None,
            naming: None,
            hold: Hold::None,
            tab_from: None,
            pop: None,
            card: Popover::default(),
            menu: Menu::default(),
            acts: Vec::new(),
            paste_values: false,
            asked: None,
            down_bar: ScrollBar::default(),
            across_bar: ScrollBar::default(),
            stats: None,
            note: None,
            done: None,
            unseen: Unseen::default(),
            unseen_told: false,
            finder: None,
            french: false,
            inbox: None,
            saved: 0,
            sent: None,
            exporting: false,
            after: None,
            told: false,
            drafted: 0,
            draft_at: 0,
            draft_every: 0,
            kept: false,
            left: false,
            text_is_fine: false,
        }
    }

    fn tr<'s>(&self, en: &'s str, ar: &'s str) -> &'s str {
        if self.arabic { ar } else { en }
    }

    /// The file's name without its kind.
    fn stem(&self) -> &str {
        self.name.rsplit_once('.').map_or(&self.name, |n| n.0)
    }

    fn tongue(&self) -> Tongue {
        if self.arabic {
            Tongue::Arabic
        } else {
            Tongue::English
        }
    }

    fn is_changed(&self) -> bool {
        self.b.changes != self.saved
    }

    /// The place of the sheet shown.
    fn s(&self) -> usize {
        self.b.place(self.v.sheet).unwrap_or(0)
    }

    // ---- files

    fn blank(&self) -> Book {
        let mut b = Book::new(self.tr("Sheet1", "ورقة1"), self.tongue());
        b.sheets[0].rtl = self.arabic;
        b
    }

    fn take_book(&mut self, b: Book) {
        self.b = b;
        self.b.now = now();
        self.b.stir(libsefar::uptime_ms());
        self.v = View::new(self.b.sheets[self.b.active].id);
        self.others.clear();
        self.heights.forget();
        (self.typing, self.going, self.naming) = (None, None, None);
        (self.hold, self.tab_from, self.stats, self.note) = (Hold::None, None, None, None);
        (self.saved, self.sent, self.drafted) = (self.b.changes, None, self.b.changes);
        self.text_is_fine = false;
        self.b.french = self.french;
        self.unseen = Unseen::of(&self.b);
        self.unseen_told = !self.unseen.is_empty();
        (self.done, self.finder) = (None, None);
    }

    fn read(&self, name: &str, d: &[u8]) -> Result<Book, Broken> {
        if d.is_empty() {
            return Ok(self.blank());
        }
        if !is_text(name) {
            return xlsx::read(d, self.tongue(), now());
        }
        // Not in Unicode: as Windows in France writes it.
        let text =
            xml::decode(d.to_vec()).unwrap_or_else(|_| d.iter().map(|b| *b as char).collect());
        let title = name.rsplit_once('.').map_or(name, |n| n.0);
        let b = csv::open(&text, title, self.tongue(), now());
        let mut b = b.ok_or(Broken::TooLarge)?;
        b.sheets[0].rtl = sefar_sdk::gui::is_rtl(&text);
        Ok(b)
    }

    fn load(&mut self, ui: &mut Ui, d: Document) {
        let unread = String::from(self.tr("The file could not be read.", "تعذرت قراءة الملف."));
        let why = match d.data.as_deref().map(|data| self.read(&d.name, data)) {
            Some(Ok(b)) => {
                self.take_book(b);
                (self.csv, self.read_only) = (is_text(&d.name), d.read_only);
                self.name = d.name;
                self.told = false;
                return;
            }
            None => unread,
            Some(Err(Broken::Damaged)) => self
                .tr(
                    "It is damaged, or it is not a table.",
                    "الملف تالف، أو ليس ملف جداول.",
                )
                .into(),
            Some(Err(Broken::OldOrLocked)) => self
                .tr(
                    "It is of the old kind (.xls), or it is locked with a password. Save it as .xlsx without a password where it was made.",
                    "الملف من النوع القديم (.xls) أو محمي بكلمة سر. احفظه بصيغة .xlsx دون كلمة سر في البرنامج الذي أنشأه.",
                )
                .into(),
            Some(Err(Broken::TooLarge)) => self
                .tr(
                    "It has more than a million filled cells, or it is too large.",
                    "فيه أكثر من مليون خلية مملوءة، أو حجمه أكبر من الحد.",
                )
                .into(),
        };
        // Nothing may be saved over a file that was not opened.
        self.fresh(ui);
        let title = if self.arabic {
            format!("لم يُفتح \"{}\"", d.name)
        } else {
            format!("\"{}\" was not opened", d.name)
        };
        self.asked = Some(Asked::Told(title, why));
    }

    /// A new book, with no file yet.
    fn fresh(&mut self, ui: &mut Ui) {
        let b = self.blank();
        self.take_book(b);
        self.name.clear();
        (self.csv, self.read_only, self.told) = (false, false, false);
        ui.ask(Ask::Fresh);
        ui.title(self.tr("Untitled", "بلا عنوان"));
    }

    /// Whether the book has what a text file cannot keep.
    fn is_more_than_text(&self) -> bool {
        let plain = |l: &Look| {
            Look {
                format: l.format,
                ..Look::default()
            } == *l
        };
        self.b.sheets.len() > 1
            || self.b.sheets[0]
                .list(Area::ALL)
                .iter()
                .any(|(_, c)| c.formula != 0 || !plain(self.b.looks.get(c.look)))
    }

    fn save(&mut self, ui: &mut Ui, other: bool) {
        if self.sent.is_some() || self.exporting || !self.finish() {
            self.after = None;
            return;
        }
        let other = other || self.name.is_empty() || self.read_only;
        if self.csv && !other && !self.text_is_fine && self.is_more_than_text() {
            self.asked = Some(Asked::Text);
            return;
        }
        let s = self.s();
        self.b.active = s;
        let text = self.csv && !other;
        let Some(data) = self.file(text) else {
            self.after = None;
            return;
        };
        self.sent = Some(self.b.changes);
        self.done = self.b.lost_tables().first().map(|t| {
            if self.arabic {
                format!("لم يعد {t} جدولا منسقا. بقيت قيمه كلها")
            } else {
                format!("{t} is not a styled table any more. All its values stay")
            }
        });
        ui.ask(if other {
            let stem = self.stem();
            let stem = if stem.is_empty() {
                self.tr("Untitled", "بلا عنوان")
            } else {
                stem
            };
            Ask::SaveAs(data, format!("{stem}.xlsx"))
        } else {
            Ask::Save(data)
        });
    }

    /// The book as a file, or a note that says why not.
    fn file(&mut self, text: bool) -> Option<Vec<u8>> {
        let data = if text {
            csv::write(&self.b, self.s()).map(String::into_bytes)
        } else {
            Some(xlsx::write(&self.b))
        };
        let data = data.filter(|d| d.len() <= MOST_SAVED);
        if data.is_none() {
            self.note = Some(
                self.tr(
                    "Not saved: the file would be over 16 MB",
                    "لم يُحفظ: سيتجاوز الملف 16 ميغابايت",
                )
                .into(),
            );
        }
        data
    }

    /// Do `what`, asking first when there is something to lose.
    fn leave(&mut self, ui: &mut Ui, what: Then) {
        if self.finish() {
            if self.is_changed() {
                self.asked = Some(Asked::Leave(what));
            } else {
                self.go(ui, what);
            }
        }
    }

    fn go(&mut self, ui: &mut Ui, what: Then) {
        self.forget_draft(ui);
        match what {
            Then::Close => ui.quit(),
            Then::Open => ui.ask(Ask::Open),
            Then::New => self.fresh(ui),
        }
    }

    /// The safety copy is not needed any more.
    fn forget_draft(&mut self, ui: &mut Ui) {
        if core::mem::take(&mut self.kept) {
            ui.ask(Ask::Draft(None));
        }
        self.drafted = self.saved;
    }

    // ---- what is typed

    fn say(&mut self, r: Result<(), Refused>) -> bool {
        match r {
            Ok(()) => {
                self.note = None;
                true
            }
            Err(e) => {
                self.note = Some(self.why(&e));
                false
            }
        }
    }

    fn why(&self, e: &Refused) -> String {
        let ar = self.arabic;
        let near = |i: usize| -> String {
            let text = self.typing.as_ref().map_or("", |t| t.text.text());
            let rest = text.get(i + 1..).unwrap_or_default();
            rest.chars().take(12).collect()
        };
        match e {
            Refused::Formula(Wrong::Here(i)) => {
                let near = near(*i);
                match (near.is_empty(), ar) {
                    (true, false) => "The formula is not finished".into(),
                    (true, true) => "المعادلة لم تكتمل".into(),
                    (_, false) => format!("The formula is wrong here: {near}"),
                    (_, true) => format!("في المعادلة خطأ عند: {near}"),
                }
            }
            Refused::Formula(Wrong::Open(_)) => self
                .tr("A bracket or a text is not closed", "قوس أو نص لم يُغلق")
                .into(),
            Refused::Formula(Wrong::Sheet(_, name)) if ar => format!("لا توجد ورقة باسم {name}"),
            Refused::Formula(Wrong::Sheet(_, name)) => format!("There is no sheet called {name}"),
            Refused::Formula(Wrong::Count(_, f)) => {
                let f = f.info();
                let name = if self.b.french { f.fr } else { f.en };
                let args = if ar { f.args.1 } else { f.args.0 };
                let args = args.replace(';', "; ");
                if ar {
                    format!("عدد قيم {name} غير صحيح: {args}")
                } else {
                    format!("{name} takes other values: {args}")
                }
            }
            Refused::Formula(Wrong::TooLong) => self
                .tr("The formula is too long", "المعادلة أطول من الحد")
                .into(),
            Refused::Formula(Wrong::TooDeep) => self
                .tr(
                    "Too many brackets inside each other",
                    "الأقواس المتداخلة أكثر من الحد",
                )
                .into(),
            Refused::Circle(way) => {
                let name = |s: &Spot| {
                    let mut out = String::new();
                    if let Some(p) = self.b.place(s.sheet).filter(|_| s.sheet != self.v.sheet) {
                        sheet_core::formula::write_sheet(&mut out, &self.b.sheets[p].name);
                    }
                    out + &refs::name(s.at)
                };
                let mut names: Vec<String> = way.iter().take(5).map(name).collect();
                if way.len() > 5 {
                    names.push("…".into());
                }
                let names = names.join(", ");
                if ar {
                    format!("المعادلة تحتاج إلى نتيجتها هي، عبر: {names}")
                } else {
                    format!("The formula would need its own result, through {names}")
                }
            }
            Refused::TooMany => self
                .tr(
                    "A table has at most 1 000 000 filled cells",
                    "أقصى عدد للخلايا المملوءة هو 1 000 000",
                )
                .into(),
            Refused::Edge => self
                .tr(
                    "Filled cells would fall off the edge",
                    "ستخرج خلايا مملوءة من حدود الورقة",
                )
                .into(),
            Refused::Merged => self
                .tr(
                    "This would change a part of merged cells. Unmerge them first",
                    "هذا يغيّر جزءا من خلايا مدمجة. ألغِ دمجها أولا",
                )
                .into(),
            Refused::Array => self
                .tr(
                    "One formula fills these cells. They change only together",
                    "هذه الخلايا تملؤها معادلة واحدة، ولا تتغير إلا معا",
                )
                .into(),
            Refused::LastSheet => self
                .tr(
                    "At least one sheet has to be seen",
                    "يجب أن تبقى ورقة ظاهرة",
                )
                .into(),
            Refused::Name => self
                .tr("A sheet cannot have this name", "لا يصلح هذا اسما لورقة")
                .into(),
            Refused::NameTaken => self
                .tr("Another sheet has this name", "توجد ورقة بهذا الاسم")
                .into(),
        }
    }

    fn start(&mut self, text: Option<&str>) {
        // Of cells that are one, the first, also if a column selected has
        // only another of them.
        let one = self.one(self.v.cur);
        self.v.cur = one.first();
        if !self.v.sel.has(self.v.cur) {
            self.v.sel = one;
        }
        let was = self.b.typed(self.s(), self.v.cur);
        let mut t = Typing::new(self.v.sheet, self.v.cur, was, text);
        t.typed();
        self.typing = Some(t);
        self.v.follow = Some(self.v.cur);
        self.note = None;
        if let Some(f) = &mut self.finder {
            f.on = None;
        }
        self.b.forget_taken();
    }

    /// Put what is typed in its cell; false: it cannot be, and stays.
    fn finish(&mut self) -> bool {
        self.end_name();
        let Some(t) = &self.typing else { return true };
        let Some(s) = self.b.place(t.sheet) else {
            self.typing = None;
            return true;
        };
        let (at, sheet, changed) = (t.at, t.sheet, t.is_changed());
        let text: String = t.text.text().into();
        if changed {
            self.b.now = now();
            let mut done = self.b.enter(s, at, &text);
            // The last brackets may be left out.
            if let Err(Refused::Formula(Wrong::Open(_))) = done
                && text.matches('"').count().is_multiple_of(2)
            {
                let opened = text
                    .matches('(')
                    .count()
                    .saturating_sub(text.matches(')').count());
                let closed = core::iter::repeat_n(')', opened.min(64)).collect::<String>();
                if self.b.enter(s, at, &(text + &closed)).is_ok() {
                    done = Ok(());
                }
            }
            if !self.say(done) {
                return false;
            }
            self.widen(s, Area::one(at));
        }
        self.typing = None;
        self.show(sheet);
        true
    }

    /// Show the sheet with this id.
    fn show(&mut self, id: u16) {
        if self.v.sheet == id {
            return;
        }
        let new = match self.others.iter().position(|v| v.sheet == id) {
            Some(i) => self.others.swap_remove(i),
            None => View::new(id),
        };
        self.others.push(core::mem::replace(&mut self.v, new));
        self.tab_from = None;
        self.note = None;
    }

    fn end_name(&mut self) {
        let Some((id, f)) = self.naming.take() else {
            return;
        };
        if let Some(s) = self.b.place(id) {
            let mut about = self.b.about(s);
            let name = f.text().trim();
            if !name.is_empty() && name != about.name {
                about.name = name.into();
                let done = self.b.set_about(s, about);
                self.say(done);
            }
        }
    }

    // ---- changes

    /// Whether one cell is selected, or several that are one.
    fn is_single(&self) -> bool {
        self.v.sel == self.one(self.v.cur)
    }

    /// The cells that are one with `p`.
    fn one(&self, p: At) -> Area {
        self.b.sheets[self.s()].merged(p).unwrap_or(Area::one(p))
    }

    /// Cells that are one are selected as one.
    fn join(&mut self) {
        let s = self.s();
        if self.b.sheets[s].merges.is_empty() {
            return;
        }
        let a = self.v.sel;
        if !a.whole_rows() && !a.whole_cols() {
            self.v.cur = self.one(self.v.cur).first();
            self.v.sel = self.b.whole_area(s, a.with(&Area::one(self.v.cur)));
        }
    }

    /// Make the selected cells one, or apart again.
    fn merge(&mut self) {
        if !self.finish() {
            return;
        }
        let (s, a) = (self.s(), self.v.sel);
        if self.b.sheets[s].merges.iter().any(|m| m.meet(&a).is_some()) {
            self.b.unmerge(s, a);
            self.note = None;
            return;
        }
        match self.b.merge(s, a) {
            Ok(lost) => {
                self.note = None;
                self.done = (lost > 0).then(|| {
                    if self.arabic {
                        format!("بقيت القيمة الأولى وحُذف غيرها: {lost}. للتراجع Ctrl Z")
                    } else {
                        format!("Only the first value stays; {lost} went. Ctrl Z brings them back")
                    }
                });
            }
            Err(Refused::TooMany) => {
                let t = self.tr("Too many cells to be one", "عدد الخلايا أكبر من أن تُدمج");
                self.note = Some(t.into());
            }
            Err(e) => self.note = Some(self.why(&e)),
        }
    }

    /// Change the looks of the selection.
    fn restyle(&mut self, f: impl Fn(&mut Look)) {
        if self.finish() {
            let done = self.b.restyle(self.s(), self.v.sel, f);
            if self.say(done) {
                self.widen(self.s(), self.v.sel);
            }
        }
    }

    /// Room for the numbers there, as part of the change that made them.
    fn widen(&mut self, s: usize, a: Area) {
        let widths = view::wider(&self.b, s, a);
        if !widths.is_empty() {
            self.b.widen(s, &widths);
        }
    }

    fn look(&self) -> &Look {
        self.b.look(self.s(), self.v.cur)
    }

    fn formats(&self) -> [(&'static str, &'static str, String); 7] {
        let money = input::money(if self.arabic { "د.ج" } else { "DA" }, 2);
        [
            ("General", "عام", "General".into()),
            ("Number", "رقم", "#,##0.00".into()),
            ("Dinar", "دينار", money),
            ("Percent", "نسبة", "0.0%".into()),
            ("Date", "تاريخ", format::DATE.into()),
            ("Time", "وقت", "hh:mm".into()),
            ("Text", "نص", "@".into()),
        ]
    }

    /// Which of `formats` the cell has; None: another one.
    fn format(&self) -> Option<usize> {
        let id = self.look().format;
        let (f, code) = (self.b.looks.format(id), self.b.looks.code(id));
        Some(match () {
            _ if f.is_general() => 0,
            _ if f.is_text() => 6,
            _ if f.is_percent() => 3,
            _ if f.has_day() => 4,
            _ if f.has_time() => 5,
            _ if input::DINARS.iter().any(|d| code.contains(d)) => 2,
            _ if code.bytes().all(|c| b"#,0. ".contains(&c)) => 1,
            _ => return None,
        })
    }

    fn set_format(&mut self, code: &str) {
        let id = self.b.looks.add_format(code);
        self.restyle(|l| l.format = id);
    }

    /// One digit more, or one less, after the point.
    fn decimals(&mut self, more: bool) {
        let l = self.look().format;
        let (f, code) = (self.b.looks.format(l), String::from(self.b.looks.code(l)));
        if f.is_date() || f.is_text() {
            return;
        }
        let n = if f.is_general() {
            let seen = self
                .b
                .seen(self.s(), self.v.cur)
                .map(|s| s.text)
                .unwrap_or_default();
            seen.split_once(self.b.local.point).map_or(0, |p| p.1.len())
        } else {
            f.decimals()
        };
        let n = if more {
            (n + 1).min(12)
        } else {
            n.saturating_sub(1)
        };
        let code = if f.is_general() { "0" } else { &code };
        let code = format::with_decimals(code, n);
        self.set_format(&code);
    }

    fn side(&mut self, side: Side) {
        let side = if self.look().side == side {
            Side::Usual
        } else {
            side
        };
        self.restyle(|l| l.side = side);
    }

    fn sum(&mut self) {
        if !self.finish() {
            return;
        }
        let s = self.s();
        let sheet = &self.b.sheets[s];
        let number = |p: At| matches!(sheet.value(p), Value::Num(_));
        let empty = |p: At| sheet.get(p).is_empty();
        let name = if self.b.french { "SOMME" } else { "SUM" };
        let a = self.v.sel;
        if self.is_single() {
            // The numbers over it, or else before it.
            let p = self.v.cur;
            let (mut r, mut c) = (p.row, p.col);
            while r > 0 && number(at(r - 1, p.col)) {
                r -= 1;
            }
            while c > 0 && number(at(p.row, c - 1)) {
                c -= 1;
            }
            let of = if r < p.row {
                refs::area_name(Area::new(at(r, p.col), at(p.row - 1, p.col)))
            } else if c < p.col {
                refs::area_name(Area::new(at(p.row, c), at(p.row, p.col - 1)))
            } else {
                String::new()
            };
            self.start(Some(&format!("={name}({of})")));
            if let Some(t) = &mut self.typing {
                let end = t.text.text().len() - 1;
                t.text.place(end, false);
            }
            return;
        }
        if a.count() > 1_000_000 {
            return;
        }
        // Under each column, or at the end of one row: in the last cells if
        // they are empty.
        let along = a.rows() == 1;
        let last_empty = if along {
            empty(a.last())
        } else {
            (a.c0..=a.c1).all(|c| empty(at(a.r1, c)))
        };
        let (mut of, mut to) = (a, a.last());
        match (along, last_empty) {
            (true, true) => of.c1 -= 1,
            (true, false) => to.col += 1,
            (false, true) => of.r1 -= 1,
            (false, false) => to.row += 1,
        }
        if to.row >= ROWS || to.col >= COLS {
            return;
        }
        let mut all = Vec::new();
        if along {
            all.push((to, format!("={name}({})", refs::area_name(of))));
        } else {
            for c in a.c0..=a.c1 {
                let of = Area::new(at(of.r0, c), at(of.r1, c));
                if of.cells().any(number) {
                    all.push((at(to.row, c), format!("={name}({})", refs::area_name(of))));
                }
            }
        }
        let done = self.b.enter_all(s, &all);
        if self.say(done) {
            self.widen(s, Area::new(at(to.row, a.c0), to));
            self.v.follow = Some(to);
        }
    }

    fn back(&mut self, undo: bool) {
        self.typing = None;
        self.b.now = now();
        let at = if undo { self.b.undo() } else { self.b.redo() };
        self.note = None;
        if let Some((sheet, area)) = at
            && self.b.place(sheet).is_some()
        {
            self.show(sheet);
            self.v.select(area);
        }
    }

    fn copy(&mut self, ui: &mut Ui, cut: bool) {
        match self.b.copy(self.s(), self.v.sel, cut) {
            Ok(t) => {
                ui.copy(t);
                self.note = None;
            }
            Err(e) => self.note = Some(self.why(&e)),
        }
    }

    fn clear(&mut self) {
        self.b.now = now();
        let done = self.b.clear(self.s(), self.v.sel, false);
        self.say(done);
    }

    fn act(&mut self, ui: &mut Ui, a: Act) {
        let s = self.s();
        let sel = self.v.sel;
        let span = |down: bool| {
            if down {
                (sel.r0, sel.rows())
            } else {
                (sel.c0, sel.cols())
            }
        };
        let cells = !matches!(a, Act::New | Act::SaveAs | Act::Redo | Act::Rename);
        if cells && !self.finish() {
            return;
        }
        self.b.now = now();
        match a {
            Act::Cut | Act::Copy => self.copy(ui, a == Act::Cut),
            Act::Paste | Act::PasteValues => {
                self.paste_values = a == Act::PasteValues;
                ui.paste();
            }
            Act::Clear => self.clear(),
            Act::Insert(down) => {
                let (i, n) = span(down);
                let done = self.b.insert_lines(s, down, i, n);
                self.say(done);
            }
            Act::Delete(down) => {
                let (i, n) = span(down);
                let done = self.b.delete_lines(s, down, i, n);
                if !self.say(done) {
                    return;
                }
                let p = sel.first();
                self.v.select(if down {
                    lines(true, i, 1)
                } else {
                    lines(false, i, 1)
                });
                self.v.cur = p;
            }
            Act::Hide(down) | Act::Show(down) => {
                let (i, n) = span(down);
                let hide = a == Act::Hide(down);
                self.b.set_lines(s, down, i, i + n - 1, |r| r.hidden = hide);
            }
            Act::Fit(down) => {
                let (i, n) = span(down);
                self.fit(down, i, n);
            }
            Act::New => self.leave(ui, Then::New),
            Act::SaveAs => self.save(ui, true),
            Act::SaveText => {
                if let Some(data) = self.file(true) {
                    let stem = self.stem();
                    let stem = if stem.is_empty() {
                        self.tr("Untitled", "بلا عنوان")
                    } else {
                        stem
                    };
                    ui.ask(Ask::Export(data, format!("{stem}.csv")));
                    self.exporting = true;
                }
            }
            Act::Redo => self.back(false),
            Act::Direction | Act::Lines | Act::HideSheet => {
                let mut about = self.b.about(s);
                match a {
                    Act::Direction => about.rtl = !about.rtl,
                    Act::Lines => about.grid = !about.grid,
                    _ => about.hidden = true,
                }
                let done = self.b.set_about(s, about);
                self.say(done);
            }
            Act::Merge => self.merge(),
            Act::Freeze => {
                let mut about = self.b.about(s);
                about.frozen = match (about.frozen, self.v.cur) {
                    (f, _) if f != at(0, 0) => at(0, 0),
                    // Of the first cell: the first row.
                    (_, p) if p == at(0, 0) => at(1, 0),
                    (_, p) => p,
                };
                (self.v.top, self.v.left) = (0, 0);
                self.v.follow = Some(self.v.cur);
                let done = self.b.set_about(s, about);
                self.say(done);
            }
            Act::French => {
                self.french = !self.french;
                self.b.french = self.french;
            }
            Act::ShowSheets => {
                for i in 0..self.b.sheets.len() {
                    let mut about = self.b.about(i);
                    if about.hidden {
                        about.hidden = false;
                        let _ = self.b.set_about(i, about);
                    }
                }
            }
            Act::Rename => {
                let mut f = Field::new(&self.b.sheets[s].name);
                f.select_all();
                self.naming = Some((self.v.sheet, f));
            }
            Act::CopySheet => {
                let name = self.b.new_name(&self.b.sheets[s].name.clone());
                let done = self.b.copy_sheet(s, &name);
                if self.say(done) {
                    self.show(self.b.sheets[s + 1].id);
                }
            }
            Act::Before if s > 0 => self.b.move_sheet(s, s - 1),
            Act::After if s + 1 < self.b.sheets.len() => self.b.move_sheet(s, s + 1),
            Act::Before | Act::After => {}
            Act::DeleteSheet => {
                if self.b.sheets[s].used().is_some() {
                    self.asked = Some(Asked::Delete(s));
                } else {
                    let done = self.b.remove_sheet(s);
                    self.say(done);
                }
            }
        }
    }

    /// An act of a menu, without the menu.
    #[cfg(test)]
    fn act_for_test(&mut self, a: Act) {
        let mut s = sefar_sdk::preview::Screen::new((9, 9), true, false);
        s.with(|ui| self.act(ui, a));
    }

    fn add_sheet(&mut self) {
        if !self.finish() {
            return;
        }
        let name = self.b.new_name(self.tr("Sheet", "ورقة"));
        let i = self.s() + 1;
        let done = self.b.add_sheet(i, &name);
        if self.say(done) {
            self.b.sheets[i].rtl = self.b.sheets[i - 1].rtl;
            self.show(self.b.sheets[i].id);
        }
    }

    /// Columns as wide as what is in them, rows as high.
    fn fit(&mut self, down: bool, i: u32, n: u32) {
        let s = self.s();
        if down {
            self.b
                .set_lines(s, true, i, i + n - 1, |r| (r.size, r.chosen) = (0, false));
            return;
        }
        // Columns with nothing in them stay as they are.
        let last = self.b.sheets[s].used().map_or(0, |a| a.c1);
        let sizes: Vec<u16> = (i..(i + n).min(last + 1))
            .map(|c| view::fitting(&self.b, s, c) as u16)
            .collect();
        for (k, w) in sizes.into_iter().enumerate() {
            let c = i + k as u32;
            self.b
                .set_lines(s, false, c, c, |r| (r.size, r.chosen) = (w, true));
        }
    }

    // ---- keys

    /// To the next cell after typing: within a selection of several, or on.
    fn next(&mut self, down: bool, back: bool) {
        let s = self.s();
        let (single, one) = (self.is_single(), self.one(self.v.cur));
        let v = &mut self.v;
        let a = v.sel;
        let sheet = &self.b.sheets[s];
        if single || a.count() > 1_000_000 {
            let by = if back { -1 } else { 1 };
            // From the end of cells that are one.
            let mut p = v.cur;
            if !back {
                (p.row, p.col) = if down {
                    (one.r1, p.col)
                } else {
                    (p.row, one.c1)
                };
            }
            if down {
                p.row = view::step(&sheet.rows, p.row, by, ROWS);
                if let Some(c) = self.tab_from.take().filter(|_| !back) {
                    p.col = c;
                }
            } else {
                self.tab_from.get_or_insert(p.col);
                p.col = view::step(&sheet.cols, p.col, by, COLS);
            }
            v.go(p);
            return;
        }
        // Round and round in the selection.
        let (rows, cols) = (u64::from(a.rows()), u64::from(a.cols()));
        let (r, c) = (u64::from(v.cur.row - a.r0), u64::from(v.cur.col - a.c0));
        let n = rows * cols;
        let mut i = if down { c * rows + r } else { r * cols + c };
        for _ in 0..n.min(5000) {
            i = if back { (i + n - 1) % n } else { (i + 1) % n };
            let (r, c) = if down {
                (i % rows, i / rows)
            } else {
                (i / cols, i % cols)
            };
            v.cur = at(a.r0 + r as u32, a.c0 + c as u32);
            // Of cells that are one, the first.
            if sheet.merged(v.cur).is_none_or(|m| m.first() == v.cur) {
                break;
            }
        }
        v.follow = Some(v.cur);
    }

    /// Where Ctrl and an arrow go: to the end of the filled cells, or to
    /// the next filled one.
    fn jump(&self, from: At, down: bool, back: bool) -> At {
        let sheet = &self.b.sheets[self.s()];
        let most = if down { ROWS - 1 } else { COLS - 1 };
        let start = if down { from.row } else { from.col };
        let end = match sheet.used() {
            _ if back => 0,
            Some(a) => {
                if down {
                    a.r1
                } else {
                    a.c1
                }
            }
            None => 0,
        };
        let cell = |i: u32| {
            if down {
                at(i, from.col)
            } else {
                at(from.row, i)
            }
        };
        let full = |i: u32| !sheet.get(cell(i)).is_empty();
        let next = |i: u32| {
            if back {
                i.checked_sub(1)
            } else {
                (i < end).then_some(i + 1)
            }
        };
        let edge = if back { 0 } else { most };
        let Some(first) = next(start) else {
            return cell(edge);
        };
        let mut i = first;
        if full(start) && full(first) {
            while let Some(n) = next(i).filter(|n| full(*n)) {
                i = n;
            }
            return cell(i);
        }
        while !full(i) {
            match next(i) {
                Some(n) => i = n,
                None => return cell(edge),
            }
        }
        cell(i)
    }

    /// The cell an arrow leads to from `p`.
    fn arrow(&self, g: &Grid, p: At, k: Key, ctrl: bool) -> Option<At> {
        let sheet = &self.b.sheets[self.s()];
        let (down, back) = match k {
            Key::Up => (true, true),
            Key::Down => (true, false),
            Key::Left => (false, !g.rtl),
            Key::Right => (false, g.rtl),
            Key::PageUp | Key::PageDown => {
                let n = g.whole(true).max(2) as i64 - 1;
                let by = if k == Key::PageUp { -n } else { n };
                return Some(at(view::step(&sheet.rows, p.row, by, ROWS), p.col));
            }
            _ => return None,
        };
        // Out of cells that are one from their side.
        let one = self.one(p);
        let p = match (down, back) {
            (true, true) => at(one.r0, p.col),
            (true, false) => at(one.r1, p.col),
            (false, true) => at(p.row, one.c0),
            (false, false) => at(p.row, one.c1),
        };
        if ctrl {
            return Some(self.jump(p, down, back));
        }
        let by = if back { -1 } else { 1 };
        Some(if down {
            at(view::step(&sheet.rows, p.row, by, ROWS), p.col)
        } else {
            at(p.row, view::step(&sheet.cols, p.col, by, COLS))
        })
    }

    fn key(&mut self, ui: &mut Ui, g: &Grid, k: Key, held: Held) {
        let Held { shift, ctrl } = held;
        match k {
            Key::Ctrl('s') => return self.save(ui, shift),
            Key::Ctrl('o') => return self.leave(ui, Then::Open),
            Key::Ctrl('n') => return self.leave(ui, Then::New),
            Key::Ctrl('f') | Key::Ctrl('h') => {
                if self.finish() {
                    self.find(k == Key::Ctrl('h'));
                }
                return;
            }
            _ => {}
        }
        self.done = None;
        if self.typing.is_some() {
            return self.type_key(ui, g, k, held);
        }
        if let Some(p) = self.arrow(g, if shift { self.v.far } else { self.v.cur }, k, ctrl) {
            self.tab_from = None;
            self.note = None;
            if shift {
                self.v.stretch(p);
            } else {
                self.v.go(p);
            }
            return;
        }
        match k {
            Key::Ctrl('z') => self.back(!shift),
            Key::Ctrl('y') => self.back(false),
            Key::Ctrl('c') => self.copy(ui, false),
            Key::Ctrl('x') => self.copy(ui, true),
            Key::Ctrl('v') => self.act(ui, if shift { Act::PasteValues } else { Act::Paste }),
            Key::Ctrl('a') => {
                // What is filled first, then the whole sheet.
                let used = self.b.sheets[self.s()].used();
                let cur = self.v.cur;
                let a = used
                    .filter(|a| *a != self.v.sel && a.has(cur))
                    .unwrap_or(Area::ALL);
                (self.v.sel, self.v.far) = (a, a.last());
            }
            Key::Ctrl('b') => {
                let on = !self.look().bold;
                self.restyle(|l| l.bold = on);
            }
            Key::Ctrl('i') => {
                let on = !self.look().italic;
                self.restyle(|l| l.italic = on);
            }
            Key::Ctrl('u') => {
                let on = !self.look().underline;
                self.restyle(|l| l.underline = on);
            }
            Key::Ctrl('e') => self.start(None),
            Key::Ctrl('d') | Key::Ctrl('r') => {
                // The first row (or column) of the selection into the others.
                let (mut from, to) = (self.v.sel, self.v.sel);
                if k == Key::Ctrl('d') {
                    from.r1 = from.r0
                } else {
                    from.c1 = from.c0
                }
                if from != to && to.count() <= 1_000_000 {
                    let done = self.b.fill(self.s(), from, to);
                    self.say(done);
                }
            }
            Key::Ctrl('g') => self.go_to(),
            Key::Ctrl(_) => {}
            Key::Enter => self.next(true, shift),
            Key::Tab => self.next(false, shift),
            Key::Escape => {
                self.b.forget_taken();
                self.note = None;
            }
            Key::Delete | Key::Backspace => self.clear(),
            Key::Home | Key::End => {
                let used = self.b.sheets[self.s()]
                    .used()
                    .map_or(at(0, 0), |a| a.last());
                let from = if shift { self.v.far } else { self.v.cur };
                let p = match (k, ctrl) {
                    (Key::Home, true) => at(0, 0),
                    (Key::Home, _) => at(from.row, 0),
                    (_, true) => used,
                    _ => at(from.row, used.col),
                };
                if shift {
                    self.v.stretch(p)
                } else {
                    self.v.go(p)
                }
            }
            Key::Char('\n') => {}
            Key::Char(c) => {
                let mut b = [0; 4];
                self.start(Some(c.encode_utf8(&mut b)));
            }
            _ => {}
        }
    }

    fn type_key(&mut self, ui: &mut Ui, g: &Grid, k: Key, held: Held) {
        let Some(t) = &mut self.typing else { return };
        if let Some((_, v)) = t.guesses(&self.b) {
            let n = v.len().min(guesses_shown(ui));
            match k {
                Key::Up => return t.on = (t.on + n - 1) % n,
                Key::Down => return t.on = (t.on + 1) % n,
                Key::Tab | Key::Enter => {
                    let f = v[t.on.min(n - 1)];
                    return t.complete(&self.b, f);
                }
                Key::Escape => return t.hidden = true,
                _ => {}
            }
        }
        if k == Key::Ctrl('t') {
            return self.fix();
        }
        let arrow = matches!(
            k,
            Key::Up | Key::Down | Key::Left | Key::Right | Key::PageUp | Key::PageDown
        );
        match k {
            Key::Escape => {
                let sheet = t.sheet;
                self.typing = None;
                self.note = None;
                self.show(sheet);
            }
            Key::Enter | Key::Tab => {
                if self.finish() {
                    self.next(k == Key::Enter, held.shift);
                }
            }
            _ if arrow && t.can_point() && (!t.stay || t.is_pointing()) => {
                let (from, to) = (t.from, t.to);
                let start = if t.is_pointing() { to } else { t.at };
                let Some(p) = self.arrow(g, start, k, held.ctrl) else {
                    return;
                };
                let p = self.one(p).first();
                if let Some(t) = &mut self.typing {
                    let from = if held.shift && t.is_pointing() {
                        from
                    } else {
                        p
                    };
                    t.point(&self.b, self.v.sheet, from, p, None);
                }
                self.v.follow = Some(p);
            }
            _ if arrow && !t.stay => {
                if self.finish()
                    && let Some(p) = self.arrow(g, self.v.cur, k, false)
                {
                    self.v.go(p);
                }
            }
            _ => {
                let mut out = Typed::default();
                ui.field_key(&mut t.text, k, held, &mut out);
                if out.changed || !matches!(k, Key::Ctrl(_)) {
                    t.typed();
                    self.note = None;
                }
            }
        }
    }

    fn fix(&mut self) {
        if let Some(t) = &mut self.typing {
            t.fix(&self.b);
        }
    }

    fn go_to(&mut self) {
        if self.finish() {
            let mut f = Field::new(&refs::name(self.v.cur));
            f.ltr = true;
            f.select_all();
            self.going = Some(f);
        }
    }

    /// Go where the name typed says.
    fn went(&mut self) {
        let Some(f) = self.going.take() else { return };
        let text = f.text().trim();
        let (sheet, place) = match text.rsplit_once('!') {
            Some((s, p)) => (self.b.named(s.trim_matches('\'')), p),
            None => (Some(self.s()), text),
        };
        // Cells may have a name of their own.
        if let Some((sheet, a)) = self.b.named_cells(text, self.v.sheet) {
            self.show(sheet);
            self.v.select(a);
            self.note = None;
            return;
        }
        let place = place.replace('$', "").to_uppercase();
        match (sheet, refs::read_area(&place)) {
            (Some(s), Some(a)) => {
                self.show(self.b.sheets[s].id);
                self.v.select(a);
                self.note = None;
            }
            _ => {
                self.note = Some(
                    self.tr("There is no such cell", "لا توجد خلية بهذا الاسم")
                        .into(),
                );
            }
        }
    }

    // ---- the mouse

    fn mouse(&mut self, ui: &mut Ui, g: &Grid) {
        let turned = ui.wheel(g.r);
        if turned != 0 {
            let sheet = &self.b.sheets[g.s];
            let by = i64::from(turned) * 3;
            if ui.holding().shift {
                self.v.left = view::step(&sheet.cols, self.v.left, by, COLS);
            } else {
                self.v.top = view::step(&sheet.rows, self.v.top, by, ROWS);
            }
        }
        if let Some(p) = ui.right_click(g.r) {
            self.context(g, p);
        }
        // The bars at the end and at the foot take their own.
        let inner = {
            let r = g.r;
            let x = if g.rtl { r.x + 11 } else { r.x };
            Rect::new(x, r.y, r.w - 11, r.h - 11)
        };
        match ui.drag(inner) {
            Some(d) => self.held(ui, g, d),
            None => {
                if self.hold != Hold::None {
                    // What is drawn before this showed it held.
                    ui.wake(1);
                }
                self.let_go();
            }
        }
    }

    fn held(&mut self, ui: &mut Ui, g: &Grid, d: Drag) {
        if d.start {
            self.hold = self.press(ui, g, d);
        }
        // Beyond the cells they move under the mouse.
        let cells = g.cells();
        let moves = matches!(
            self.hold,
            Hold::Cells | Hold::Fill(..) | Hold::Point(_) | Hold::Lines(..)
        );
        // Down and somewhere else already, in one picture.
        let moved = !d.start || d.to != d.from;
        if moves && !d.start && !cells.contains(d.to.0, d.to.1) {
            let sheet = &self.b.sheets[g.s];
            let way = |x: i32, from: i32, size: i32| match x {
                x if x < from => -1,
                x if x >= from + size => 1,
                _ => 0,
            };
            let down = way(d.to.1, cells.y, cells.h);
            let across = way(d.to.0, cells.x, cells.w) * if g.rtl { -1 } else { 1 };
            let only = match self.hold {
                Hold::Lines(true, _) => (1, 0),
                Hold::Lines(false, _) => (0, 1),
                _ => (1, 1),
            };
            self.v.top = view::step(&sheet.rows, self.v.top, down * only.0, ROWS);
            self.v.left = view::step(&sheet.cols, self.v.left, across * only.1, COLS);
            ui.wake(60);
        }
        let p = g.at(d.to);
        match self.hold {
            Hold::Cells if moved && p != self.v.far => {
                self.v.stretch(p);
                self.v.follow = None;
            }
            Hold::Lines(down, from) if moved => {
                let to = if down { p.row } else { p.col };
                let (a, b) = (from.min(to), from.max(to));
                self.v.sel = lines(down, a, b - a + 1);
                self.v.far = if down {
                    at(to, COLS - 1)
                } else {
                    at(ROWS - 1, to)
                };
            }
            Hold::Size(down, i, from, _) => {
                let line = |v: &[view::Line]| v.iter().find(|l| l.i == i).map_or(0, |l| l.size);
                let was = line(if down { &g.rows } else { &g.cols });
                let by = if down { d.to.1 - from } else { d.to.0 - from };
                let by = if !down && g.rtl { -by } else { by };
                self.hold = Hold::Size(down, i, from, (was + by).clamp(0, 1200));
            }
            Hold::Fill(from, _) => {
                let mut to = from;
                let rows = i64::from(
                    p.row
                        .saturating_sub(from.r1)
                        .max(from.r0.saturating_sub(p.row)),
                );
                let cols = i64::from(
                    p.col
                        .saturating_sub(from.c1)
                        .max(from.c0.saturating_sub(p.col)),
                );
                // Along the longer way, as it looks.
                if rows * 26 >= cols * 96 {
                    (to.r0, to.r1) = (to.r0.min(p.row), to.r1.max(p.row));
                } else {
                    (to.c0, to.c1) = (to.c0.min(p.col), to.c1.max(p.col));
                }
                self.hold = Hold::Fill(from, to);
            }
            Hold::Point(whole) => {
                let shown = self.v.sheet;
                if let Some(t) = &mut self.typing
                    && (d.start || p != t.to)
                {
                    let on = ui.holding().shift && t.is_pointing();
                    let from = if d.start && !on { g.at(d.from) } else { t.from };
                    let one = self.b.sheets[g.s].merged(p).filter(|m| m.has(from));
                    let (from, p) = one.map_or((from, p), |m| (m.first(), m.first()));
                    t.point(&self.b, shown, from, p, whole);
                }
            }
            Hold::Caret(in_cell) => {
                if let Some(t) = &mut self.typing {
                    let i = if in_cell {
                        self.in_cell.at(Style::Body, self.cell_text, false, d.to.0)
                    } else {
                        t.text.at(Style::Body, self.cell_text, false, d.to.0)
                    };
                    match (d.start, d.times) {
                        (true, 2) => t.text.select_word(i),
                        (true, 3) => t.text.select_all(),
                        (true, _) => t.text.place(i, ui.holding().shift),
                        (false, 1) => t.text.place(i, true),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// The button went down: on what?
    fn press(&mut self, ui: &mut Ui, g: &Grid, d: Drag) -> Hold {
        let (x, y) = d.from;
        let shift = ui.holding().shift;
        if self.going.take().is_some() {
            self.note = None;
        }
        self.done = None;
        if let Some(f) = &mut self.finder {
            f.on = None;
        }
        if self.typing.is_some() && self.cell_text.contains(x, y) {
            if let Some(t) = &mut self.typing {
                t.stay = true;
                t.typed();
            }
            return Hold::Caret(true);
        }
        let pointing = self.typing.as_ref().is_some_and(Typing::can_point);
        if g.corner().contains(x, y) {
            if self.finish() {
                self.v.sel = Area::ALL;
                self.v.far = Area::ALL.last();
            }
            return Hold::Idle;
        }
        for down in [false, true] {
            if !g.heads(down).contains(x, y) {
                continue;
            }
            if let Some(l) = g.edge_at(down, d.from) {
                if !self.finish() {
                    return Hold::Idle;
                }
                if d.times == 2 {
                    let (i, n) = self.lines_with(down, l.i);
                    self.fit(down, i, n);
                    return Hold::Idle;
                }
                return Hold::Size(down, l.i, if down { y } else { x }, l.size);
            }
            let p = g.at(d.from);
            if pointing {
                return Hold::Point(Some(down));
            }
            if !self.finish() {
                return Hold::Idle;
            }
            let i = if down { p.row } else { p.col };
            let whole = if down {
                self.v.sel.whole_rows()
            } else {
                self.v.sel.whole_cols()
            };
            let from = match (shift && whole, down) {
                (true, true) => self.v.cur.row,
                (true, false) => self.v.cur.col,
                _ => i,
            };
            let (a, b) = (from.min(i), from.max(i));
            self.v.sel = lines(down, a, b - a + 1);
            self.v.cur = if down { at(from, 0) } else { at(0, from) };
            self.v.far = if down {
                at(i, COLS - 1)
            } else {
                at(ROWS - 1, i)
            };
            self.note = None;
            return Hold::Lines(down, from);
        }
        if self.typing.is_none() && self.handle(g).is_some_and(|h| h.grow(3).contains(x, y)) {
            return Hold::Fill(self.v.sel, self.v.sel);
        }
        if pointing {
            return Hold::Point(None);
        }
        if !self.finish() {
            return Hold::Idle;
        }
        self.tab_from = None;
        let p = g.at(d.from);
        if d.times == 2 && self.one(p).first() == self.v.cur {
            self.start(None);
            return Hold::Idle;
        }
        self.note = None;
        if shift {
            self.v.stretch(p)
        } else {
            self.v.go(p)
        }
        Hold::Cells
    }

    /// The lines whose size changes with line `i`: the whole ones selected.
    fn lines_with(&self, down: bool, i: u32) -> (u32, u32) {
        let a = self.v.sel;
        match down {
            true if a.whole_rows() && !a.whole_cols() && (a.r0..=a.r1).contains(&i) => {
                (a.r0, a.rows())
            }
            false if a.whole_cols() && !a.whole_rows() && (a.c0..=a.c1).contains(&i) => {
                (a.c0, a.cols())
            }
            _ => (i, 1),
        }
    }

    fn let_go(&mut self) {
        match core::mem::replace(&mut self.hold, Hold::None) {
            Hold::Size(down, i, _, size) => {
                let (a, n) = self.lines_with(down, i);
                let s = self.s();
                let was = &self.b.sheets[s];
                let old = if down {
                    self.heights.of(&self.b, s, i)
                } else {
                    was.cols.size(i, was.col) as i32
                };
                if old != size {
                    self.b.set_lines(s, down, a, a + n - 1, |r| {
                        if size < 5 {
                            r.hidden = true;
                        } else {
                            (r.size, r.chosen) = (size as u16, true);
                        }
                    });
                }
            }
            Hold::Fill(from, to) if from != to => {
                self.b.now = now();
                let done = self.b.fill(self.s(), from, to);
                if self.say(done) {
                    (self.v.sel, self.v.far) = (to, to.last());
                }
            }
            _ => {}
        }
    }

    /// The little square at the end of the selection, for filling.
    fn handle(&self, g: &Grid) -> Option<Rect> {
        let last = self.v.sel.last();
        let r = g.rect(Area::one(last))?;
        let x = if g.rtl { r.x } else { r.x + r.w - 1 };
        let h = Rect::new(x - 5, r.y + r.h - 6, 9, 9);
        let c = g.cells();
        (c.contains(h.x + 4, h.y + 4)).then_some(h)
    }

    fn context(&mut self, g: &Grid, p: (i32, i32)) {
        if !self.finish() {
            return;
        }
        let cell = g.at(p);
        let edit = [Act::Cut, Act::Copy, Act::Paste];
        let mut acts = Vec::from(edit);
        let heads = [false, true]
            .into_iter()
            .find(|d| g.heads(*d).contains(p.0, p.1));
        if let Some(down) = heads {
            let (i, whole, a) = if down {
                (
                    cell.row,
                    self.v.sel.whole_rows(),
                    (self.v.sel.r0, self.v.sel.r1),
                )
            } else {
                (
                    cell.col,
                    self.v.sel.whole_cols(),
                    (self.v.sel.c0, self.v.sel.c1),
                )
            };
            if !whole || i < a.0 || i > a.1 {
                self.v.select(lines(down, i, 1));
                self.v.follow = None;
            }
            acts.extend([
                Act::Insert(down),
                Act::Delete(down),
                Act::Fit(down),
                Act::Hide(down),
                Act::Show(down),
            ]);
        } else if g.cells().contains(p.0, p.1) {
            if !self.v.sel.has(cell) {
                self.v.go(cell);
            }
            acts.extend([
                Act::PasteValues,
                Act::Clear,
                Act::Insert(true),
                Act::Insert(false),
                Act::Delete(true),
                Act::Delete(false),
                Act::Merge,
            ]);
        } else {
            return;
        }
        self.acts = acts;
        self.menu.open(p.0, p.1);
    }

    fn item(&self, a: Act, can_paste: bool) -> Item<'static> {
        let ar = self.arabic;
        let n = |down: bool| {
            if down {
                self.v.sel.rows()
            } else {
                self.v.sel.cols()
            }
        };
        let one = |down: bool| n(down) == 1;
        let (sign, en, arabic, keys) = match a {
            Act::Cut => (Sign::Cut, "Cut", "قص", "Ctrl X"),
            Act::Copy => (Sign::Copy, "Copy", "نسخ", "Ctrl C"),
            Act::Paste => (Sign::Paste, "Paste", "لصق", "Ctrl V"),
            Act::PasteValues => (Sign::Paste, "Paste values", "لصق القيم فقط", "Ctrl Shift V"),
            Act::Clear => (Sign::X, "Clear", "مسح المحتوى", "Delete"),
            Act::Insert(true) if one(true) => (Sign::Plus, "Insert a row", "إدراج صف", ""),
            Act::Insert(true) => (Sign::Plus, "Insert rows", "إدراج صفوف", ""),
            Act::Insert(false) if one(false) => (Sign::Plus, "Insert a column", "إدراج عمود", ""),
            Act::Insert(false) => (Sign::Plus, "Insert columns", "إدراج أعمدة", ""),
            Act::Delete(true) if one(true) => (Sign::Bin, "Delete the row", "حذف الصف", ""),
            Act::Delete(true) => (Sign::Bin, "Delete the rows", "حذف الصفوف", ""),
            Act::Delete(false) if one(false) => (Sign::Bin, "Delete the column", "حذف العمود", ""),
            Act::Delete(false) => (Sign::Bin, "Delete the columns", "حذف الأعمدة", ""),
            Act::Hide(_) => (Sign::Minus, "Hide", "إخفاء", ""),
            Act::Show(_) => (Sign::Eye, "Show what is hidden", "إظهار المخفي", ""),
            Act::Fit(false) => (Sign::Fit, "Width to fit", "عرض يناسب المحتوى", ""),
            Act::Fit(true) => (Sign::Fit, "Height to fit", "ارتفاع يناسب المحتوى", ""),
            Act::New => (Sign::Plus, "New", "جديد", "Ctrl N"),
            Act::SaveAs => (Sign::Save, "Save as…", "حفظ باسم…", "Ctrl Shift S"),
            Act::SaveText => (Sign::Doc, "Save as text (CSV)…", "حفظ كنص (CSV)…", ""),
            Act::Redo => (Sign::Redo, "Redo", "إعادة", "Ctrl Y"),
            Act::Direction => (Sign::Turn, "Right to left", "من اليمين إلى اليسار", ""),
            Act::Lines => (Sign::Grid, "Lines between cells", "خطوط بين الخلايا", ""),
            Act::Rename => (Sign::Doc, "Rename", "تغيير الاسم", ""),
            Act::CopySheet => (Sign::Copy, "Duplicate", "تكرار الورقة", ""),
            Act::Before => (
                if ar { Sign::Next } else { Sign::Prev },
                "Move before",
                "تقديم",
                "",
            ),
            Act::After => (
                if ar { Sign::Prev } else { Sign::Next },
                "Move after",
                "تأخير",
                "",
            ),
            Act::HideSheet => (Sign::Minus, "Hide the sheet", "إخفاء الورقة", ""),
            Act::ShowSheets => (Sign::Eye, "Show hidden sheets", "إظهار الأوراق المخفية", ""),
            Act::DeleteSheet => (Sign::Bin, "Delete the sheet", "حذف الورقة", ""),
            Act::Merge if self.one(self.v.cur).is_one() => {
                (Sign::Merge, "Merge the cells", "دمج الخلايا", "")
            }
            Act::Merge => (Sign::Merge, "Unmerge", "إلغاء الدمج", ""),
            Act::Freeze if self.b.sheets[self.s()].frozen == at(0, 0) => (
                Sign::Lock,
                "Freeze what is before the cell",
                "تثبيت ما قبل الخلية",
                "",
            ),
            Act::Freeze => (Sign::Lock, "Unfreeze", "إلغاء التثبيت", ""),
            Act::French => (
                Sign::Sum,
                "French function names",
                "أسماء الدوال بالفرنسية",
                "",
            ),
        };
        let s = self.s();
        let seen = self.b.sheets.iter().filter(|s| !s.hidden).count();
        let on = match a {
            Act::Paste | Act::PasteValues => can_paste,
            Act::Redo => self.b.can_redo(),
            Act::Before => s > 0,
            Act::After => s + 1 < self.b.sheets.len(),
            Act::HideSheet | Act::DeleteSheet => seen > 1,
            Act::ShowSheets => seen < self.b.sheets.len(),
            Act::Merge => !self.is_single() || !self.one(self.v.cur).is_one(),
            _ => true,
        };
        Item::new(sign, if ar { arabic } else { en }, keys).enabled(on)
    }

    // ---- the parts of the window

    fn open(&mut self, p: Pop, under: Rect) {
        self.pop = Some(p);
        self.card.open(under);
    }

    fn has(&self, p: Pop) -> bool {
        self.pop == Some(p) && self.card.is_open()
    }

    fn tools(&mut self, ui: &mut Ui) {
        let w = ui.width();
        let t = *ui.theme();
        let mut s = Strip {
            w,
            at: 12,
            end: w - 12,
            rtl: self.arabic,
        };
        let live = |on: bool| if on { Tool::Plain } else { Tool::Off };
        let full = w >= FULL;
        for (sign, label, open) in [
            (Sign::Folder, ui.tr("Open", "فتح"), true),
            (Sign::Save, ui.tr("Save", "حفظ"), false),
        ] {
            let label = if full { label } else { "" };
            let wide = if full {
                ui.text_width(label, Style::Body) + 52
            } else {
                34
            };
            let r = s.next(wide);
            if ui.tool(r, sign, label, Tool::Plain) {
                if open {
                    self.leave(ui, Then::Open);
                } else {
                    self.save(ui, false);
                }
            }
        }
        if ui.tool(s.next(34), Sign::Undo, "", live(self.b.can_undo())) {
            self.back(true);
        }
        let small = w < HALF;
        if !small && ui.tool(s.next(34), Sign::Redo, "", live(self.b.can_redo())) {
            self.back(false);
        }
        s.line(ui);
        if small {
            if ui.tool(s.next(34), Sign::Sum, "", Tool::Plain) {
                self.sum();
            }
            let label = ui.tr("Format", "التنسيق");
            let r = s.next(ui.text_width(label, Style::Body) + 48);
            if ui.pick(r, label, self.has(Pop::Format)) {
                self.open(Pop::Format, r);
            }
        } else {
            let names = self.formats();
            let label = match self.format() {
                Some(i) => ui.tr(names[i].0, names[i].1),
                None => ui.tr("Custom", "خاص"),
            };
            let r = s.next(120);
            if ui.pick(r, label, self.has(Pop::Formats)) {
                self.open(Pop::Formats, r);
            }
            if w >= WIDE {
                if full {
                    let on = self.format() == Some(2);
                    if word(ui, s.next(42), ui.tr("DA", "د.ج"), Style::Body, on) {
                        let code = if on { "General" } else { &names[2].2 };
                        self.set_format(code);
                    }
                }
                let on = self.format() == Some(3);
                if word(ui, s.next(34), "%", Style::Body, on) {
                    self.set_format(if on { "General" } else { "0.0%" });
                }
                if word(ui, s.next(36), "\u{200e},0+", Style::Body, false) {
                    self.decimals(true);
                }
                if word(ui, s.next(36), "\u{200e},0−", Style::Body, false) {
                    self.decimals(false);
                }
                s.line(ui);
                let sizes = self.sizes();
                let r = s.next(108);
                if ui.pick(r, sizes[self.look().step()], self.has(Pop::Sizes)) {
                    self.open(Pop::Sizes, r);
                }
            } else {
                s.line(ui);
            }
            let bold = self.look().bold;
            if word(ui, s.next(34), "B", Style::Strong, bold) {
                self.restyle(|l| l.bold = !bold);
            }
            if w >= WIDE {
                let r = s.next(34);
                self.ink_tool(ui, r, Pop::Ink);
            }
            let r = s.next(34);
            self.ink_tool(ui, r, Pop::Fill);
            let r = s.next(34);
            let look = |on: bool| if on { Tool::On } else { Tool::Plain };
            if ui.tool(r, Sign::Borders, "", look(self.has(Pop::Borders))) {
                self.open(Pop::Borders, r);
            }
            if w >= WIDE {
                s.line(ui);
            }
            if full {
                let (side, wrap) = (self.look().side, self.look().wrap);
                for (sign, to) in self.sides() {
                    if ui.tool(s.next(34), sign, "", look(side == to)) {
                        self.side(to);
                    }
                }
                self.merge_tool(ui, s.next(34));
                if ui.tool(s.next(34), Sign::Wrap, "", look(wrap)) {
                    self.restyle(|l| l.wrap = !wrap);
                }
            } else {
                let r = s.next(34);
                let side = self.look().side;
                let sign = self.sides().iter().find(|x| x.1 == side).map(|x| x.0);
                let sign = sign.unwrap_or(self.sides()[0].0);
                let on = self.has(Pop::Sides) || side != Side::Usual;
                if ui.tool(r, sign, "", look(on)) {
                    self.open(Pop::Sides, r);
                }
                if w >= WIDE {
                    self.merge_tool(ui, s.next(34));
                }
            }
            s.line(ui);
            if ui.tool(s.next(34), Sign::Sum, "", Tool::Plain) {
                self.sum();
            }
        }
        let r = s.last(34);
        if ui.tool(
            r,
            Sign::More,
            "",
            if self.has(Pop::More) {
                Tool::On
            } else {
                Tool::Plain
            },
        ) {
            self.open(Pop::More, r);
        }
        let on = if self.finder.is_some() {
            Tool::On
        } else {
            Tool::Plain
        };
        if ui.tool(s.last(34), Sign::Find, "", on) {
            if self.finder.is_some() {
                self.finder = None;
            } else if self.finish() {
                self.find(false);
            }
        }
        debug_assert!(s.at <= s.end + 4, "the tools stand on each other at {w}");
        ui.canvas().shade(Rect::new(0, TOOLS - 1, w, 1), t.text, 26);
    }

    fn merge_tool(&mut self, ui: &mut Ui, r: Rect) {
        let is = !self.one(self.v.cur).is_one();
        let look = match (is, self.is_single()) {
            (true, _) => Tool::On,
            (_, true) => Tool::Off,
            _ => Tool::Plain,
        };
        if ui.tool(r, Sign::Merge, "", look) {
            self.merge();
        }
    }

    fn sizes(&self) -> [&'static str; 4] {
        match self.arabic {
            true => ["صغير", "عادي", "كبير", "عنوان"],
            false => ["Small", "Normal", "Large", "Title"],
        }
    }

    /// The ways text stands in a cell, as the page reads.
    fn sides(&self) -> [(Sign, Side); 3] {
        let v = [
            (Sign::Start, Side::Left),
            (Sign::Middle, Side::Middle),
            (Sign::End, Side::Right),
        ];
        if self.arabic { [v[2], v[1], v[0]] } else { v }
    }

    /// The colour of text or of the cell, with what it is now under it.
    fn ink_tool(&mut self, ui: &mut Ui, r: Rect, pop: Pop) {
        let t = *ui.theme();
        let touch = ui.touch(r);
        if self.has(pop) {
            ui.canvas().round_rect(r, t.radius, t.selected, 255);
        } else if touch.hover {
            ui.canvas().round_rect(r, t.radius, t.text, 18);
        }
        let l = self.look();
        let now = if pop == Pop::Ink {
            let up = Rect::new(r.x, r.y - 3, r.w, r.h);
            ui.text_color(up, "A", Style::Strong, Align::Center, t.soft);
            l.color.unwrap_or(t.text)
        } else {
            ui.sign(Sign::Fill, Rect::new(r.x + 7, r.y + 5, 20, 20), t.soft);
            l.fill.unwrap_or(t.raised)
        };
        let bar = Rect::new(r.x + 8, r.y + r.h - 8, r.w - 16, 3);
        ui.canvas().round_rect(bar, 1, now, 255);
        ui.canvas().round_outline(bar.grow(1), 2, t.text, 30);
        if touch.clicked {
            self.open(pop, r);
        }
    }

    /// The box of the cell's name, and the line its text is typed in.
    fn bar(&mut self, ui: &mut Ui) {
        let (w, t, rtl) = (ui.width(), *ui.theme(), self.arabic);
        let place =
            |x: i32, wide: i32| Rect::new(if rtl { w - x - wide } else { x }, TOOLS + 6, wide, 30);
        let box_r = place(12, 92);
        if let Some(mut f) = self.going.take() {
            let typed = ui.field(box_r, &mut f, true, "", None);
            self.going = Some(f);
            if typed.enter.is_some() {
                self.went();
            } else if typed.escape {
                self.going = None;
            }
        } else {
            let touch = ui.touch(box_r);
            ui.canvas().round_rect(box_r, t.radius, t.field, 255);
            ui.canvas()
                .round_outline(box_r, t.radius, t.edge, t.edge_alpha);
            let a = self.v.sel;
            let name = match self.hold {
                // How much is being selected.
                Hold::Cells if !self.is_single() => format!("{} × {}", a.rows(), a.cols()),
                _ => self.name_of(a).unwrap_or_else(|| refs::name(self.v.cur)),
            };
            ui.text(box_r, &name, Style::Body, Align::Center);
            if touch.clicked {
                self.go_to();
            }
        }
        // Beside a name of cells: a button that fixes it with its signs.
        if self.typing.as_ref().is_some_and(|t| t.can_fix(&self.b)) {
            let r = place(107, 28);
            ui.canvas()
                .round_outline(r, t.radius, t.edge, t.edge_alpha.max(60));
            if word(ui, r, "$", Style::Strong, false) {
                self.fix();
            }
        } else {
            ui.text_color(place(112, 18), "fx", Style::Strong, Align::Center, t.muted);
        }
        let r = place(138, w - 150);
        let on = self.typing.is_some();
        ui.canvas().round_rect(r, t.radius, t.field, 255);
        let (edge, alpha) = if on {
            (t.accent, 255)
        } else {
            (t.edge, t.edge_alpha)
        };
        ui.canvas().round_outline(r, t.radius, edge, alpha);
        if on {
            ui.canvas()
                .round_outline(r.grow(-1), t.radius - 1, edge, alpha);
        }
        let inner = Rect::new(r.x + 12, r.y + 4, (r.w - 24).max(1), r.h - 8);
        if let Some(d) = ui.drag(r) {
            if self.typing.is_none() {
                self.going = None;
                self.end_name();
                self.start(None);
                if let Some(t) = &mut self.typing {
                    // The keys go on from where it was clicked.
                    let i = t.text.at(Style::Body, inner, false, d.from.0);
                    t.text.place(i, false);
                }
            } else if let Some(t) = &mut self.typing {
                let i = t.text.at(Style::Body, inner, false, d.to.0);
                match (d.start, d.times) {
                    (true, 2) => t.text.select_word(i),
                    (true, 3) => t.text.select_all(),
                    (true, _) => t.text.place(i, ui.holding().shift),
                    (false, 1) => t.text.place(i, true),
                    _ => {}
                }
                if d.start {
                    t.stay = true;
                    t.typed();
                }
            }
        }
        match &self.typing {
            Some(typing) => {
                let parts = self.parts(typing, &t);
                let ink = ink(
                    &t,
                    true,
                    !typing.text.ltr && sefar_sdk::gui::is_rtl(typing.text.text()),
                );
                ui.canvas()
                    .field_parts(Style::Body, inner, &typing.text, false, ink, &parts);
            }
            None => {
                let mut f = Field::default();
                f.lines = true;
                f.set(&self.b.typed(self.s(), self.v.cur));
                f.ltr = f.text().starts_with('=');
                f.place(0, false);
                let ink = ink(&t, false, !f.ltr && sefar_sdk::gui::is_rtl(f.text()));
                ui.canvas()
                    .field_parts(Style::Body, inner, &f, false, ink, &[]);
            }
        }
        ui.canvas()
            .shade(Rect::new(0, TOOLS + BAR - 1, w, 1), t.text, 26);
    }

    /// The name a file gives exactly these cells.
    fn name_of(&self, a: Area) -> Option<String> {
        let is = |n: &&str| self.b.named_cells(n, self.v.sheet) == Some((self.v.sheet, a));
        let all = self.b.names.iter().take(200).map(|d| d.name.as_str());
        all.filter(|n| !n.starts_with('_')).find(is).map(Into::into)
    }

    /// Where the cells start, under what stands over them.
    fn top(&self, w: i32) -> i32 {
        let told = if self.unseen_told { TOLD } else { 0 };
        TOOLS + BAR + told + self.finder.as_ref().map_or(0, |f| f.rows(w) * FIND)
    }

    // ---- what the file holds and is not shown

    fn told_unseen(&mut self, ui: &mut Ui) {
        if !self.unseen_told {
            return;
        }
        let (w, t, rtl) = (ui.width(), *ui.theme(), self.arabic);
        let y = TOOLS + BAR;
        let place = |x: i32, wide: i32, h: i32| {
            let x = if rtl { w - x - wide } else { x };
            Rect::new(x, y + (TOLD - h) / 2, wide, h)
        };
        ui.canvas()
            .fill(Rect::new(0, y, w, TOLD), blend(t.bg, t.accent, 26));
        ui.canvas()
            .shade(Rect::new(0, y + TOLD - 1, w, 1), t.text, 26);
        ui.sign(Sign::Warn, place(14, 18, 18), t.soft);
        let label = ui.tr("Details", "التفاصيل");
        let wide = ui.text_width(label, Style::Strong) + 28;
        let room = w - 14 - 26 - wide - 54;
        let mut line = self.unseen.line(rtl, false);
        if label_width(Style::Body, &line) > room {
            line = self.unseen.line(rtl, true);
        }
        let align = if rtl { Align::Right } else { Align::Left };
        ui.text_color(place(40, room, 24), &line, Style::Body, align, t.text);
        if ui.button_with(place(w - 46 - wide, wide, 28), label, Style::Strong, false) {
            let most = ((ui.height() - 170) / 22).clamp(3, 20) as usize;
            let title = ui.tr("Kept in the file, not shown", "محفوظة في الملف ولا نعرضها");
            self.asked = Some(Asked::Told(
                title.into(),
                self.unseen.list(&self.b, rtl, most),
            ));
        }
        if ui.tool(place(w - 42, 30, 28), Sign::X, "", Tool::Plain) {
            self.unseen_told = false;
        }
    }

    // ---- finding

    fn find(&mut self, replace: bool) {
        // The words selected are what is looked for next.
        let f = self.finder.get_or_insert_default();
        f.replace |= replace;
        f.on = Some(false);
        f.text.select_all();
        (self.note, self.done) = (None, None);
    }

    fn find_bar(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.finder.take() else {
            return;
        };
        let (w, t, rtl) = (ui.width(), *ui.theme(), self.arabic);
        let y = self.top(w);
        let rows = f.rows(w);
        ui.canvas().fill(Rect::new(0, y, w, rows * FIND), t.card);
        ui.canvas()
            .shade(Rect::new(0, y + rows * FIND - 1, w, 1), t.text, 26);
        let place = |row: i32, x: i32, wide: i32| {
            let x = if rtl { w - x - wide } else { x };
            Rect::new(x, y + row * FIND + 6, wide, 30)
        };
        let live = self.going.is_none() && self.naming.is_none() && self.typing.is_none();
        let on = f.on.filter(|_| live);
        let mut to = None;
        let mut close = false;
        // What the keys did to each of the two.
        let mut out = [Typed::default(); 2];
        if on.is_some() {
            for (k, held) in ui.keys_held() {
                let new = f.on == Some(true);
                match k {
                    Key::Tab if f.replace => f.on = Some(!new),
                    Key::Ctrl('h') => f.replace = true,
                    Key::Ctrl('f') => f.on = Some(false),
                    Key::Down => to = Some(Seek::Next),
                    Key::Up => to = Some(Seek::Before),
                    Key::Ctrl('s') => self.save(ui, held.shift),
                    Key::Ctrl('z') | Key::Ctrl('y') => {
                        self.back(k == Key::Ctrl('z') && !held.shift);
                    }
                    _ => {
                        let field = if new { &mut f.new } else { &mut f.text };
                        ui.field_key(field, k, held, &mut out[usize::from(new)]);
                    }
                }
            }
        }
        let on = f.on.filter(|_| live);
        let more = label_width(Style::Small, ui.tr("Replace", "استبدال")) + 20;
        let wide = (w - 12 - 86 - 2 * 34 - more - 52).min(240);
        let hint = ui.tr("Find", "ابحث عن");
        let typed = ui.field(
            place(0, 12, wide),
            &mut f.text,
            on == Some(false),
            hint,
            Some(Sign::Find),
        );
        if out[0].changed {
            to = Some(Seek::Here);
        }
        if let Some(back) = out[0].enter {
            to = Some(if back { Seek::Before } else { Seek::Next });
        }
        if typed.clicked {
            f.on = Some(false);
        }
        close |= out[0].escape || out[1].escape;
        // How many, and which one it is.
        f.found.start(&self.b, self.v.sheet, f.text.text());
        let start = libsefar::uptime_ms();
        while !f.found.is_done() {
            f.found.go_on(&self.b);
            if libsefar::uptime_ms() - start > 15 {
                ui.wake(1);
                break;
            }
        }
        let n = f.found.cells.len();
        let here = f.found.of(self.v.cur);
        let count = match (f.text.is_empty(), f.found.is_done(), here) {
            (true, ..) => String::new(),
            (_, false, _) => "…".into(),
            _ if n == 0 => ui.tr("None", "لا شيء").into(),
            (_, _, Some(i)) if rtl => format!("{} من {n}", i + 1),
            (_, _, Some(i)) => format!("{} of {n}", i + 1),
            _ => format!("{n}"),
        };
        let mut x = 12 + wide + 6;
        ui.text_color(
            place(0, x, 78),
            &count,
            Style::Small,
            Align::Center,
            t.muted,
        );
        x += 80;
        let some = if f.text.is_empty() {
            Tool::Off
        } else {
            Tool::Plain
        };
        let signs = if rtl {
            [Sign::Next, Sign::Prev]
        } else {
            [Sign::Prev, Sign::Next]
        };
        for (sign, seek) in signs.into_iter().zip([Seek::Before, Seek::Next]) {
            if ui.tool(place(0, x, 32), sign, "", some) {
                to = Some(seek);
            }
            x += 34;
        }
        let label = ui.tr("Replace", "استبدال");
        if word(ui, place(0, x, more), label, Style::Small, f.replace) {
            f.replace = !f.replace;
            f.on = Some(f.replace);
        }
        x += more + 8;
        close |= ui.tool(place(0, w - 44, 32), Sign::X, "", Tool::Plain);
        if f.replace && f.rows(w) == rows {
            let (one, all) = (ui.tr("Replace", "استبدل"), ui.tr("All", "الكل"));
            let size = |s: &str| label_width(Style::Strong, s) + 28;
            let (one_w, all_w) = (size(one), size(all));
            let (row, x) = if rows == 1 { (0, x) } else { (1, 12) };
            let wide = (w - x - one_w - all_w - 28 - if rows == 1 { 44 } else { 0 }).min(240);
            let hint = ui.tr("Replace with", "استبدله بـ");
            let typed = ui.field(
                place(row, x, wide),
                &mut f.new,
                on == Some(true),
                hint,
                None,
            );
            if typed.clicked {
                f.on = Some(true);
            }
            let x = x + wide + 8;
            if ui.button_with(place(row, x, one_w), one, Style::Strong, false)
                || out[1].enter.is_some()
            {
                self.replace(&f, false);
                to = Some(Seek::Next);
            }
            if ui.button_with(place(row, x + one_w + 8, all_w), all, Style::Strong, false) {
                if !f.found.is_done() {
                    while !f.found.is_done() {
                        f.found.go_on(&self.b);
                    }
                }
                self.replace(&f, true);
            }
        }
        if to.is_some() {
            f.seek = to;
            // What was replaced is not there any more.
            f.found.start(&self.b, self.v.sheet, f.text.text());
            ui.wake(1);
        }
        if f.found.is_done()
            && let Some(seek) = f.seek.take()
        {
            self.seek(&mut f, seek);
        }
        if close {
            ui.wake(1);
        } else {
            self.finder = Some(f);
        }
    }

    /// Go to a cell that was found; if there is none more in this sheet, to
    /// the first in the next one that has some.
    fn seek(&mut self, f: &mut Finder, seek: Seek) {
        let (cur, back) = (self.v.cur, seek == Seek::Before);
        let i = match f.found.of(cur).filter(|_| seek == Seek::Here) {
            Some(i) => Some(i),
            None => f.found.after(cur, back),
        };
        if let Some(i) = i {
            return self.v.go(f.found.cells[i]);
        }
        let n = self.b.sheets.len();
        if seek != Seek::Here {
            let s = self.s();
            for k in 1..n {
                let i = if back { s + n - k } else { s + k } % n;
                if self.b.sheets[i].hidden {
                    continue;
                }
                let id = self.b.sheets[i].id;
                let mut found = Found::default();
                found.start(&self.b, id, f.text.text());
                while !found.is_done() {
                    found.go_on(&self.b);
                }
                let first = if back {
                    found.cells.last()
                } else {
                    found.cells.first()
                };
                if let Some(p) = first {
                    self.show(id);
                    self.v.go(*p);
                    f.found = found;
                    return;
                }
            }
        }
        // Round again.
        let first = if back {
            f.found.cells.last()
        } else {
            f.found.cells.first()
        };
        if let Some(p) = first {
            self.v.go(*p);
        }
    }

    fn replace(&mut self, f: &Finder, all: bool) {
        let s = self.s();
        let cells: Vec<At> = if all {
            f.found.cells.clone()
        } else {
            f.found
                .of(self.v.cur)
                .map(|i| f.found.cells[i])
                .into_iter()
                .collect()
        };
        if cells.is_empty() {
            return;
        }
        let text = Text::new(f.text.text());
        let new = self.b.retyped(s, &cells, &text, f.new.text());
        self.b.now = now();
        let done = self.b.enter_all(s, &new);
        if self.say(done) && all {
            let n = new.len();
            self.done = Some(if self.arabic {
                format!("الخلايا التي تغيرت: {n}")
            } else {
                format!("Cells changed: {n}")
            });
        }
    }

    /// The parts of a formula that name cells, each in its colour.
    fn parts(&self, typing: &Typing, t: &sefar_sdk::Theme) -> Vec<(usize, usize, u32)> {
        let named = typing.named(&self.b);
        named
            .iter()
            .map(|n| (n.from, n.to, named_ink(t, n.color)))
            .collect()
    }

    fn draw_over(&mut self, ui: &mut Ui, g: &Grid) {
        let t = *ui.theme();
        let cells = g.cells();
        ui.canvas().clip = cells;
        // What was cut or copied.
        if let Some((sheet, a, _)) = self.b.taken()
            && sheet == self.v.sheet
            && let Some(r) = g.rect(a)
        {
            view::dashes(
                ui.canvas(),
                Rect::new(r.x - 1, r.y - 1, r.w + 1, r.h + 1),
                t.accent,
            );
        }
        if let Some(typing) = &self.typing {
            let own = self.b.place(typing.sheet);
            let mut seen = Vec::new();
            for n in typing.named(&self.b) {
                if n.sheet.or(own) != Some(g.s) || seen.contains(&n.color) {
                    continue;
                }
                seen.push(n.color);
                if let Some(r) = g.rect(n.area) {
                    let ink = named_ink(&t, n.color);
                    ui.canvas().shade(r, ink, 20);
                    view::dashes(
                        ui.canvas(),
                        Rect::new(r.x - 1, r.y - 1, r.w + 1, r.h + 1),
                        ink,
                    );
                }
            }
        } else if let Some(r) = g.rect(self.v.sel) {
            if !self.is_single() {
                // All but the cell typed into.
                let one = g
                    .rect(self.one(self.v.cur))
                    .unwrap_or(Rect::new(r.x, r.y, 0, 0));
                let one = one.intersect(&r);
                let c = ui.canvas();
                for part in [
                    Rect::new(r.x, r.y, r.w, one.y - r.y),
                    Rect::new(r.x, one.y + one.h, r.w, r.y + r.h - one.y - one.h),
                    Rect::new(r.x, one.y, one.x - r.x, one.h),
                    Rect::new(one.x + one.w, one.y, r.x + r.w - one.x - one.w, one.h),
                ] {
                    c.shade(part, t.accent, 34);
                }
            }
            view::frame(
                ui.canvas(),
                Rect::new(r.x - 1, r.y - 1, r.w + 1, r.h + 1),
                t.accent,
                2,
            );
            if let Some(h) = self.handle(g) {
                ui.canvas().fill(h, t.bg);
                ui.canvas().fill(h.grow(-1), t.accent);
            }
        }
        match self.hold {
            Hold::Fill(from, to) if from != to => {
                if let Some(r) = g.rect(to) {
                    view::dashes(
                        ui.canvas(),
                        Rect::new(r.x - 1, r.y - 1, r.w + 1, r.h + 1),
                        t.accent,
                    );
                }
            }
            Hold::Size(down, i, _, size) => {
                // Where its edge would be.
                ui.canvas().clip = g.r;
                let v = if down { &g.rows } else { &g.cols };
                if let Some(l) = v.iter().find(|l| l.i == i) {
                    let x = l.at + size;
                    let line = match (down, g.rtl) {
                        (true, _) => Rect::new(g.r.x, cells.y + x - 1, g.r.w, 2),
                        (_, true) => Rect::new(cells.x + cells.w - x, g.r.y, 2, g.r.h),
                        _ => Rect::new(cells.x + x - 1, g.r.y, 2, g.r.h),
                    };
                    ui.canvas().fill(line, t.accent);
                }
            }
            _ => {}
        }
        self.cell_text = Rect::new(0, 0, 0, 0);
        let here = self.typing.as_ref().filter(|x| x.sheet == self.v.sheet);
        if let Some(typing) = here
            && let Some(r) = g.rect(self.one(typing.at))
        {
            // As wide as the text needs, to the end of the window.
            let need = label_width(Style::Body, typing.text.text()) + 24;
            let room = if g.rtl {
                r.x + r.w - cells.x
            } else {
                cells.x + cells.w - r.x
            };
            let wide = need.clamp(r.w + 1, room.max(r.w + 1));
            let x = if g.rtl { r.x + r.w - wide } else { r.x - 1 };
            let e = Rect::new(x, r.y - 1, wide, r.h.min(cells.h) + 1);
            let c = ui.canvas();
            c.fill(e, t.bg);
            view::frame(c, e, t.accent, 2);
            let inner = Rect::new(e.x + 7, e.y + (e.h - 21) / 2, e.w - 14, 21);
            let mut f = typing.text.clone();
            f.ltr = typing.text.ltr;
            let right = !f.ltr && g.rtl;
            let parts = self.parts(typing, &t);
            c.field_parts(Style::Body, inner, &f, false, ink(&t, true, right), &parts);
            (self.in_cell, self.cell_text) = (f, inner);
        }
        ui.canvas().reset_clip();
    }

    fn scroll_bars(&mut self, ui: &mut Ui, g: &Grid) {
        let used = self.b.sheets[g.s].used().map_or(at(0, 0), |a| a.last());
        let c = g.cells();
        // A little more than what is filled, and always more than is seen.
        let all = |last: u32, first: u32, page: usize, most: u32| {
            let end = u64::from(first) + page as u64;
            i64::from((u64::from(last) + 10).max(end + 5).min(u64::from(most)) as u32)
        };
        let page = g.whole(true);
        let mut top = i64::from(self.v.top);
        let r = Rect::new(
            if g.rtl { c.x + 3 } else { c.x + c.w - 10 },
            c.y + 4,
            7,
            c.h - 20,
        );
        let total = (all(used.row, self.v.top, page, ROWS), page as i64);
        if self.down_bar.draw(ui, r, total, &mut top, false) {
            self.v.top = top as u32;
        }
        let page = g.whole(false);
        let mut left = i64::from(self.v.left);
        let wide = c.w - 20;
        let r = Rect::new(
            if g.rtl { c.x + 16 } else { c.x + 4 },
            c.y + c.h - 10,
            wide,
            7,
        );
        let total = (all(used.col, self.v.left, page, COLS), page as i64);
        if self.across_bar.draw(ui, r, total, &mut left, g.rtl) {
            self.v.left = left as u32;
        }
    }

    fn stats(&mut self) -> Stats {
        let key = (self.b.changes, self.v.sheet, self.v.sel);
        if let Some((c, s, a, stats)) = self.stats
            && (c, s, a) == key
        {
            return stats;
        }
        let mut out = Stats::default();
        self.b.sheets[self.s()].each(self.v.sel, |_, c| {
            out.filled += u64::from(c.value != Value::Empty);
            if let Value::Num(v) = c.value {
                if out.numbers == 0 {
                    out.look = c.look;
                }
                out.numbers += 1;
                out.sum = num::add(out.sum, v);
            }
        });
        self.stats = Some((key.0, key.1, key.2, out));
        out
    }

    fn foot(&mut self, ui: &mut Ui) {
        let (w, h, t) = (ui.width(), ui.height(), *ui.theme());
        let y = h - FOOT;
        ui.canvas().fill(Rect::new(0, y, w, FOOT), t.bg);
        ui.canvas().shade(Rect::new(0, y, w, 1), t.text, 26);
        let rtl = self.arabic;
        let place =
            |x: i32, wide: i32| Rect::new(if rtl { w - x - wide } else { x }, y + 5, wide, 28);
        // What is said at the end: a note, help, or the sum.
        let (text, ink): (Vec<String>, u32) = if let Some(n) = &self.note {
            (vec![n.clone()], t.danger)
        } else if let Some(n) = self.done.as_ref().filter(|_| self.typing.is_none()) {
            (vec![n.clone()], t.soft)
        } else if let Some(typing) = &self.typing {
            let help = typing.inside(&self.b).map(|f| help(f, self.b.french, rtl));
            let usual = ui.tr(
                "Enter to finish, Esc to cancel",
                "اضغط Enter للإدخال أو Esc للإلغاء",
            );
            (vec![help.unwrap_or_else(|| usual.into())], t.muted)
        } else if self.sent.is_some() {
            (vec![ui.tr("Saving…", "يحفظ…").into()], t.muted)
        } else {
            (self.told_sums(w), t.soft)
        };
        let small = w < 560;
        let most = if small { w - 180 } else { w * 6 / 10 };
        let mut end = 14;
        for s in text.iter().rev() {
            let wide = label_width(Style::Small, s).min(most);
            if end + wide > most + 14 {
                break;
            }
            let align = if rtl { Align::Left } else { Align::Right };
            ui.text_color(place(w - end - wide, wide), s, Style::Small, align, ink);
            end += wide + 18;
        }
        let room = w - end - 10;
        if small {
            let name = self.b.sheets[self.s()].name.clone();
            if let Some((id, mut f)) = self.naming.take() {
                self.name_field(ui, place(8, room.min(160)), id, &mut f);
                return;
            }
            let wide = (label_width(Style::Strong, &name) + 50).clamp(70, room.max(70));
            let r = place(8, wide);
            if ui.pick(r, &name, self.has(Pop::Sheets)) {
                self.open(Pop::Sheets, r);
            }
            if ui.right_click(r).is_some() {
                self.sheet_menu(ui);
            }
            return;
        }
        // The sheets, from the first; from the one shown if it is far.
        let seen: Vec<usize> = (0..self.b.sheets.len())
            .filter(|i| !self.b.sheets[*i].hidden)
            .collect();
        let wide =
            |i: &usize| (label_width(Style::Strong, &self.b.sheets[*i].name) + 26).clamp(44, 200);
        let shown = self.s();
        let mut from = 0;
        let left = room - 80;
        loop {
            let upto = seen.iter().position(|i| *i == shown).unwrap_or(0);
            let need: i32 = seen[from..=upto.max(from)]
                .iter()
                .map(|i| wide(i) + 4)
                .sum();
            if need <= left || from >= upto {
                break;
            }
            from += 1;
        }
        let mut x = 10;
        let mut all = from == 0;
        let widths: Vec<i32> = seen.iter().map(wide).collect();
        for (k, i) in seen.iter().enumerate().skip(from) {
            if x + widths[k] > left && *i != shown {
                all = false;
                break;
            }
            let r = place(x, widths[k]);
            let id = self.b.sheets[*i].id;
            x += widths[k] + 4;
            if self.naming.as_ref().is_some_and(|n| n.0 == id) {
                if let Some((id, mut f)) = self.naming.take() {
                    self.name_field(ui, r, id, &mut f);
                }
                continue;
            }
            let name = self.b.sheets[*i].name.clone();
            if ui.right_click(r).is_some() && self.finish() {
                self.show(id);
                self.sheet_menu(ui);
            }
            if ui.tab(r, &name, *i == shown) {
                if *i == shown && self.typing.is_none() {
                    self.act(ui, Act::Rename);
                } else if self.typing.as_ref().is_some_and(Typing::can_point) || self.finish() {
                    // A formula may name cells of another sheet.
                    self.show(id);
                }
            }
            if let Some(c) = self.b.sheets[*i].color {
                let line = Rect::new(r.x + 8, r.y + r.h - 3, r.w - 16, 3);
                ui.canvas().round_rect(line, 1, c, 255);
            }
        }
        if !all {
            let r = place(x, 28);
            x += 32;
            if ui.tool(r, Sign::Chevron, "", Tool::Plain) {
                self.open(Pop::Sheets, r);
            }
        }
        if ui.tool(place(x, 28), Sign::Plus, "", Tool::Plain) {
            self.add_sheet();
        }
    }

    fn name_field(&mut self, ui: &mut Ui, r: Rect, id: u16, f: &mut Field) {
        let typed = ui.field(r, f, true, "", None);
        if typed.escape {
            return;
        }
        self.naming = Some((id, f.clone()));
        if typed.enter.is_some() {
            self.end_name();
        }
    }

    fn sheet_menu(&mut self, ui: &Ui) {
        self.acts = vec![
            Act::Rename,
            Act::CopySheet,
            Act::Before,
            Act::After,
            Act::HideSheet,
            Act::ShowSheets,
            Act::DeleteSheet,
        ];
        let (x, y) = ui.mouse().unwrap_or((0, ui.height()));
        self.menu.open(x, y.min(ui.height() - FOOT));
    }

    /// The sum of the selection, its average and how many cells are filled.
    fn told_sums(&mut self, w: i32) -> Vec<String> {
        let s = self.stats();
        if s.filled < 2 {
            return Vec::new();
        }
        let id = self.b.looks.get(s.look).format;
        let f = self.b.looks.format(id);
        let id = if f.is_text() || f.has_day() { 0 } else { id };
        let show = |v: f64| {
            self.b
                .show(Value::Num(v), id)
                .map(|s| s.text)
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        if s.numbers > 0 {
            let sum = show(s.sum);
            out.push(if self.arabic {
                format!("المجموع: {sum}")
            } else {
                format!("Sum: {sum}")
            });
            if w >= 800 {
                let mean = show(s.sum / s.numbers as f64);
                out.push(if self.arabic {
                    format!("المتوسط: {mean}")
                } else {
                    format!("Average: {mean}")
                });
            }
        }
        if w >= 560 || s.numbers == 0 {
            let n = s.filled;
            out.push(if self.arabic {
                format!("العدد: {n}")
            } else {
                format!("Count: {n}")
            });
        }
        out
    }

    /// The names of functions that start as what is typed does. Its place,
    /// and whether one was clicked.
    fn guesses(&mut self, ui: &mut Ui, draw: bool) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        let Some((_, v)) = typing.guesses(&self.b) else {
            return;
        };
        let n = v.len().min(guesses_shown(ui));
        let t = *ui.theme();
        let (w, h) = (330.min(ui.width() - 16), n as i32 * 36 + 12);
        let e = if self.cell_text.w > 0 {
            self.cell_text.grow(3)
        } else {
            Rect::new(140, TOOLS, 200, BAR)
        };
        let x = if self.arabic { e.x + e.w - w } else { e.x };
        let below = e.y + e.h + 6;
        let y = if below + h <= ui.height() - FOOT {
            below
        } else {
            (e.y - h - 6).max(4)
        };
        let r = Rect::new(x.clamp(8, (ui.width() - w - 8).max(8)), y, w, h);
        let row = |i: usize| Rect::new(r.x + 6, r.y + 6 + i as i32 * 36, r.w - 12, 36);
        if !draw {
            let chosen = (0..n).find(|i| ui.touch(row(*i)).clicked);
            if let Some(i) = chosen {
                typing.complete(&self.b, v[i]);
            } else if ui.drag(r).is_some() {
                // Pressed on it: not on the cells under it.
            }
            return;
        }
        ui.card(r);
        let on = typing.on.min(n - 1);
        for (i, f) in v.iter().take(n).enumerate() {
            let r = row(i);
            let over = ui.mouse().is_some_and(|p| r.contains(p.0, p.1));
            if i == on {
                ui.canvas().round_rect(r, 9, t.accent, 255);
            } else if over {
                ui.canvas().round_rect(r, 9, t.text, 18);
            }
            let (ink, soft) = if i == on {
                (t.on_accent, t.on_accent)
            } else {
                (t.text, t.muted)
            };
            let name = if self.b.french { f.fr } else { f.en };
            let wide = ui.text_width(name, Style::Strong);
            let what = if self.arabic { f.what.1 } else { f.what.0 };
            let side = |x: i32, w: i32| {
                let x = if self.arabic { r.w - x - w } else { x };
                Rect::new(r.x + x, r.y, w, r.h)
            };
            let align = if self.arabic {
                Align::Right
            } else {
                Align::Left
            };
            ui.text_color(side(11, wide + 2), name, Style::Strong, align, ink);
            ui.text_color(
                side(wide + 22, r.w - wide - 32),
                what,
                Style::Small,
                align,
                soft,
            );
        }
    }

    // ---- what opens over the window

    fn popover(&mut self, ui: &mut Ui) {
        let Some(pop) = self.pop else { return };
        match pop {
            Pop::Formats => {
                let (names, now) = (self.formats(), self.format());
                let shown = self.examples();
                let items: Vec<Item> = names
                    .iter()
                    .zip(&shown)
                    .map(|(n, s)| Item {
                        sign: None,
                        text: ui.tr(n.0, n.1),
                        keys: s,
                        enabled: true,
                    })
                    .collect();
                if let Some(i) = self.card.list(ui, 264, &items, now) {
                    self.set_format(&names[i].2);
                }
            }
            Pop::Sizes => {
                let names = self.sizes();
                let items = names.map(|n| Item {
                    sign: None,
                    text: n,
                    keys: "",
                    enabled: true,
                });
                let now = self.look().step();
                if let Some(i) = self.card.list(ui, 180, &items, Some(now)) {
                    let size = if i == 1 { 0 } else { SIZES[i] };
                    self.restyle(|l| l.size = size);
                }
            }
            Pop::Ink | Pop::Fill => {
                let ink = pop == Pop::Ink;
                let Some(r) = self.card.card(ui, 264, 210) else {
                    return;
                };
                let l = self.look();
                let now = if ink { l.color } else { l.fill };
                let none = Item {
                    sign: None,
                    text: if ink {
                        ui.tr("Usual colour", "اللون المعتاد")
                    } else {
                        ui.tr("No colour", "بلا لون")
                    },
                    keys: "",
                    enabled: true,
                };
                let row = Rect::new(r.x + 6, r.y + 6, r.w - 12, 36);
                let mut chosen = ui.row(row, &none, now.is_none(), false).then_some(None);
                let area = Rect::new(r.x + 12, r.y + 48, r.w - 24, 150);
                if let Some(c) = ui.colors(area, 8, &COLORS, now) {
                    chosen = Some(Some(c));
                }
                if let Some(c) = chosen {
                    self.card.close();
                    self.restyle(|l| *(if ink { &mut l.color } else { &mut l.fill }) = c);
                }
            }
            Pop::Borders => {
                let names = [
                    (Sign::Borders, "Every line", "كل الخطوط"),
                    (Sign::Max, "Around", "إطار خارجي"),
                    (Sign::Minus, "Line below", "خط أسفلها"),
                    (Sign::Sum, "Line above, for a total", "خط أعلاها للمجموع"),
                    (Sign::X, "No lines", "بلا خطوط"),
                ];
                let items = names.map(|n| Item::new(n.0, ui.tr(n.1, n.2), ""));
                if let Some(i) = self.card.list(ui, 240, &items, None)
                    && self.finish()
                {
                    let (s, a) = (self.s(), self.v.sel);
                    let e = |line| Edge { line, color: None };
                    let done = match i {
                        0 => self.b.borders(s, a, true, Some(e(Stroke::Thin))),
                        1 => self.b.borders(s, a, false, Some(e(Stroke::Medium))),
                        2 => {
                            let last = Area { r0: a.r1, ..a };
                            self.b.restyle(s, last, |l| l.edges[3] = e(Stroke::Thin))
                        }
                        3 => {
                            let first = Area { r1: a.r0, ..a };
                            self.b.restyle(s, first, |l| l.edges[2] = e(Stroke::Medium))
                        }
                        _ => self.b.borders(s, a, true, None),
                    };
                    self.say(done);
                }
            }
            Pop::Sides => {
                let sides = self.sides();
                let name = |s: Side| match s {
                    Side::Left => ui.tr("Left", "يسار"),
                    Side::Right => ui.tr("Right", "يمين"),
                    _ => ui.tr("Middle", "وسط"),
                };
                let items = [
                    Item::new(sides[0].0, name(sides[0].1), ""),
                    Item::new(sides[1].0, name(sides[1].1), ""),
                    Item::new(sides[2].0, name(sides[2].1), ""),
                    Item::new(Sign::Wrap, ui.tr("Several lines", "عدة أسطر"), ""),
                    self.item(Act::Merge, false),
                ];
                let (now, wrap) = (self.look().side, self.look().wrap);
                let on = sides.iter().position(|s| s.1 == now);
                match self.card.list(ui, 220, &items, on) {
                    Some(i) if i < 3 => self.side(sides[i].1),
                    Some(3) => self.restyle(|l| l.wrap = !wrap),
                    Some(_) => self.merge(),
                    None => {}
                }
            }
            Pop::More => {
                let mut acts = vec![
                    Act::New,
                    Act::SaveAs,
                    Act::SaveText,
                    Act::Direction,
                    Act::Lines,
                    Act::Freeze,
                    Act::French,
                ];
                if ui.width() < HALF {
                    acts.insert(0, Act::Redo);
                }
                let paste = ui.can_paste();
                let mut items: Vec<Item> = acts.iter().map(|a| self.item(*a, paste)).collect();
                let sheet = &self.b.sheets[self.s()];
                for (i, a) in items.iter_mut().zip(&acts) {
                    let on = match a {
                        Act::Direction => sheet.rtl,
                        Act::Lines => sheet.grid,
                        Act::French => self.french,
                        _ => false,
                    };
                    if on {
                        i.sign = Some(Sign::Ok);
                    }
                }
                if let Some(i) = self.card.list(ui, 270, &items, None) {
                    self.act(ui, acts[i]);
                }
            }
            Pop::Sheets => {
                let seen: Vec<usize> = (0..self.b.sheets.len())
                    .filter(|i| !self.b.sheets[*i].hidden)
                    .collect();
                let names: Vec<String> = seen
                    .iter()
                    .map(|i| self.b.sheets[*i].name.clone())
                    .collect();
                let mut items: Vec<Item> = names
                    .iter()
                    .map(|n| Item {
                        sign: None,
                        text: n,
                        keys: "",
                        enabled: true,
                    })
                    .collect();
                items.push(Item::new(Sign::Plus, ui.tr("New sheet", "ورقة جديدة"), ""));
                items.push(Item::new(
                    Sign::Doc,
                    ui.tr("Rename this one", "تغيير اسم هذه"),
                    "",
                ));
                let now = seen.iter().position(|i| *i == self.s());
                if let Some(i) = self.card.list(ui, 230, &items, now) {
                    if i < seen.len() {
                        if self.typing.as_ref().is_some_and(Typing::can_point) || self.finish() {
                            self.show(self.b.sheets[seen[i]].id);
                        }
                    } else if i == seen.len() {
                        self.add_sheet();
                    } else {
                        self.act(ui, Act::Rename);
                    }
                }
            }
            Pop::Format => {
                let Some(r) = self.card.card(ui, 250, 56 + 7 * 30) else {
                    return;
                };
                let bold = self.look().bold;
                let mut to = None;
                for (i, x) in [
                    None,
                    Some(Pop::Ink),
                    Some(Pop::Fill),
                    Some(Pop::Borders),
                    Some(Pop::Sides),
                    Some(Pop::Sizes),
                ]
                .into_iter()
                .enumerate()
                {
                    let x0 = 8 + i as i32 * 39;
                    let b = Rect::new(
                        if self.arabic {
                            r.x + r.w - x0 - 34
                        } else {
                            r.x + x0
                        },
                        r.y + 6,
                        34,
                        36,
                    );
                    let clicked = match x {
                        None => {
                            if word(ui, b, "B", Style::Strong, bold) {
                                self.restyle(|l| l.bold = !bold);
                            }
                            false
                        }
                        Some(p @ (Pop::Ink | Pop::Fill)) => {
                            self.ink_tool(ui, b, p);
                            false
                        }
                        Some(Pop::Borders) => ui.tool(b, Sign::Borders, "", Tool::Plain),
                        Some(Pop::Sides) => ui.tool(b, self.sides()[0].0, "", Tool::Plain),
                        _ => word(ui, b, ui.tr("Aa", "أب"), Style::Body, false),
                    };
                    if clicked {
                        to = x;
                    }
                }
                if let Some(p) = to {
                    self.open(p, Rect::new(r.x, r.y - 5, r.w, 0));
                    return;
                }
                let (names, now, shown) = (self.formats(), self.format(), self.examples());
                for (i, (n, s)) in names.iter().zip(&shown).enumerate() {
                    let row = Rect::new(r.x + 6, r.y + 48 + i as i32 * 30, r.w - 12, 30);
                    let item = Item {
                        sign: None,
                        text: ui.tr(n.0, n.1),
                        keys: s,
                        enabled: true,
                    };
                    if ui.row(row, &item, now == Some(i), false) {
                        self.card.close();
                        self.set_format(&n.2);
                    }
                }
            }
        }
    }

    /// An example of each of `formats`: of the cell's own number, if it has
    /// one.
    fn examples(&self) -> [String; 7] {
        let own = |i: usize| match self.b.sheets[self.s()].value(self.v.cur) {
            Value::Num(v) if i < 3 && v.abs() < 1e9 || i == 3 && v.abs() < 10.0 => Some(v),
            _ => None,
        };
        let usual = [1234.5, 1234.5, 1234.5, 0.125, 46_383.0, 0.6076, 42.0];
        let formats = self.formats();
        core::array::from_fn(|i| {
            let v = own(i).unwrap_or(usual[i]);
            let f = format::Format::new(&formats[i].2);
            let shown = f.number(v, self.b.local).map(|s| s.text);
            shown.unwrap_or_default()
        })
    }

    fn question(&mut self, ui: &mut Ui) {
        let Some(asked) = &self.asked else { return };
        let cancel = ui.tr("Cancel", "إلغاء");
        let (title, text, buttons): (String, String, Vec<&str>) = match asked {
            Asked::Leave(_) => {
                let name = match self.stem() {
                    "" => ui.tr("This table", "هذا الجدول"),
                    n => n,
                };
                (
                    ui.tr("Save the changes?", "حفظ التغييرات؟").into(),
                    if self.arabic {
                        format!("في \"{name}\" تغييرات لم تُحفظ. ستضيع إن لم تحفظها.")
                    } else {
                        format!("\"{name}\" has changes that are not saved. They are lost if you do not save them.")
                    },
                    vec![ui.tr("Save", "حفظ"), ui.tr("Do not save", "عدم الحفظ"), cancel],
                )
            }
            Asked::Found(time, _) => {
                // The hour is enough for today's.
                let time = time.split(' ').next_back().unwrap_or(time);
                (
                    ui.tr("Unsaved work was found", "وجدنا عملا لم يُحفظ").into(),
                    if self.arabic {
                        format!("توقف التطبيق قبل الحفظ. آخر نسخة احتياطية من الساعة {time}. إن لم تسترجعها الآن فهي تبقى.")
                    } else {
                        format!("The app stopped before you saved. The last safety copy is from {time}. It is kept if you do not take it now.")
                    },
                    vec![
                        ui.tr("Recover", "استرجع"),
                        if self.name.is_empty() {
                            ui.tr("Not now", "ليس الآن")
                        } else {
                            ui.tr("Open the saved file", "افتح الملف المحفوظ")
                        },
                    ],
                )
            }
            Asked::Text => (
                ui.tr("A text file keeps values only", "الملف النصي يحفظ القيم فقط").into(),
                ui.tr(
                    "Formulas, colours and other sheets are lost in a CSV file. An .xlsx file keeps them all.",
                    "تضيع المعادلات والألوان والأوراق الأخرى في ملف CSV. أما ملف xlsx. فيحفظها كلها.",
                )
                .into(),
                vec![ui.tr("Save as .xlsx", "حفظ بصيغة xlsx."), ui.tr("Values only", "القيم فقط"), cancel],
            ),
            Asked::Delete(s) => {
                let name = &self.b.sheets[*s].name;
                (
                    ui.tr("Delete this sheet?", "حذف هذه الورقة؟").into(),
                    if self.arabic {
                        format!("ستُحذف \"{name}\" وما فيها. يمكنك التراجع قبل إغلاق الملف.")
                    } else {
                        format!("\"{name}\" and what is in it go. You can undo this until you close the file.")
                    },
                    vec![ui.tr("Delete", "حذف"), cancel],
                )
            }
            Asked::Told(title, text) => (title.clone(), text.clone(), vec![ui.tr("OK", "حسنا")]),
        };
        let q = Question {
            title: &title,
            text: &text,
            buttons: &buttons,
        };
        let Some(i) = ui.question(&q) else { return };
        match (self.asked.take(), i) {
            (Some(Asked::Leave(then)), 0) => {
                self.after = Some(then);
                self.save(ui, false);
            }
            (Some(Asked::Leave(then)), 1) => self.go(ui, then),
            (Some(Asked::Found(_, d)), 0) => match xlsx::read(&d, self.tongue(), now()) {
                Ok(b) => {
                    self.take_book(b);
                    // It is not in the file yet, and stays kept.
                    self.saved = u64::MAX;
                }
                Err(_) => {
                    self.note = Some(
                        self.tr("The safety copy is damaged", "النسخة الاحتياطية تالفة")
                            .into(),
                    );
                }
            },
            (Some(Asked::Found(..)), _) => (self.kept, self.left) = (false, true),
            (Some(Asked::Text), 0) => self.save(ui, true),
            (Some(Asked::Text), 1) => {
                self.text_is_fine = true;
                self.save(ui, false);
            }
            (Some(Asked::Delete(s)), 0) => {
                let done = self.b.remove_sheet(s);
                self.say(done);
            }
            _ => {}
        }
        if self.sent.is_none() {
            self.after = None;
        }
    }

    /// Keep what is not saved in safety, now and then.
    fn keep(&mut self, ui: &mut Ui) {
        if !self.is_changed() && self.asked.is_none() {
            return self.forget_draft(ui);
        }
        if self.b.changes == self.drafted || self.sent.is_some() || self.asked.is_some() {
            return;
        }
        let now = libsefar::uptime_ms();
        if self.draft_at == 0 {
            self.draft_at = now;
        }
        let due = self.draft_at + self.draft_every.max(DRAFTS);
        if now < due {
            ui.wake(due - now);
            return;
        }
        let d = xlsx::write(&self.b);
        self.draft_at = libsefar::uptime_ms();
        // Not more than a fiftieth of the time goes to it.
        self.draft_every = (self.draft_at - now) * 50;
        self.drafted = self.b.changes;
        if d.len() <= MOST_SAVED {
            self.kept = true;
            ui.ask(Ask::Draft(Some(d)));
        }
    }

    /// The sheet shown may be gone, or hidden.
    fn settle(&mut self) {
        let is = self.b.place(self.v.sheet);
        if let Some(s) = is.filter(|s| !self.b.sheets[*s].hidden) {
            self.b.active = s;
            return;
        }
        let near = is.unwrap_or(self.b.active);
        let seen = |i: &usize| self.b.sheets.get(*i).is_some_and(|s| !s.hidden);
        let next = (0..=near)
            .rev()
            .find(seen)
            .or((0..self.b.sheets.len()).find(seen));
        let id = self.b.sheets[next.unwrap_or(0)].id;
        self.show(id);
        self.b.active = next.unwrap_or(0);
    }
}

impl Finder {
    /// So many rows does it take.
    fn rows(&self, w: i32) -> i32 {
        if self.replace && w < 860 { 2 } else { 1 }
    }
}

/// How a name of cells is drawn: four colours, in turn.
fn named_ink(t: &sefar_sdk::Theme, i: usize) -> u32 {
    let light = t.bg & 0xff > 127;
    let v = if light {
        [0x1f5fc0, 0xa65300, 0x7a35b8, 0x14704f]
    } else {
        [0x6db1ff, 0xffb454, 0xd59bff, 0x7de5c4]
    };
    v[i % v.len()]
}

fn ink(t: &sefar_sdk::Theme, on: bool, right: bool) -> FieldInk {
    FieldInk {
        text: t.text,
        selected: blend(t.field, t.accent, 107),
        caret: on.then_some(t.accent),
        right,
    }
}

fn guesses_shown(ui: &Ui) -> usize {
    if ui.height() < 420 { 3 } else { 5 }
}

/// `SUMIF: cells; condition; numbers`.
fn help(f: &Func, french: bool, arabic: bool) -> String {
    let name = if french { f.fr } else { f.en };
    let (args, what) = if arabic {
        (f.args.1, f.what.1)
    } else {
        (f.args.0, f.what.0)
    };
    let sep = if arabic { "؛ " } else { "; " };
    let args = args.replace(';', sep);
    if args.is_empty() {
        format!("{name}: {what}")
    } else {
        format!("{name}: {args} — {what}")
    }
}

/// A file of rows of text, by its name.
fn is_text(name: &str) -> bool {
    let end = name.rsplit_once('.').map_or("", |n| n.1);
    ["csv", "txt", "tsv"]
        .iter()
        .any(|e| end.eq_ignore_ascii_case(e))
}

impl App for Window {
    fn min_size(&self) -> Option<(i32, i32)> {
        Some(LEAST)
    }

    fn draw(&mut self, ui: &mut Ui) {
        if !self.ready {
            (self.ready, self.arabic) = (true, ui.arabic());
            let b = self.blank();
            self.take_book(b);
        }
        if let Some(d) = self.inbox.take() {
            self.load(ui, d);
        }
        ui.clear();
        self.settle();
        // What is in front takes the mouse and the keys first.
        let paste = ui.can_paste();
        let items: Vec<Item> = self.acts.iter().map(|a| self.item(*a, paste)).collect();
        if self.asked.is_none()
            && let Some(i) = self.menu.take(ui, &items)
        {
            self.act(ui, self.acts[i]);
            self.settle();
        }
        ui.hold(self.asked.is_some() || self.menu.is_open() || self.card.is_open());
        self.guesses(ui, false);
        self.tools(ui);
        self.bar(ui);
        self.told_unseen(ui);
        self.find_bar(ui);
        self.join();
        let (w, h) = (ui.width(), ui.height());
        let top = self.top(w);
        let r = Rect::new(0, top, w, (h - top - FOOT).max(0));
        let g = Grid::new(&self.b, &mut self.v, &mut self.heights, r);
        let finding = self.finder.as_ref().is_some_and(|f| f.on.is_some());
        if self.going.is_none() && self.naming.is_none() && !finding {
            for (k, held) in ui.keys_held() {
                self.key(ui, &g, k, held);
                self.join();
                if self.typing.is_none() {
                    self.settle();
                }
            }
        }
        self.mouse(ui, &g);
        self.join();
        // As it is after them.
        let g = Grid::new(&self.b, &mut self.v, &mut self.heights, r);
        let skip = self
            .typing
            .as_ref()
            .filter(|t| t.sheet == self.v.sheet)
            .map(|t| t.at);
        let found = self.finder.as_ref().map_or(&[][..], |f| &f.found.cells);
        view::draw(ui, &self.b, &g, skip, found);
        self.draw_over(ui, &g);
        view::draw_heads(ui, &g, self.v.sel);
        view::draw_held(ui, &g);
        if let Hold::Size(..) = self.hold {
            self.draw_over(ui, &g);
        }
        self.scroll_bars(ui, &g);
        self.foot(ui);
        self.guesses(ui, true);
        ui.hold(false);
        self.popover(ui);
        self.menu.draw(ui, &items);
        self.question(ui);
        // Once saved, what was waiting for it.
        if self.sent.is_none()
            && self.asked.is_none()
            && let Some(then) = self.after.take()
            && !self.is_changed()
        {
            self.go(ui, then);
        }
        let changed = self.is_changed();
        if changed != self.told {
            self.told = changed;
            ui.ask(Ask::Changed(changed));
        }
        self.keep(ui);
    }

    fn pasted(&mut self, text: &str) {
        let values = core::mem::take(&mut self.paste_values);
        if let Some(f) = &mut self.going {
            f.insert(text);
        } else if let Some((_, f)) = &mut self.naming {
            f.insert(text);
        } else if let Some(f) = self.finder.as_mut().filter(|f| f.on.is_some()) {
            let new = f.on == Some(true);
            (if new { &mut f.new } else { &mut f.text }).insert(text);
            if !new {
                f.seek = Some(Seek::Here);
            }
        } else if let Some(t) = &mut self.typing {
            t.text.insert(text.trim_end_matches('\n'));
            t.typed();
        } else {
            self.b.now = now();
            match self.b.paste(self.s(), self.v.sel, text, values) {
                Ok(a) => {
                    self.v.select(a);
                    self.note = None;
                }
                Err(e) => self.note = Some(self.why(&e)),
            }
        }
    }

    fn given(&mut self, g: Given) {
        match g {
            Given::Document(d) => self.inbox = Some(d),
            Given::Saved(how, name) => {
                let copy = core::mem::take(&mut self.exporting);
                let state = self.sent.take();
                match how {
                    Saved::Done if copy => {}
                    Saved::Done => {
                        if let Some(s) = state {
                            self.saved = s;
                        }
                        self.kept |= core::mem::take(&mut self.left);
                        (self.csv, self.name) = (is_text(&name), name);
                        self.read_only = false;
                        self.note = None;
                    }
                    Saved::Failed => {
                        self.after = None;
                        self.note = Some(self.tr("It could not be saved", "تعذر الحفظ").into());
                    }
                    Saved::Cancelled => self.after = None,
                }
            }
            Given::Peek(..) => {}
        }
    }

    fn draft(&mut self, time: String, data: Vec<u8>) {
        self.kept = true;
        self.asked = Some(Asked::Found(time, data));
    }

    fn close(&mut self) -> bool {
        if !self.finish() || !self.is_changed() {
            return self.typing.is_none();
        }
        self.asked = Some(Asked::Leave(Then::Close));
        false
    }
}
