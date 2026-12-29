// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What opens under a button: a list to choose from, colours, or controls
//! of the program's own; and the buttons and tabs that go with them.

use crate::controls::Item;
use crate::keys::Key;
use crate::ui::{Align, Ui};
use gui::{Rect, Sign, Style, blend, label_width};

const ROW_H: i32 = 36;
const PAD: i32 = 6;

/// A card that opens over the window, under the button it belongs to.
///
/// While it is open the rest of the window must not take the mouse and the
/// keys. Draw it last:
///
/// ```ignore
/// ui.hold(self.sizes.is_open());
/// // ... everything else, with the button:
/// if ui.pick(r, "Normal", self.sizes.is_open()) {
///     self.sizes.open(r);
/// }
/// ui.hold(false);
/// if let Some(i) = self.sizes.list(ui, 200, &items, Some(chosen)) {
///     // the person chose line i; the card is closed
/// }
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct Popover {
    under: Option<Rect>,
    /// The first line shown, of a list longer than the window, and the one
    /// the keys are on.
    top: usize,
    on: Option<usize>,
}

impl Popover {
    pub fn open(&mut self, under: Rect) {
        *self = Popover {
            under: Some(under),
            ..Popover::default()
        };
    }

    pub fn close(&mut self) {
        self.under = None;
    }

    pub fn is_open(&self) -> bool {
        self.under.is_some()
    }

    /// Where a card of this size goes: under the button, over it if there
    /// is no room, and in the window whatever happens.
    fn place(&self, ui: &Ui, w: i32, h: i32) -> Option<Rect> {
        let b = self.under?;
        let (w, h) = (w.min(ui.width() - 8), h.min(ui.height() - 8));
        let x = if ui.arabic() { b.x + b.w - w } else { b.x };
        let below = b.y + b.h + 5;
        let above = b.y - 5 - h;
        let y = if below + h <= ui.height() - 4 || above < 4 {
            below
        } else {
            above
        };
        Some(Rect::new(
            x.clamp(4, (ui.width() - w - 4).max(4)),
            y.clamp(4, (ui.height() - h - 4).max(4)),
            w,
            h,
        ))
    }

    /// Draw the card, `w` by `h` or as large as the window allows, and give
    /// its place for the program's own controls. None: it is closed, by
    /// Escape or a press beside it perhaps.
    pub fn card(&mut self, ui: &mut Ui, w: i32, h: i32) -> Option<Rect> {
        let r = self.place(ui, w, h)?;
        let beside = |p: Option<(i32, i32)>| p.is_some_and(|p| !r.contains(p.0, p.1));
        let i = &mut *ui.input;
        let press = i.down.or(i.click.map(|c| c.0));
        if i.pressed && beside(press) || beside(i.right) {
            i.pressed = false;
            i.click = None;
            i.right = None;
            // The button must not go down on what is under it.
            i.down = None;
            ui.used = true;
            self.close();
            return None;
        }
        if ui.input.keys.iter().any(|k| k.0 == Key::Escape) {
            ui.keys();
            self.close();
            return None;
        }
        ui.card(r);
        Some(r)
    }

    /// A list to choose from, `w` wide; `chosen` has the tick. The line
    /// chosen now, which closes it. The arrows and Enter work in it.
    pub fn list(
        &mut self,
        ui: &mut Ui,
        w: i32,
        items: &[Item],
        chosen: Option<usize>,
    ) -> Option<usize> {
        let n = items.len();
        let r = self.card(ui, w, n as i32 * ROW_H + 2 * PAD)?;
        let page = (((r.h - 2 * PAD) / ROW_H).max(1) as usize).min(n);
        for k in ui.keys() {
            let on = self.on.or(chosen);
            let step = |from: Option<usize>, back: bool| {
                let mut i = from.unwrap_or(if back { 0 } else { n - 1 });
                for _ in 0..n {
                    i = if back { (i + n - 1) % n } else { (i + 1) % n };
                    if items[i].enabled {
                        break;
                    }
                }
                Some(i)
            };
            match k {
                Key::Up if n > 0 => self.on = step(on, true),
                Key::Down if n > 0 => self.on = step(on, false),
                Key::Enter => {
                    if let Some(i) = on.filter(|i| items.get(*i).is_some_and(|i| i.enabled)) {
                        self.close();
                        return Some(i);
                    }
                }
                _ => {}
            }
            if let Some(i) = self.on {
                self.top = self.top.clamp((i + 1).saturating_sub(page), i);
            }
        }
        let turned = ui.wheel(r);
        if turned != 0 {
            self.on = None;
        }
        self.top = (self.top as i32 + turned).clamp(0, (n - page) as i32) as usize;
        for (k, item) in items.iter().enumerate().skip(self.top).take(page) {
            let y = r.y + PAD + (k - self.top) as i32 * ROW_H;
            let row = Rect::new(r.x + PAD, y, r.w - 2 * PAD, ROW_H);
            if ui.row(row, item, chosen == Some(k), self.on == Some(k)) {
                self.close();
                return Some(k);
            }
        }
        if page < n {
            // How much more there is.
            let all = r.h - 2 * PAD;
            let (h, y) = (
                all * page as i32 / n as i32,
                all * self.top as i32 / n as i32,
            );
            let x = if ui.arabic() { r.x + 2 } else { r.x + r.w - 5 };
            let t = ui.theme().text;
            ui.canvas()
                .round_rect(Rect::new(x, r.y + PAD + y, 3, h), 1, t, 90);
        }
        None
    }
}

impl Ui<'_> {
    /// A line of a list: its icon (or, `chosen`, a tick), what it says, and
    /// something small at its end. `on`: the keys are on it. True when it
    /// was clicked.
    pub fn row(&mut self, r: Rect, item: &Item, chosen: bool, on: bool) -> bool {
        let t = *self.theme();
        let touch = self.touch(r);
        let lit = item.enabled && (on || touch.hover);
        let ink = match () {
            _ if lit => t.on_accent,
            _ if item.enabled => t.text,
            _ => blend(t.bg, t.muted, 150),
        };
        let small = if item.enabled && !lit { t.muted } else { ink };
        if lit {
            self.canvas().round_rect(r, 9, t.accent, 255);
        }
        let rtl = self.arabic();
        let side = |x: i32, w: i32| {
            let x = if rtl { r.w - x - w } else { x };
            Rect::new(r.x + x, r.y, w, r.h)
        };
        let sign = if chosen { Some(Sign::Ok) } else { item.sign };
        if let Some(s) = sign {
            let b = side(10, 18);
            self.sign(s, Rect::new(b.x, b.y + (r.h - 18) / 2, 18, 18), ink);
        }
        let end = label_width(Style::Small, item.keys);
        let (a, b) = if rtl {
            (Align::Right, Align::Left)
        } else {
            (Align::Left, Align::Right)
        };
        let from = 37;
        self.text_color(
            side(from, r.w - from - end - 18),
            item.text,
            Style::Body,
            a,
            ink,
        );
        self.text_color(side(r.w - end - 10, end), item.keys, Style::Small, b, small);
        touch.clicked && item.enabled
    }

    /// A button that shows what is chosen and opens a list of the others;
    /// true when it was clicked.
    pub fn pick(&mut self, r: Rect, label: &str, open: bool) -> bool {
        let t = *self.theme();
        let touch = self.touch(r);
        let base = if open { t.selected } else { t.raised };
        let fill = if touch.hover {
            blend(base, t.text, 18)
        } else {
            base
        };
        self.canvas().round_rect(r, t.radius, fill, 255);
        self.canvas()
            .round_outline(r, t.radius, t.edge, t.edge_alpha);
        let rtl = self.arabic();
        let x = if rtl { r.x + 12 } else { r.x + r.w - 26 };
        self.sign(
            Sign::Chevron,
            Rect::new(x, r.y + (r.h - 14) / 2, 14, 14),
            t.soft,
        );
        let text = Rect::new(if rtl { r.x + 32 } else { r.x + 12 }, r.y, r.w - 44, r.h);
        let align = if rtl { Align::Right } else { Align::Left };
        self.text(text, label, Style::Body, align);
        touch.clicked
    }

    /// One of several pages, named side by side; `on`: the one shown. True
    /// when it was clicked.
    pub fn tab(&mut self, r: Rect, label: &str, on: bool) -> bool {
        let t = *self.theme();
        let touch = self.touch(r);
        if on {
            self.canvas().round_rect(r, 8, t.selected, 255);
        } else if touch.hover {
            self.canvas().round_rect(r, 8, t.text, 18);
        }
        let (style, ink) = if on {
            (Style::Strong, t.text)
        } else {
            (Style::Body, t.soft)
        };
        let inner = Rect::new(r.x + 8, r.y, r.w - 16, r.h);
        self.text_color(inner, label, style, Align::Center, ink);
        touch.clicked
    }

    /// Colours to choose from, `across` in a row, in squares of 30 pixels
    /// from the corner of `r`; the one clicked. `chosen` has a ring.
    pub fn colors(
        &mut self,
        r: Rect,
        across: usize,
        colors: &[u32],
        chosen: Option<u32>,
    ) -> Option<u32> {
        let t = *self.theme();
        let rtl = self.arabic();
        let mut out = None;
        for (i, c) in colors.iter().enumerate() {
            let (x, y) = ((i % across) as i32 * 30, (i / across) as i32 * 30);
            let x = if rtl { r.x + r.w - x - 30 } else { r.x + x };
            let b = Rect::new(x, r.y + y, 30, 30);
            let touch = self.touch(b);
            if touch.clicked {
                out = Some(*c);
            }
            if chosen == Some(*c) || touch.hover {
                let ring = if chosen == Some(*c) {
                    t.accent
                } else {
                    t.muted
                };
                self.canvas().round_rect(b.grow(-1), 8, ring, 255);
                self.canvas().round_rect(b.grow(-3), 6, t.bg, 255);
            }
            let dot = b.grow(-5);
            self.canvas().round_rect(dot, 5, *c, 255);
            self.canvas().round_outline(dot, 5, t.text, 50);
        }
        out
    }
}
