// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Controls made of a window's drawing and input: buttons with an icon,
//! text fields, menus, and questions that must be answered first.

use crate::keys::Key;
use crate::ui::{Align, Ui};
use crate::window::Held;
use alloc::string::String;
use gui::{Field, FieldInk, Rect, Sign, Style, blend, label_width, line_height};

/// The left button going down on an area and what follows, until it is let
/// go: for selecting text, or moving a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drag {
    /// Where it went down, and where the mouse is now.
    pub from: (i32, i32),
    pub to: (i32, i32),
    /// It just went down (given once).
    pub start: bool,
    /// 1, or 2 and 3 for a double and a triple click.
    pub times: u32,
}

/// What a line of a menu does and says.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub sign: Option<Sign>,
    pub text: &'a str,
    /// The keys that do the same.
    pub keys: &'a str,
    pub enabled: bool,
}

impl<'a> Item<'a> {
    pub fn new(sign: Sign, text: &'a str, keys: &'a str) -> Item<'a> {
        Item {
            sign: Some(sign),
            text,
            keys,
            enabled: true,
        }
    }

    pub fn enabled(self, on: bool) -> Item<'a> {
        Item {
            enabled: on,
            ..self
        }
    }
}

const MENU_W: i32 = 236;
const ROW_H: i32 = 36;
const MENU_PAD: i32 = 6;

/// A menu over the window. While it is open, call `take` before the
/// window's other controls are drawn (it takes their clicks and keys), and
/// `draw` after them, with the same items.
#[derive(Clone, Copy, Debug, Default)]
pub struct Menu {
    at: Option<(i32, i32)>,
}

impl Menu {
    pub fn open(&mut self, x: i32, y: i32) {
        self.at = Some((x, y));
    }

    pub fn is_open(&self) -> bool {
        self.at.is_some()
    }

    /// Inside the window, wherever it was opened: its lines are lower in a
    /// window that is.
    fn rect(&self, ui: &Ui, n: usize) -> Option<Rect> {
        let (x, y) = self.at?;
        let n = n as i32;
        let row = ((ui.height() - 8 - 2 * MENU_PAD) / n.max(1)).clamp(22, ROW_H);
        let (w, h) = (MENU_W.min(ui.width() - 8), n * row + 2 * MENU_PAD);
        let x = if ui.arabic() { x - w } else { x };
        Some(Rect::new(
            x.clamp(4, (ui.width() - w - 4).max(4)),
            y.clamp(4, (ui.height() - h - 4).max(4)),
            w,
            h,
        ))
    }

    fn row(r: Rect, n: usize, i: usize) -> Rect {
        let h = (r.h - 2 * MENU_PAD) / n.max(1) as i32;
        Rect::new(
            r.x + MENU_PAD,
            r.y + MENU_PAD + i as i32 * h,
            r.w - 2 * MENU_PAD,
            h,
        )
    }

    /// The item chosen, which closes the menu; so does a click beside it,
    /// or any key.
    pub fn take(&mut self, ui: &mut Ui, items: &[Item]) -> Option<usize> {
        let r = self.rect(ui, items.len())?;
        let mut chosen = None;
        for (i, item) in items.iter().enumerate() {
            if item.enabled && ui.touch(Menu::row(r, items.len(), i)).clicked {
                chosen = Some(i);
            }
        }
        if chosen.is_some() || !ui.keys().is_empty() {
            self.at = None;
        } else {
            // A press beside it closes it; one on it goes no further.
            if let Some(d) = ui.drag(ui.area())
                && !r.contains(d.from.0, d.from.1)
            {
                self.at = None;
            }
            if ui.right_click(ui.area()).is_some() {
                self.at = None;
            }
        }
        chosen
    }

    pub fn draw(&self, ui: &mut Ui, items: &[Item]) {
        let Some(r) = self.rect(ui, items.len()) else {
            return;
        };
        let t = *ui.theme();
        let rtl = ui.arabic();
        let mouse = ui.mouse();
        let c = ui.canvas();
        c.reset_clip();
        c.shadow(r, 14, 18, 8, 70);
        c.round_rect(r, 14, t.bg, 255);
        c.round_outline(r, 14, t.edge, t.edge_alpha);
        for (i, item) in items.iter().enumerate() {
            let row = Menu::row(r, items.len(), i);
            let on = item.enabled && mouse.is_some_and(|(x, y)| row.contains(x, y));
            let ink = match () {
                _ if on => t.on_accent,
                _ if item.enabled => t.text,
                _ => blend(t.bg, t.muted, 150),
            };
            let keys_ink = if item.enabled && !on { t.muted } else { ink };
            if on {
                ui.canvas().round_rect(row, 9, t.accent, 255);
            }
            let side = |x: i32, w: i32| {
                let x = if rtl { row.w - x - w } else { x };
                Rect::new(row.x + x, row.y, w, row.h)
            };
            if let Some(s) = item.sign {
                let r = side(10, 20);
                ui.canvas()
                    .sign(s, Rect::new(r.x, r.y + (row.h - 20) / 2, 20, 20), ink, 255);
            }
            let keys_w = label_width(Style::Small, item.keys);
            let (a, b) = if rtl {
                (Align::Right, Align::Left)
            } else {
                (Align::Left, Align::Right)
            };
            ui.text_color(
                side(41, row.w - 41 - keys_w - 16),
                item.text,
                Style::Body,
                a,
                ink,
            );
            ui.text_color(
                side(row.w - keys_w - 10, keys_w),
                item.keys,
                Style::Small,
                b,
                keys_ink,
            );
        }
    }
}

/// A bar that shows which part of something long is in view, and moves it.
/// It keeps where it was when the mouse took hold of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollBar {
    grab: i64,
}

impl ScrollBar {
    /// Draw the bar in `r` (its longer side is the way it goes) for `all`,
    /// of which `page` is in view from `at`; true when the person moved
    /// `at`. `back`: from the right to the left (an Arabic page).
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        (all, page): (i64, i64),
        at: &mut i64,
        back: bool,
    ) -> bool {
        let most = (all - page).max(0);
        if most == 0 || r.w <= 0 || r.h <= 0 {
            return false;
        }
        let down = r.h > r.w;
        let long = i64::from(r.w.max(r.h));
        let thumb = (long * page / all).clamp(28.min(long), long);
        let room = (long - thumb).max(1);
        let place = |at: i64| {
            let p = (room * at.clamp(0, most) / most) as i32;
            let p = if back { room as i32 - p } else { p };
            if down {
                Rect::new(r.x, r.y + p, r.w, thumb as i32)
            } else {
                Rect::new(r.x + p, r.y, thumb as i32, r.h)
            }
        };
        let mut moved = false;
        let held = ui.drag(r);
        if let Some(d) = held {
            let along = |p: (i32, i32)| i64::from(if down { p.1 } else { p.0 });
            if d.start {
                self.grab = *at;
                let t = place(*at);
                if !t.contains(d.from.0, d.from.1) {
                    // Beside it: the middle of the bar comes there.
                    let to = along(d.from) - i64::from(if down { r.y } else { r.x }) - thumb / 2;
                    let to = if back { room - to } else { to };
                    self.grab = (to * most / room).clamp(0, most);
                }
            }
            let by = along(d.to) - along(d.from);
            let by = if back { -by } else { by };
            let to = (self.grab + by * most / room).clamp(0, most);
            moved = to != *at;
            *at = to;
        }
        let t = *ui.theme();
        let over = ui.mouse().is_some_and(|(x, y)| r.contains(x, y));
        let alpha = if held.is_some() || over { 110 } else { 66 };
        let p = place(*at);
        ui.canvas().round_rect(p, r.w.min(r.h) / 2, t.text, alpha);
        moved
    }
}

/// What the keys and the mouse did to a text field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    pub changed: bool,
    /// Enter was typed; with Shift held?
    pub enter: Option<bool>,
    pub escape: bool,
    /// It was clicked: it wants the keyboard.
    pub clicked: bool,
}

/// A question over the window that must be answered before anything else.
/// `Ui::question` draws it and returns the place of the button that was
/// clicked: call it last, in a picture whose other controls were drawn with
/// `Ui::hold` on. The first button is the main one (Enter too), the last
/// one leaves things as they are (Escape too).
pub struct Question<'a> {
    pub title: &'a str,
    pub text: &'a str,
    pub buttons: &'a [&'a str],
}

impl Ui<'_> {
    /// The left button held on `r` (also when it was let go since the last
    /// picture).
    pub fn drag(&mut self, r: Rect) -> Option<Drag> {
        if self.held {
            return None;
        }
        let on = |p: (i32, i32)| r.contains(p.0, p.1);
        if let Some((from, to)) = self.input.click.filter(|(d, _)| on(*d)) {
            self.input.click = None;
            self.used = true;
            return Some(Drag {
                from,
                to,
                start: core::mem::take(&mut self.input.pressed),
                times: self.input.times,
            });
        }
        let from = self.input.down.filter(|d| on(*d))?;
        Some(Drag {
            from,
            to: self.input.mouse.unwrap_or(from),
            start: core::mem::take(&mut self.input.pressed),
            times: self.input.times,
        })
    }

    /// The right button went down on `r`: where.
    pub fn right_click(&mut self, r: Rect) -> Option<(i32, i32)> {
        if self.held {
            return None;
        }
        let at = self.input.right.filter(|p| r.contains(p.0, p.1))?;
        self.input.right = None;
        self.used = true;
        Some(at)
    }

    /// What is held on the keyboard now, with a click for example.
    pub fn holding(&self) -> Held {
        self.input.held
    }

    /// While on, the controls that follow are drawn but take nothing.
    pub fn hold(&mut self, on: bool) {
        self.held = on;
    }

    pub fn sign(&mut self, s: Sign, r: Rect, color: u32) {
        self.canvas().sign(s, r, color, 255);
    }

    /// A button with an icon, and a label if there is room for one; true
    /// when it was clicked. `on`: shown as chosen; `raised`: on a plate.
    pub fn tool(&mut self, r: Rect, sign: Sign, label: &str, look: Look) -> bool {
        let t = *self.theme();
        let touch = self.touch(r);
        let live = look != Look::Off;
        let fill = match look {
            Look::Raised => Some(t.raised),
            Look::On => Some(t.selected),
            _ => None,
        };
        let lit = live && touch.hover;
        match fill {
            Some(f) => {
                let f = if lit { blend(f, t.text, 18) } else { f };
                self.canvas().round_rect(r, t.radius, f, 255);
            }
            None if lit => {
                self.canvas().round_rect(r, t.radius, t.text, 18);
            }
            None => {}
        }
        if look == Look::Raised {
            self.canvas()
                .round_outline(r, t.radius, t.edge, t.edge_alpha);
        }
        let ink = match look {
            Look::Off => blend(t.bg, t.soft, 90),
            Look::Plain => t.soft,
            _ => t.text,
        };
        let text = if label.is_empty() {
            0
        } else {
            self.text_width(label, Style::Body) + 8
        };
        let (x, y) = (r.x + (r.w - 20 - text) / 2, r.y + (r.h - 20) / 2);
        let rtl = self.arabic();
        let sign_x = if rtl { x + text } else { x };
        self.sign(sign, Rect::new(sign_x, y, 20, 20), ink);
        if text > 0 {
            let at = Rect::new(if rtl { x } else { x + 28 }, r.y, text - 8, r.h);
            self.text_color(at, label, Style::Body, Align::Left, ink);
        }
        touch.clicked && live
    }

    /// The card of something that opens over the window (a list, a few
    /// controls): draw them on it.
    pub fn card(&mut self, r: Rect) {
        let t = *self.theme();
        let c = self.canvas();
        c.reset_clip();
        c.shadow(r, 14, 18, 8, 70);
        c.round_rect(r, 14, t.bg, 255);
        c.round_outline(r, 14, t.edge, t.edge_alpha);
    }

    /// A box to tick, with what it says; true when it was clicked.
    pub fn check(&mut self, r: Rect, label: &str, on: bool) -> bool {
        let t = *self.theme();
        let touch = self.touch(r);
        let rtl = self.arabic();
        let x = if rtl { r.x + r.w - 18 } else { r.x };
        let b = Rect::new(x, r.y + (r.h - 18) / 2, 18, 18);
        if on {
            self.canvas().round_rect(b, 5, t.accent, 255);
            self.sign(Sign::Ok, Rect::new(b.x + 2, b.y + 2, 14, 14), t.on_accent);
        } else {
            self.canvas().round_rect(b, 5, t.field, 255);
            self.canvas().round_outline(b, 5, t.muted, 200);
        }
        let l = Rect::new(if rtl { r.x } else { r.x + 28 }, r.y, r.w - 28, r.h);
        let align = if rtl { Align::Right } else { Align::Left };
        self.text(l, label, Style::Body, align);
        touch.clicked
    }

    /// What a key does in a text field, for a program that takes some of the
    /// keys itself. `field` does this for its own.
    pub fn field_key(&mut self, f: &mut Field, k: Key, held: Held, out: &mut Typed) {
        let before = f.text().len();
        match k {
            Key::Enter => out.enter = Some(held.shift),
            Key::Escape => out.escape = true,
            Key::Ctrl('c') | Key::Ctrl('x') => {
                if let Some(s) = f.selected().map(String::from) {
                    self.copy(s);
                    if k == Key::Ctrl('x') {
                        f.cut();
                        out.changed = true;
                    }
                }
            }
            Key::Ctrl('v') => self.paste(),
            Key::Ctrl('a') => f.select_all(),
            Key::Char(c) => {
                let mut b = [0; 4];
                f.insert(c.encode_utf8(&mut b));
                out.changed = true;
            }
            Key::Backspace => {
                f.backspace(held.ctrl);
                out.changed |= f.text().len() != before;
            }
            Key::Delete => {
                f.delete(held.ctrl);
                out.changed |= f.text().len() != before;
            }
            Key::Left | Key::Right => f.arrow(k == Key::Right, held.ctrl, held.shift),
            Key::Home => f.home(held.shift),
            Key::End => f.end(held.shift),
            _ => {}
        }
    }

    /// A line of text to type in, in `r`. `focused`: it takes the keys
    /// typed, and shows its caret. The clipboard's keys work in it; what is
    /// pasted comes to `App::pasted`, for the program to `insert`.
    pub fn field(
        &mut self,
        r: Rect,
        f: &mut Field,
        focused: bool,
        hint: &str,
        sign: Option<Sign>,
    ) -> Typed {
        let mut out = Typed::default();
        let t = *self.theme();
        let rtl = self.arabic();
        let pad = if sign.is_some() { 38 } else { 12 };
        let h = line_height(Style::Body).min(r.h);
        let inner = Rect::new(
            r.x + if rtl { 12 } else { pad },
            r.y + (r.h - h) / 2,
            (r.w - pad - 12).max(1),
            h,
        );
        if focused && !self.held {
            for (k, held) in self.keys_held() {
                self.field_key(f, k, held, &mut out);
            }
        }
        let shift = self.holding().shift;
        if let Some(d) = self.drag(r) {
            out.clicked = d.start;
            let at = |x: i32| f.at(Style::Body, inner, false, x);
            let (a, b) = (at(d.from.0), at(d.to.0));
            match (d.start, d.times) {
                (true, 2) => f.select_word(a),
                (true, 3) => f.select_all(),
                (true, _) => {
                    f.place(a, shift);
                    f.place(b, true);
                }
                (false, 1) => f.place(b, true),
                _ => {}
            }
        }
        self.canvas().round_rect(r, t.radius, t.field, 255);
        let (edge, alpha) = if focused {
            (t.accent, 255)
        } else {
            (t.edge, t.edge_alpha)
        };
        self.canvas().round_outline(r, t.radius, edge, alpha);
        if let Some(s) = sign {
            let x = if rtl { r.x + r.w - 30 } else { r.x + 10 };
            self.sign(s, Rect::new(x, r.y + (r.h - 20) / 2, 20, 20), t.muted);
        }
        if f.is_empty() {
            let align = if rtl { Align::Right } else { Align::Left };
            self.text_color(inner, hint, Style::Body, align, t.muted);
        }
        let ink = FieldInk {
            text: t.text,
            selected: blend(t.field, t.accent, 107),
            caret: focused.then_some(t.accent),
            right: false,
        };
        self.canvas().field(Style::Body, inner, f, false, ink);
        out
    }

    pub fn question(&mut self, q: &Question) -> Option<usize> {
        let t = *self.theme();
        self.held = false;
        let area = self.area();
        self.canvas().reset_clip();
        self.canvas().shade(area, 0x060a10, 110);
        let w = 430.min(area.w - 28);
        let lines = wrapped(q.text, w - 44);
        // Side by side if they fit, else under each other.
        let widths: i32 = q
            .buttons
            .iter()
            .map(|b| self.text_width(b, Style::Strong) + 36 + 8)
            .sum();
        let stacked = widths - 8 > w - 44;
        let n = q.buttons.len() as i32;
        let foot = if stacked { n * 44 - 8 } else { 36 };
        let h = 20 + 28 + 4 + lines.len() as i32 * 22 + 16 + foot + 20;
        let r = Rect::new((area.w - w) / 2, ((area.h - h) / 2).max(0), w, h);
        let c = self.canvas();
        c.shadow(r, 16, 22, 10, 90);
        c.round_rect(r, 16, t.bg, 255);
        c.round_outline(r, 16, t.edge, t.edge_alpha);
        let rtl = self.arabic();
        let align = if rtl { Align::Right } else { Align::Left };
        let mut y = r.y + 20;
        self.text(
            Rect::new(r.x + 22, y, w - 44, 28),
            q.title,
            Style::Heading,
            align,
        );
        y += 32;
        for l in &lines {
            let line = Rect::new(r.x + 22, y, w - 44, 22);
            self.text_color(line, l, Style::Body, align, t.soft);
            y += 22;
        }
        y += 16;
        let mut chosen = None;
        // The main one is the last to be read, as in the design.
        let mut x = if rtl { r.x + 22 } else { r.x + w - 22 };
        for (i, b) in q.buttons.iter().enumerate() {
            let place = if stacked {
                Rect::new(r.x + 22, y + i as i32 * 44, w - 44, 36)
            } else {
                let bw = self.text_width(b, Style::Strong) + 36;
                let at = if rtl { x } else { x - bw };
                x = if rtl { x + bw + 8 } else { x - bw - 8 };
                Rect::new(at, y, bw, 36)
            };
            if self.button_with(place, b, Style::Strong, i == 0) {
                chosen = Some(i);
            }
        }
        for k in self.keys() {
            match k {
                Key::Enter => chosen = Some(0),
                Key::Escape => chosen = Some(q.buttons.len() - 1),
                _ => {}
            }
        }
        chosen
    }
}

/// How a `tool` button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Plain,
    Raised,
    /// Chosen now.
    On,
    /// It can do nothing now.
    Off,
}

/// `text` in lines no wider than `max`.
fn wrapped(text: &str, max: i32) -> alloc::vec::Vec<&str> {
    let mut out = alloc::vec::Vec::new();
    for part in text.split('\n') {
        let mut from = 0;
        let ends = gui::breaks(Style::Body, part, max);
        for to in ends.into_iter().chain([part.len()]) {
            out.push(part[from..to].trim());
            from = to;
        }
    }
    out
}
