// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Typing, selecting, copying and pasting in the desktop's own text fields
//! (Start's search, Files, the assistant, the Wi-Fi password) and in its
//! terminals: the keys, the mouse and the right-click menu.
//!
//! The clipboard is the one the windows share (wayland/clipboard.rs): kept
//! in this process's memory only. Nothing is copied from a password. The
//! lock screen and the consent sheet are not among these fields: nothing is
//! pasted there.

use crate::page::Page;
use crate::panes::Kind;
use crate::*;
use alloc::sync::Arc;
use gui::Field;
use wayland::clipboard::Outcome;

/// A text field on the screen (with its window's number, `Win::id`: windows
/// may move in the list, or close, while the mouse selects or a menu is open).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// Start's search.
    Search,
    Wifi,
    Chat(u64),
    FileSearch(u64),
    /// The name of a new folder, or a new name.
    FileName(u64),
    /// A terminal's screen: selected and pasted into, not a `Field`.
    Term(u64),
    /// System Monitor's search.
    Monitor(u64),
}

/// What the keys, or the right-click menu, do with the clipboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    All,
}

impl Edit {
    /// Its key, as the menu shows it.
    pub fn keys(self, term: bool) -> &'static str {
        match (self, term) {
            (Edit::Copy, true) => "Ctrl Shift C",
            (Edit::Paste, true) => "Ctrl Shift V",
            (Edit::Cut, _) => "Ctrl X",
            (Edit::Copy, _) => "Ctrl C",
            (Edit::Paste, _) => "Ctrl V",
            (Edit::All, _) => "Ctrl A",
        }
    }
}

/// A press in a field: the mouse now selects there. `clicks`: 1, 2 or 3.
#[derive(Clone, Copy)]
pub struct Press {
    pub place: Place,
    /// The field's text area.
    pub r: Rect,
    at: (i32, i32),
    when: u64,
    clicks: u8,
    pub held: bool,
}

/// Where a terminal's characters begin, `r` being its area.
fn grid(r: Rect) -> (i32, i32) {
    (r.x + 8, r.y + 8)
}

/// The colours a field is drawn in.
pub fn ink(focused: bool) -> gui::FieldInk {
    gui::FieldInk {
        text: palette().text,
        selected: blend(palette().field, accent(), if focused { 110 } else { 50 }),
        caret: focused.then(|| palette().text),
        right: is_arabic(),
    }
}

/// Draw a field's text in `r`, or `hint` while it is empty.
pub fn draw(s: &mut Canvas, r: Rect, f: &Field, focused: bool, hint: &str) {
    if f.is_empty() {
        // The caret, if there is one, stands before the hint.
        let hint = fit(Style::Body, hint, r.w - 8);
        let y = r.y + (r.h - gui::line_height(Style::Body)) / 2 + 1;
        if is_arabic() {
            s.label_right(Style::Body, r.x + r.w - 8, y, &hint, palette().soft);
        } else {
            s.label(Style::Body, r.x + 6, y, &hint, palette().soft);
        }
    }
    s.field(Style::Body, r, f, false, ink(focused));
}

/// How many lines were copied, in words.
fn copied(n: usize, l: Lang) -> String {
    match (l, n) {
        (Lang::En, 0 | 1) => "✓Copied".into(),
        (Lang::En, n) => format!("✓{} lines copied", n),
        (_, 0 | 1) => "✓تم النسخ".into(),
        (_, 2) => "✓نُسخ سطران".into(),
        (_, 3..=10) => format!("✓نُسخت {} أسطر", n),
        (_, n) => format!("✓نُسخ {} سطرًا", n),
    }
}

impl Ui {
    /// A short message at the top of the screen.
    pub fn say(&mut self, text: String, ms: u64) {
        self.pill = Some((text, os::uptime_ms() + ms));
    }

    /// Put text on the clipboard, and say so.
    pub fn copy_text(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        if text.len() > wayland::clipboard::MOST {
            let t = self.t(
                "Too much text to copy (1 MB at most)",
                "النص المنسوخ كبير جدًا (الحد 1 ميغابايت)",
            );
            return self.say(t.into(), 4000);
        }
        let said = copied(text.lines().count(), self.lang);
        let Some(wl) = &mut self.wl else { return };
        wl.set_clipboard(Some(text));
        files::forget_copied(); // one clipboard for both
        self.say(said, 1600);
    }

    /// Put a picture (a PNG file) on the clipboard, and say so.
    pub fn copy_picture(&mut self, png: Arc<[u8]>) {
        let Some(wl) = &mut self.wl else { return };
        let outcome = wl.copy_picture(png);
        self.copied(outcome);
    }

    /// Something was copied, or was not: say what the person cannot see.
    pub fn copied(&mut self, outcome: Outcome) {
        if matches!(outcome, Outcome::Taken | Outcome::Picture) {
            files::forget_copied(); // one clipboard for both
        }
        let (t, ms) = match outcome {
            Outcome::Taken | Outcome::Failed => return,
            Outcome::Picture => (self.t("✓Picture copied", "✓نُسخت الصورة"), 1600),
            Outcome::TooBig => (
                self.t(
                    "Too much text to copy (1 MB at most)",
                    "النص المنسوخ كبير جدًا (الحد 1 ميغابايت)",
                ),
                4000,
            ),
            Outcome::PictureTooBig => (
                self.t(
                    "The picture is too large to copy (16 MB at most)",
                    "الصورة أكبر من أن تُنسخ (الحد 16 ميغابايت)",
                ),
                4000,
            ),
        };
        self.say(t.into(), ms);
    }

    /// What is pasted into Settings' hidden field for the assistant's key.
    pub fn key_to_paste(&self) -> Option<String> {
        let t = self.clipboard_text()?;
        let t = t.trim();
        (t.len() <= 256 && t.bytes().all(|b| b.is_ascii_graphic())).then(|| t.into())
    }

    fn clipboard_text(&self) -> Option<String> {
        self.wl.as_ref()?.clipboard().map(String::from)
    }

    fn win_of(&self, id: u64) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }

    fn term_mut(&mut self, id: u64) -> Option<&mut Term> {
        let i = self.win_of(id)?;
        match &mut self.wins[i].app {
            App::Term(t) => Some(t),
            _ => None,
        }
    }

    fn field_mut(&mut self, p: Place) -> Option<&mut Field> {
        let at = match p {
            Place::Chat(id) | Place::FileSearch(id) | Place::FileName(id) | Place::Monitor(id) => {
                self.win_of(id)?
            }
            _ => 0,
        };
        match p {
            Place::Search => Some(&mut self.search),
            Place::Wifi => self.wifi_prompt.as_mut().map(|p| &mut p.pw),
            Place::Chat(_) => match &mut self.wins[at].app {
                App::Chat(c) => Some(&mut c.input),
                _ => None,
            },
            Place::FileSearch(_) | Place::FileName(_) => match &mut self.wins[at].app {
                App::Files(f) if matches!(p, Place::FileName(_)) => Some(f.name_field()),
                App::Files(f) => Some(&mut f.search),
                _ => None,
            },
            Place::Term(_) => None,
            Place::Monitor(_) => Some(&mut self.monitor.search),
        }
    }

    /// Type or paste `text` into a field, as far as it takes it.
    fn insert(&mut self, p: Place, text: &str, pasted: bool) {
        // A name is not a path: of a pasted one, the last part.
        let (text, most) = match p {
            Place::FileSearch(_) | Place::FileName(_) => {
                let t = text.trim_end_matches('/');
                (t.rsplit('/').next().unwrap_or(""), 64)
            }
            Place::Wifi => (text.trim_end_matches(['\r', '\n']), 63),
            Place::Monitor(_) => (text, 64),
            Place::Search => (text, 200),
            _ => (text, 4000),
        };
        let Some(f) = self.field_mut(p) else { return };
        let (a, b) = f.selection();
        let kept = f.text().chars().count() - f.text()[a..b].chars().count();
        // More than fits is refused, not cut.
        if kept + text.chars().count() > most {
            if pasted {
                let t = self.t("Too long to paste here", "أطول من أن يُلصق هنا");
                self.say(t.into(), 3000);
            }
            return;
        }
        if !text.is_empty() {
            f.insert(text);
            self.changed(p);
        }
    }

    /// What follows a change of a field's text.
    fn changed(&mut self, p: Place) {
        match p {
            Place::Wifi => {
                if let Some(p) = &mut self.wifi_prompt {
                    p.note.clear();
                }
            }
            Place::FileSearch(id) | Place::FileName(id) => {
                let Some(i) = self.win_of(id) else { return };
                let w = &mut self.wins[i];
                if let App::Files(f) = &mut w.app {
                    f.typed();
                    if matches!(p, Place::FileSearch(_)) {
                        w.scroll = 0;
                    }
                }
            }
            Place::Monitor(id) => {
                if let Some(i) = self.win_of(id) {
                    self.wins[i].scroll = 0;
                }
            }
            _ => {}
        }
    }

    /// Cut, copy, paste or select all, in a field or a terminal.
    pub fn edit(&mut self, p: Place, what: Edit) {
        if let Place::Term(id) = p {
            return self.term_edit(id, what);
        }
        let Some(f) = self.field_mut(p) else { return };
        match what {
            Edit::Copy => {
                if let Some(t) = f.selected().map(String::from) {
                    self.copy_text(t);
                }
            }
            Edit::Cut => {
                if let Some(t) = f.cut() {
                    self.changed(p);
                    self.copy_text(t);
                }
            }
            Edit::Paste => {
                if let Some(t) = self.clipboard_text() {
                    self.insert(p, &t, true);
                }
            }
            Edit::All => f.select_all(),
        }
    }

    /// A key for a field; false: it does nothing there.
    pub fn field_key(&mut self, p: Place, e: &Event, ch: Option<char>) -> bool {
        use os::key;
        let (shift, word) = (e.c & os::HELD_SHIFT != 0, e.c & os::HELD_CTRL != 0);
        let ctrl = |c: u8| key::CTRL_BASE + (c - b'a') as i32;
        for (c, what) in [
            (b'a', Edit::All),
            (b'c', Edit::Copy),
            (b'v', Edit::Paste),
            (b'x', Edit::Cut),
        ] {
            if e.b == ctrl(c) {
                self.edit(p, what);
                return true;
            }
        }
        let Some(f) = self.field_mut(p) else {
            return false;
        };
        match e.b {
            key::LEFT | key::RIGHT => f.arrow(e.b == key::RIGHT, word, shift),
            key::HOME => f.home(shift),
            key::END => f.end(shift),
            key::BACKSPACE | key::DELETE => {
                if e.b == key::DELETE {
                    f.delete(word);
                } else {
                    f.backspace(word);
                }
                self.changed(p);
            }
            _ => {
                let Some(c) = ch.filter(|c| !c.is_control()) else {
                    return false;
                };
                // A name has no slash in it.
                if c == '/' && matches!(p, Place::FileSearch(_) | Place::FileName(_)) {
                    return false;
                }
                self.insert(p, c.encode_utf8(&mut [0; 4]), false);
            }
        }
        true
    }

    /// The field or terminal under the pointer, and its area.
    fn place_at(&self) -> Option<(Place, Rect)> {
        let (r, h) = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(self.mx, self.my))?;
        match h {
            Hit::Field(p) => Some((*p, *r)),
            _ => None,
        }
    }

    /// Bring a place's window to the front and give it the keyboard.
    fn enter(&mut self, p: Place) {
        let (Place::Chat(id)
        | Place::Term(id)
        | Place::FileName(id)
        | Place::FileSearch(id)
        | Place::Monitor(id)) = p
        else {
            return;
        };
        let Some(i) = self.win_of(id) else { return };
        let i = self.raise(i);
        if let App::Files(f) = &mut self.wins[i].app {
            match p {
                Place::FileSearch(_) => f.enter_search(),
                _ => f.enter_name(),
            }
        }
    }

    /// The left button went down: true if it is in a field or a terminal,
    /// which it is then for.
    pub fn edit_press(&mut self) -> bool {
        let Some((place, r)) = self.place_at() else {
            return false;
        };
        self.enter(place);
        let (now, at) = (crate::click_ms(), (self.mx, self.my));
        // A second and a third click in the same spot: a word, then all.
        let clicks = match self.press {
            Some(b)
                if b.place == place
                    && now < b.when + 400
                    && (b.at.0 - at.0).abs() < 5
                    && (b.at.1 - at.1).abs() < 5 =>
            {
                b.clicks % 3 + 1
            }
            _ => 1,
        };
        self.press = Some(Press {
            place,
            r,
            at,
            when: now,
            clicks,
            held: true,
        });
        if let Place::Term(id) = place {
            let (gx, gy) = grid(r);
            let (x, y) = (self.mx - gx, self.my - gy);
            if let Some(t) = self.term_mut(id) {
                match clicks {
                    1 => t.sel_start(term_view::spot(t, x, y)),
                    2 => t.sel_word(term_view::spot(t, x, y)),
                    _ => t.sel_line(term_view::spot(t, x, y).0),
                }
            }
            return true;
        }
        let x = self.mx;
        let plain = self.plain(place);
        if let Some(f) = self.field_mut(place) {
            let at = f.at(Style::Body, r, plain, x);
            match clicks {
                1 => f.place(at, false),
                2 => f.select_word(at),
                _ => f.select_all(),
            }
        }
        true
    }

    /// Whether a password's letters are shown.
    fn plain(&self, p: Place) -> bool {
        p == Place::Wifi && self.wifi_prompt.as_ref().is_some_and(|p| p.show)
    }

    /// The pointer moved with the button held since `edit_press`; None: it
    /// was not pressed in a field.
    pub fn edit_drag(&mut self) -> Option<bool> {
        let b = self.press.as_mut().filter(|b| b.held)?;
        if self.buttons & 1 == 0 {
            b.held = false;
            return Some(false);
        }
        let b = *b;
        // The word or the line of a double or triple click stays.
        if b.clicks > 1 {
            return Some(false);
        }
        if let Place::Term(id) = b.place {
            let (gx, gy) = grid(b.r);
            let (x, y) = (self.mx - gx, self.my - gy);
            let t = self.term_mut(id)?;
            // Past the top or the bottom: what is there comes into view.
            if y < 0 || y >= t.rows * 16 {
                t.scroll_back(if y < 0 { 1 } else { -1 });
            }
            t.sel_to(term_view::spot(t, x, y));
            return Some(true);
        }
        let (x, plain) = (self.mx, self.plain(b.place));
        let f = self.field_mut(b.place)?;
        let at = f.at(Style::Body, b.r, plain, x);
        let moved = at != f.caret();
        f.place(at, true);
        Some(moved)
    }

    /// The right button in a field or a terminal: its menu.
    pub fn edit_menu(&mut self) -> bool {
        let Some((p, r)) = self.place_at() else {
            return false;
        };
        self.enter(p);
        let (x, plain) = (self.mx, self.plain(p));
        let (some, text) = match p {
            Place::Term(id) => match self.term_mut(id) {
                Some(t) => (t.selection().is_some(), true),
                None => return false,
            },
            _ => match self.field_mut(p) {
                Some(f) => {
                    let at = f.at(Style::Body, r, plain, x);
                    let (a, b) = f.selection();
                    if !(a..=b).contains(&at) {
                        f.place(at, false);
                    }
                    (f.selected().is_some(), !f.is_empty())
                }
                None => return false,
            },
        };
        let full = self.wl.as_ref().is_some_and(|w| w.clipboard().is_some());
        let l = self.lang;
        let mut items = Vec::new();
        for (what, on, en, ar) in [
            (Edit::Cut, some, "Cut", "قص"),
            (Edit::Copy, some, "Copy", "نسخ"),
            (Edit::Paste, full, "Paste", "لصق"),
            (Edit::All, text, "Select all", "تحديد الكل"),
        ] {
            if what == Edit::Cut && matches!(p, Place::Term(_)) {
                continue;
            }
            items.push((String::from(tr(l, en, ar)), MenuAct::Edit(p, what, on)));
        }
        self.menu = Some((self.mx, self.my, items));
        self.menu_top = None;
        true
    }

    // ----- Terminals -----

    fn term_edit(&mut self, id: u64, what: Edit) {
        let Some(t) = self.term_mut(id) else { return };
        match what {
            Edit::Copy | Edit::Cut => {
                let text = t.selected_text();
                self.copy_text(text);
            }
            Edit::All => t.sel_all(),
            Edit::Paste => {
                if let Some(text) = self.clipboard_text() {
                    self.term_paste(id, text);
                }
            }
        }
    }

    /// Paste into the program of a terminal. One that does not know pasted
    /// text from typed (no bracketed paste) would run every line of it, so
    /// several lines ask first.
    fn term_paste(&mut self, id: u64, text: String) {
        let Some(t) = self.term_mut(id) else { return };
        if !t.alive {
            return;
        }
        // No control characters: they could end the paste and act as keys.
        let text: String = text
            .replace("\r\n", "\n")
            .chars()
            .map(|c| if c == '\r' { '\n' } else { c })
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        // One line copied with its end is not run by pasting it.
        let text = match text.strip_suffix('\n') {
            Some(line) if !line.contains('\n') => line.into(),
            _ => text,
        };
        if text.contains('\n') && !t.brackets {
            t.ask = Some(text);
            return;
        }
        self.term_send(id, text);
    }

    /// The answer to "Paste N lines?".
    pub fn paste_answer(&mut self, i: usize, yes: bool) {
        let i = self.raise(i);
        let id = self.wins[i].id;
        if let Some(text) = self.term_mut(id).and_then(|t| t.ask.take())
            && yes
        {
            self.term_send(id, text);
        }
    }

    fn term_send(&mut self, id: u64, text: String) {
        let Some(t) = self.term_mut(id) else { return };
        t.view = 0;
        t.sel_clear();
        if t.paste(text).is_err() {
            let l = tr(
                self.lang,
                "Too much to paste into a terminal (60 KB at most)",
                "أكثر من أن يُلصق في الطرفية (الحد 60 كيلوبايت)",
            );
            self.say(l.into(), 3000);
        }
    }

    /// Keys of a terminal that are the desktop's: copying, pasting, and the
    /// question before pasting. None: the key is the program's.
    pub fn term_key(&mut self, i: usize, e: &Event) -> Option<bool> {
        use os::key;
        let App::Term(t) = &mut self.wins[i].app else {
            return None;
        };
        if t.ask.is_some() {
            match e.b {
                key::ENTER => self.paste_answer(i, true),
                key::ESCAPE => self.paste_answer(i, false),
                _ => return Some(false),
            }
            return Some(true);
        }
        let ctrl = |c: u8| key::CTRL_BASE + (c - b'a') as i32;
        let id = self.wins[i].id;
        if e.c & os::HELD_SHIFT != 0 && e.b == ctrl(b'c') {
            self.term_edit(id, Edit::Copy);
            return Some(true);
        }
        if e.c & os::HELD_SHIFT != 0 && e.b == ctrl(b'v') {
            self.term_edit(id, Edit::Paste);
            return Some(true);
        }
        None
    }
}

/// Click codes of the question before pasting (`Hit::App`).
pub const C_PASTE_YES: u32 = 7001;
pub const C_PASTE_NO: u32 = 7002;

/// "Paste N lines?" over the terminal in `c`.
pub fn draw_ask(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    i: usize,
    c: Rect,
    text: &str,
    hover: Hit,
    l: Lang,
) {
    let n = text.lines().count();
    let title = match (l, n) {
        (Lang::En, n) => format!("Paste {} lines?", n),
        (_, 2) => "لصق سطرين؟".into(),
        (_, 3..=10) => format!("لصق {} أسطر؟", n),
        (_, n) => format!("لصق {} سطرًا؟", n),
    };
    hits.push((c, Hit::App(i, 0)));
    // As many of the lines as the window has room for, four at most.
    crate::page::veil(s, c);
    let w = (c.w - 28).min(440);
    let rows = ((c.h - 28 - 190) / 20).clamp(1, 4).min(n as i32);
    let h = 190 + rows * 20;
    let r = Rect::new(c.x + (c.w - w) / 2, c.y + (c.h - h).max(8) / 2, w, h);
    panes::shadow(s, r, 28, gui::look::SHADOW_PANEL);
    panes::draw(s, r, 28, Kind::Menu);
    let p = Page::new(r, l);
    let iw = w - 52;
    p.start(
        s,
        Style::Heading,
        p.at(26, 18, iw, 28),
        &title,
        palette().text,
    );
    let t = tr(
        l,
        "Once pasted, they may run as commands.",
        "قد تُنفَّذ كأوامر فور لصقها.",
    );
    p.start(s, Style::Body, p.at(26, 48, iw, 22), t, palette().soft);
    let b = p.at(26, 80, iw, rows * 20 + 20);
    panes::draw(s, b, 14, Kind::Term);
    for (k, t) in text.lines().take(rows as usize).enumerate() {
        let more = k as i32 == rows - 1 && n as i32 > rows;
        let t: String = t
            .chars()
            .take(200)
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect();
        let t = if more { format!("{} …", t) } else { t };
        let t = fit(Style::Small, &t, b.w - 28);
        let y = b.y + 11 + k as i32 * 20;
        s.label(Style::Small, b.x + 14, y, &t, palette().text);
    }
    // Paste is the last button in reading order.
    let bw = (iw - 10) / 2;
    for (x, code, kind, name) in [
        (26, C_PASTE_NO, Kind::Press, tr(l, "Cancel", "إلغاء")),
        (36 + bw, C_PASTE_YES, Kind::On, tr(l, "Paste", "لصق")),
    ] {
        let q = p.at(x, h - 22 - 44, bw, 44);
        let hit = Hit::App(i, code);
        p.button(s, q, kind, None, name, hover == hit, false);
        hits.push((q, hit));
    }
}
