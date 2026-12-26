// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The viewer's window: the picture, its buttons, the strip of the folder's
//! pictures and the line at the foot. It opens no file: the desktop gives
//! it the pictures (`App::given`).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use sefar_picture::scale::{self, FULL, Pixels, Shown, sized};
use sefar_picture::{Error, Format, decode, encode_png_alpha, format as format_of};
use sefar_sdk::gui::{label_width, line_height};
use sefar_sdk::{
    Align, App, Ask, Given, Item, Key, Look, Menu, Rect, Sign, Style, Theme, Ui, blend,
};

/// The inside of the window as it opens, and the smallest.
pub const OPENS: (i32, i32) = (978, 603);
pub const LEAST: (i32, i32) = (358, 293);
const FOOT: i32 = 32;
/// The most pixels of a picture (four bytes each in memory), and of one
/// read only for the strip.
const MOST: u32 = 64 << 20;
const MOST_SMALL: u32 = 24 << 20;
/// The strip's pictures are kept at this size, the largest it shows.
const THUMB: (i32, i32) = (98, 66);
const ZOOMS: (i32, i32) = (20, 16 * FULL);

/// What the window shows.
#[derive(Default)]
enum Showing {
    /// Nothing was opened.
    #[default]
    Nothing,
    /// The file is here, and is read next.
    Reading(Vec<u8>),
    Picture(Pixels),
    Failed(Why),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    Unread,
    NotAPicture,
    TooLarge,
    Unsupported,
    Broken,
}

#[derive(Default)]
pub struct Viewer {
    showing: Showing,
    name: String,
    /// The file's size, and what it is.
    bytes: usize,
    format: Option<Format>,
    /// The file ended too early.
    cut: bool,
    index: u32,
    count: u32,
    /// None: as large as fits.
    zoom: Option<i32>,
    /// The picture's middle, from the middle of the view.
    off: (i32, i32),
    /// Where the picture was when it began to be dragged.
    held: (i32, i32),
    /// The last part drawn, to draw it again as it is.
    drawn: Option<(Shown, u32, Vec<u32>)>,
    /// The strip's pictures; None: it could not be read.
    small: BTreeMap<u32, Option<Pixels>>,
    /// Asked for, and waiting to be read.
    peeking: Option<u32>,
    peeked: Option<(u32, Vec<u8>)>,
    /// The first and the last the strip shows.
    seen: (u32, u32),
    info: bool,
    menu: Menu,
    copy: Copying,
}

/// The picture as it is shown (turned too), on its way to the clipboard.
#[derive(Default)]
enum Copying {
    #[default]
    No,
    Asked,
    /// Ready to hand over; None: it is too large.
    Made(Option<Vec<u8>>),
}

#[derive(Clone, Copy)]
enum Act {
    Open,
    Copy,
    Turn,
    Fit,
    Info,
}

struct Places {
    view: Rect,
    /// Where the picture may be, when it fits.
    room: Rect,
    film: Rect,
    /// One picture of the strip.
    small: (i32, i32),
    foot: Rect,
    /// Fewer buttons, and smaller ones.
    few: bool,
    tight: bool,
}

fn places(w: i32, h: i32, count: u32) -> Places {
    let (few, tight) = (w <= 558, w <= 418);
    let (film_h, small) = match w {
        _ if h <= 313 || count < 2 => (0, (0, 0)),
        ..=558 => (58, (52, 38)),
        1098.. => (92, THUMB),
        _ => (76, (76, 52)),
    };
    let view = Rect::new(0, 0, w, h - FOOT - film_h);
    let (m, under) = if few { (10, 66) } else { (16, 74) };
    Places {
        view,
        room: Rect::new(m, m, (w - 2 * m).max(1), (view.h - m - under).max(1)),
        film: Rect::new(0, view.h, w, film_h),
        small,
        foot: Rect::new(0, h - FOOT, w, FOOT),
        few,
        tight,
    }
}

impl Viewer {
    fn read(&mut self, data: Vec<u8>) {
        self.format = format_of(&data);
        self.showing = match decode(&data, MOST) {
            Ok(p) => {
                self.cut = !p.whole;
                Showing::Picture(Pixels {
                    w: p.w as i32,
                    h: p.h as i32,
                    px: p.px,
                })
            }
            Err(e) => Showing::Failed(match e {
                Error::NotAPicture => Why::NotAPicture,
                Error::TooLarge { .. } => Why::TooLarge,
                Error::Unsupported(_) => Why::Unsupported,
                Error::Broken => Why::Broken,
            }),
        };
        self.drawn = None;
        // It is there already: no need to read it again for the strip.
        if let Showing::Picture(p) = &self.showing {
            self.small.insert(self.index, Some(thumb(p)));
        }
    }

    fn fit(&mut self) {
        self.zoom = None;
        self.off = (0, 0);
    }

    /// The zoom it is shown at.
    fn zoom_now(&self, room: Rect) -> i32 {
        match (&self.showing, self.zoom) {
            (_, Some(z)) => z,
            (Showing::Picture(p), None) => scale::fitting(p.w, p.h, room.w, room.h),
            _ => FULL,
        }
    }

    /// Zoom to `z`, keeping what is at `at` (from the view's middle) there.
    fn zoom_to(&mut self, room: Rect, z: i32, at: (i32, i32)) {
        let old = i64::from(self.zoom_now(room).max(1));
        let z = z.clamp(ZOOMS.0, ZOOMS.1);
        let keep = |off: i32, at: i32| at - (i64::from(at - off) * i64::from(z) / old) as i32;
        self.off = (keep(self.off.0, at.0), keep(self.off.1, at.1));
        self.zoom = Some(z);
    }

    fn zoom_step(&mut self, room: Rect, larger: bool, at: (i32, i32)) {
        let z = self.zoom_now(room);
        let next = if larger { z * 5 / 4 + 1 } else { z * 4 / 5 };
        // Its real size is a stop on the way.
        let past = (z < FULL && next > FULL) || (z > FULL && next < FULL);
        self.zoom_to(room, if past { FULL } else { next }, at);
    }

    fn turn(&mut self) {
        if let Showing::Picture(p) = &mut self.showing {
            *p = scale::turned(p);
            self.drawn = None;
            self.fit();
        }
    }

    /// Made in `work`, after this picture of the window is drawn.
    fn copy(&mut self) {
        if matches!(self.showing, Showing::Picture(_)) {
            self.copy = Copying::Asked;
        }
    }

    fn act(&mut self, ui: &mut Ui, a: Act) {
        match a {
            Act::Open => ui.ask(Ask::Open),
            Act::Copy => self.copy(),
            Act::Turn => self.turn(),
            Act::Fit => self.fit(),
            Act::Info => self.info = !self.info,
        }
    }

    /// The picture `by` places on, round the end.
    fn step(&self, ui: &mut Ui, by: i64) {
        if self.count > 1 {
            let n = i64::from(self.count);
            self.show(ui, (i64::from(self.index) + by).rem_euclid(n) as u32);
        }
    }

    fn show(&self, ui: &mut Ui, i: u32) {
        if i != self.index {
            ui.ask(Ask::Show(i));
        }
    }

    fn keys(&mut self, ui: &mut Ui, p: &Places) {
        for k in ui.keys() {
            match k {
                Key::Left | Key::PageUp => self.step(ui, -1),
                Key::Right | Key::PageDown | Key::Char(' ') => self.step(ui, 1),
                Key::Home if self.count > 0 => self.show(ui, 0),
                Key::End if self.count > 0 => self.show(ui, self.count - 1),
                Key::Up | Key::Char('+' | '=') => self.zoom_step(p.room, true, (0, 0)),
                Key::Down | Key::Char('-') => self.zoom_step(p.room, false, (0, 0)),
                Key::Char('0') => self.fit(),
                Key::Char('1') => self.zoom_to(p.room, FULL, (0, 0)),
                Key::Char('r' | 'R') => self.turn(),
                Key::Char('i' | 'I') => self.info = !self.info,
                Key::Ctrl('c') => self.copy(),
                Key::Ctrl('o') => ui.ask(Ask::Open),
                Key::Escape => self.info = false,
                _ => {}
            }
        }
    }

    /// The picture itself, moved and zoomed with the mouse.
    fn draw_view(&mut self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        ui.canvas().fill(p.view, t.deep);
        let (view, room) = (p.view, p.room);
        // While it fits, its middle is that of the place left by the
        // buttons; larger, that of the view.
        let zoom = self.zoom_now(room);
        let Showing::Picture(pic) = &self.showing else {
            return self.draw_word(ui, p);
        };
        let (w, h) = (sized(pic.w, zoom), sized(pic.h, zoom));
        let fits = (w <= room.w, h <= room.h);
        let middle = (
            view.w / 2,
            if fits.1 {
                room.y + room.h / 2
            } else {
                view.h / 2
            },
        );
        if let Some(d) = ui.drag(view) {
            if d.start {
                self.held = self.off;
                if d.times == 2 {
                    if self.zoom.is_some() || zoom == FULL {
                        self.fit();
                    } else {
                        self.zoom_to(room, FULL, (d.from.0 - middle.0, d.from.1 - middle.1));
                    }
                    self.held = self.off;
                }
            }
            if d.to != d.from && d.times == 1 {
                self.off = (
                    self.held.0 + d.to.0 - d.from.0,
                    self.held.1 + d.to.1 - d.from.1,
                );
            }
        }
        let turned = ui.wheel(view);
        if turned != 0
            && let Some((x, y)) = ui.mouse()
        {
            for _ in 0..turned.abs().min(8) {
                self.zoom_step(room, turned < 0, (x - middle.0, y - middle.1));
            }
        }
        let zoom = self.zoom_now(room);
        let Showing::Picture(pic) = &self.showing else {
            return;
        };
        let (w, h) = (sized(pic.w, zoom), sized(pic.h, zoom));
        // It cannot be dragged out of the view, nor at all where it fits.
        let limit = |size: i32, room: i32, all: i32| {
            if size <= room {
                0
            } else {
                (size - all).max(0) / 2 + (all - room) / 2
            }
        };
        let (mx, my) = (limit(w, room.w, view.w), limit(h, room.h, view.h));
        self.off = (self.off.0.clamp(-mx, mx), self.off.1.clamp(-my, my));
        let at = Rect::new(
            middle.0 + self.off.0 - w / 2,
            middle.1 + self.off.1 - h / 2,
            w,
            h,
        );
        let seen = at.intersect(&view);
        if seen.is_empty() {
            return;
        }
        let shown = Shown {
            zoom,
            x: seen.x - at.x,
            y: seen.y - at.y,
            w: seen.w,
            h: seen.h,
        };
        let same = matches!(&self.drawn, Some((s, back, _)) if *s == shown && *back == t.deep);
        if !same {
            let px = scale::draw(pic, shown, t.deep);
            self.drawn = Some((shown, t.deep, px));
        }
        let c = ui.canvas();
        if w <= room.w && h <= room.h {
            c.shadow(at, 2, 18, 5, 70);
        }
        if let Some((_, _, px)) = &self.drawn {
            blit(c, seen, px);
        }
    }

    /// What is said where there is no picture.
    fn draw_word(&self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        let (word, open) = match self.showing {
            Showing::Nothing => (ui.tr("No picture is open", "لا توجد صورة مفتوحة"), true),
            Showing::Failed(why) => (
                match why {
                    Why::Unread => ui.tr("The file could not be read", "تعذرت قراءة الملف"),
                    Why::NotAPicture => ui.tr(
                        "Not a PNG, JPEG or BMP picture",
                        "ليست صورة PNG أو JPEG أو BMP",
                    ),
                    Why::TooLarge => {
                        ui.tr("The picture is too large to show", "الصورة أكبر من أن تُعرض")
                    }
                    Why::Unsupported => ui.tr(
                        "This kind of picture is not read yet",
                        "هذا النوع من الصور لا يُقرأ بعد",
                    ),
                    Why::Broken => ui.tr("The file is damaged", "الملف تالف"),
                },
                false,
            ),
            _ => (ui.tr("Opening…", "تُفتح…"), false),
        };
        let mid = p.room.y + p.room.h / 2;
        let line = Rect::new(12, mid - if open { 34 } else { 12 }, p.view.w - 24, 24);
        ui.text_color(line, word, Style::Body, Align::Center, t.soft);
        if open {
            let label = ui.tr("Open a picture", "فتح صورة");
            let w = label_width(Style::Strong, label) + 40;
            let b = Rect::new((p.view.w - w) / 2, mid + 6, w, 38);
            if ui.accent_button(b, label) {
                ui.ask(Ask::Open);
            }
        }
    }

    /// The buttons over the picture. Their order is the same in both
    /// languages, as in the design: left is back.
    fn pill(p: &Places) -> (Rect, i32) {
        let b = if p.tight { 33 } else { 38 };
        let zoom = 58;
        let last = if p.few { 1 } else { 3 };
        let buttons = 5 + last;
        let seps = if p.tight { 0 } else { 2 };
        let gaps = buttons + seps;
        let w = 14 + buttons * b + zoom + seps * 13 + gaps * 4;
        let h = 52;
        let bottom = if p.few { 8 } else { 16 };
        let r = Rect::new((p.view.w - w) / 2, p.view.h - bottom - h, w, h);
        (r, b)
    }

    fn draw_pill(&mut self, ui: &mut Ui, p: &Places) {
        if matches!(self.showing, Showing::Nothing) {
            return;
        }
        let t = *ui.theme();
        let (r, b) = Self::pill(p);
        let c = ui.canvas();
        c.shadow(r, 16, 16, 6, 60);
        c.round_rect(r, 16, t.bg, 255);
        c.round_outline(r, 16, t.edge, t.edge_alpha);
        let mut x = r.x + 7;
        let mut next = |w: i32| {
            let at = Rect::new(x, r.y + 8, w, 36);
            x += w + 4;
            at
        };
        let sep = |ui: &mut Ui, at: Rect| {
            ui.canvas()
                .shade(Rect::new(at.x + 6, at.y + 7, 1, 22), t.edge, t.edge_alpha);
        };
        let here = matches!(self.showing, Showing::Picture(_));
        let look = |on: bool| if on { Look::Plain } else { Look::Off };
        if ui.tool(next(b), Sign::Prev, "", look(self.count > 1)) {
            self.step(ui, -1);
        }
        if ui.tool(next(b), Sign::Next, "", look(self.count > 1)) {
            self.step(ui, 1);
        }
        if !p.tight {
            sep(ui, next(13));
        }
        if ui.tool(next(b), Sign::Minus, "", look(here)) {
            self.zoom_step(p.room, false, (0, 0));
        }
        let at = next(58);
        let zoom = format!("{}%", (self.zoom_now(p.room) + 5) / 10);
        // A click on the number shows the picture at its real size.
        if ui.touch(at).clicked && here {
            self.zoom_to(p.room, FULL, (0, 0));
        }
        ui.text_color(at, &zoom, Style::Body, Align::Center, t.soft);
        if ui.tool(next(b), Sign::Plus, "", look(here)) {
            self.zoom_step(p.room, true, (0, 0));
        }
        let fit = if self.zoom.is_none() && here {
            Look::On
        } else {
            look(here)
        };
        if ui.tool(next(b), Sign::Fit, "", fit) {
            self.fit();
        }
        if !p.tight {
            sep(ui, next(13));
        }
        if p.few {
            let on = if self.menu.is_open() {
                Look::On
            } else {
                Look::Plain
            };
            let at = next(b);
            if ui.tool(at, Sign::More, "", on) {
                // Above the buttons; the menu keeps itself in the window.
                let x = if ui.arabic() { at.x + 236 } else { at.x };
                self.menu.open(x, r.y - 196);
            }
        } else {
            if ui.tool(next(b), Sign::Turn, "", look(here)) {
                self.turn();
            }
            if ui.tool(next(b), Sign::Copy, "", look(here)) {
                self.copy();
            }
            let on = if self.info { Look::On } else { look(here) };
            if ui.tool(next(b), Sign::Info, "", on) {
                self.info = !self.info;
            }
        }
    }

    /// The pictures beside this one, this one in the middle when there are
    /// more than fit.
    fn draw_film(&mut self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        if p.film.h == 0 {
            self.seen = (0, 0);
            return;
        }
        ui.canvas().shade(
            Rect::new(0, p.film.y, p.film.w, 1),
            t.edge,
            t.edge_alpha / 2,
        );
        let (w, h) = p.small;
        let fits = ((p.film.w - 16) / (w + 8)).max(1) as u32;
        let n = fits.min(self.count);
        let first = self
            .index
            .saturating_sub(n / 2)
            .min(self.count.saturating_sub(n));
        self.seen = (first, first + n);
        let all = n as i32 * (w + 8) - 8;
        let turned = ui.wheel(p.film);
        if turned != 0 {
            self.step(ui, i64::from(turned.signum()));
        }
        let radius = if w < 60 { 6 } else { 8 };
        for i in first..first + n {
            let r = Rect::new(
                (p.film.w - all) / 2 + (i - first) as i32 * (w + 8),
                p.film.y + (p.film.h - h) / 2,
                w,
                h,
            );
            let touch = ui.touch(r);
            let on = i == self.index;
            let c = ui.canvas();
            c.round_rect(r, radius, t.card, 255);
            if let Some(Some(s)) = self.small.get(&i) {
                let mut px = scale::cover(s, w, h, t.card);
                if !on {
                    let keep = if touch.hover { 40 } else { 97 };
                    for q in &mut px {
                        *q = blend(*q, t.bg, keep);
                    }
                }
                rounded(c, r, radius, &px);
            }
            if on {
                for k in [2, 3] {
                    c.round_outline(r.grow(k), radius + k, t.accent, 255);
                }
            }
            if touch.clicked {
                self.show(ui, i);
            }
        }
    }

    fn draw_foot(&self, ui: &mut Ui, p: &Places) {
        let t = *ui.theme();
        let f = p.foot;
        ui.canvas()
            .shade(Rect::new(0, f.y, f.w, 1), t.edge, t.edge_alpha / 2);
        let rtl = ui.arabic();
        let mut near = 16;
        let mut put = |ui: &mut Ui, s: &str, end: bool| {
            let w = label_width(Style::Small, s);
            let from = if end { f.w - 16 - w } else { near };
            let x = if rtl { f.w - from - w } else { from };
            let y = f.y + (f.h - line_height(Style::Small)) / 2;
            ui.canvas().label(Style::Small, x, y, s, t.muted);
            if !end {
                near += w + 20;
            }
        };
        if let Showing::Picture(pic) = &self.showing {
            put(ui, &dimensions(pic), false);
        }
        if self.bytes > 0 {
            put(ui, &size_text(self.bytes, rtl), false);
        }
        if self.cut && !p.tight {
            let s = ui.tr("The file is not complete", "الملف غير مكتمل");
            put(ui, s, false);
        }
        if self.count > 1 {
            let (i, n) = (self.index + 1, self.count);
            let s = if rtl {
                format!("{i} من {n}")
            } else {
                format!("{i} of {n}")
            };
            put(ui, &s, true);
        }
    }

    /// What is known of the file.
    fn draw_info(&self, ui: &mut Ui, p: &Places) {
        let t: Theme = *ui.theme();
        let rtl = ui.arabic();
        let kind = match self.format {
            Some(Format::Png) => "PNG",
            Some(Format::Jpeg) => "JPEG",
            Some(Format::Bmp) => "BMP",
            None => "?",
        };
        let size = match &self.showing {
            Showing::Picture(pic) => dimensions(pic),
            _ => String::from("?"),
        };
        let rows = [
            (ui.tr("Name", "الاسم"), self.name.clone()),
            (ui.tr("Kind", "النوع"), kind.into()),
            (ui.tr("Pixels", "النقاط"), size),
            (ui.tr("File", "الملف"), size_text(self.bytes, rtl)),
        ];
        let w = 280.min(p.view.w - 20);
        let h = rows.len() as i32 * 28 + 24;
        let y = (Self::pill(p).0.y - h - 10).max(6);
        let r = Rect::new((p.view.w - w) / 2, y, w, h);
        let c = ui.canvas();
        c.shadow(r, 14, 16, 6, 60);
        c.round_rect(r, 14, t.bg, 255);
        c.round_outline(r, 14, t.edge, t.edge_alpha);
        for (i, (what, value)) in rows.iter().enumerate() {
            let y = r.y + 12 + i as i32 * 28;
            let (a, b) = (
                Rect::new(r.x + 16, y, 70, 28),
                Rect::new(r.x + 90, y, r.w - 106, 28),
            );
            // From the side the language begins at.
            let mirror = |q: Rect| Rect::new(2 * r.x + r.w - q.x - q.w, q.y, q.w, q.h);
            let (a, b, side) = if rtl {
                (mirror(a), mirror(b), Align::Right)
            } else {
                (a, b, Align::Left)
            };
            ui.text_color(a, what, Style::Small, side, t.muted);
            ui.text_color(b, value, Style::Body, side, t.text);
        }
    }

    /// The next one of the strip to ask for: the nearest first.
    fn wanted(&self) -> Option<u32> {
        (self.seen.0..self.seen.1)
            .filter(|i| !self.small.contains_key(i))
            .min_by_key(|i| i.abs_diff(self.index))
    }
}

fn thumb(p: &Pixels) -> Pixels {
    let (w, h) = THUMB;
    let px = scale::cover(p, w, h, 0x808080);
    Pixels {
        w,
        h,
        px: px.into_iter().map(|q| q | 0xff00_0000).collect(),
    }
}

fn dimensions(p: &Pixels) -> String {
    format!("{} × {}", p.w, p.h)
}

fn size_text(n: usize, arabic: bool) -> String {
    let (unit, div) = match (n, arabic) {
        (..1_000_000, false) => ("KB", 1000),
        (..1_000_000, true) => ("كيلوبايت", 1000),
        (_, false) => ("MB", 1_000_000),
        (_, true) => ("ميغابايت", 1_000_000),
    };
    let tenths = n.div_ceil(div / 10).max(1);
    if tenths % 10 == 0 || tenths >= 1000 {
        format!("{} {unit}", tenths / 10)
    } else {
        format!("{}.{} {unit}", tenths / 10, tenths % 10)
    }
}

/// Put `px` (as many as `r` has) in `r`.
fn blit(c: &mut sefar_sdk::Canvas, r: Rect, px: &[u32]) {
    let v = r.intersect(&c.clip);
    for y in v.y..v.y + v.h {
        let from = ((y - r.y) * r.w + v.x - r.x) as usize;
        let to = (y * c.w + v.x) as usize;
        c.px[to..to + v.w as usize].copy_from_slice(&px[from..from + v.w as usize]);
    }
}

/// The same, with round corners.
fn rounded(c: &mut sefar_sdk::Canvas, r: Rect, radius: i32, px: &[u32]) {
    for y in 0..r.h {
        // How far the corner cuts into this row, in quarters of a pixel.
        let d = (radius - y).max(y - r.h + 1 + radius).max(0) * 4 - 2;
        let q = radius * 4;
        let cut = if d > 0 {
            q - sefar_sdk::gui::isqrt((q * q - d * d).max(0) as u32) as i32
        } else {
            0
        };
        for x in 0..r.w {
            let edge = x.min(r.w - 1 - x) * 4 + 4 - cut;
            let a = (edge * 64).clamp(0, 255) as u32;
            c.mix(r.x + x, r.y + y, px[(y * r.w + x) as usize], a);
        }
    }
}

impl App for Viewer {
    fn min_size(&self) -> Option<(i32, i32)> {
        Some(LEAST)
    }

    fn draw(&mut self, ui: &mut Ui) {
        ui.clear();
        let acts = [Act::Open, Act::Copy, Act::Turn, Act::Fit, Act::Info];
        let here = matches!(self.showing, Showing::Picture(_));
        let items = [
            Item::new(Sign::Open, ui.tr("Open…", "فتح…"), "Ctrl O"),
            Item::new(Sign::Copy, ui.tr("Copy", "نسخ"), "Ctrl C").enabled(here),
            Item::new(Sign::Turn, ui.tr("Turn", "تدوير"), "R").enabled(here),
            Item::new(Sign::Fit, ui.tr("Fit the window", "بحجم النافذة"), "0").enabled(here),
            Item::new(Sign::Info, ui.tr("About the picture", "عن الصورة"), "I").enabled(here),
        ];
        if let Some(i) = self.menu.take(ui, &items) {
            self.act(ui, acts[i]);
        }
        let p = places(ui.width(), ui.height(), self.count);
        ui.hold(self.menu.is_open());
        self.keys(ui, &p);
        if let Some((x, y)) = ui.right_click(p.view) {
            self.menu.open(x, y);
        }
        // The buttons lie over the picture: their clicks are not for it.
        let (pill, _) = Self::pill(&p);
        let over = ui.mouse().is_some_and(|(x, y)| pill.contains(x, y));
        ui.hold(self.menu.is_open() || over && !matches!(self.showing, Showing::Nothing));
        self.draw_view(ui, &p);
        ui.hold(self.menu.is_open());
        self.draw_pill(ui, &p);
        self.draw_film(ui, &p);
        self.draw_foot(ui, &p);
        if self.info && here {
            self.draw_info(ui, &p);
        }
        ui.hold(false);
        self.menu.draw(ui, &items);
        if let Copying::Made(png) = &mut self.copy {
            ui.ask(Ask::Copy(png.take()));
            self.copy = Copying::No;
        }
        // One at a time, and only while the picture itself is there.
        if here
            && self.peeking.is_none()
            && let Some(i) = self.wanted()
        {
            self.peeking = Some(i);
            ui.ask(Ask::Peek(i));
        }
    }

    fn given(&mut self, g: Given) {
        match g {
            Given::Document(d) => {
                // Another folder: its pictures are others.
                let same = d.count == self.count
                    && self.name != d.name
                    && d.index != self.index
                    && !matches!(self.showing, Showing::Nothing);
                if !same {
                    self.small.clear();
                    self.peeking = None;
                    self.peeked = None;
                }
                self.name = d.name;
                self.index = d.index;
                self.count = d.count;
                self.cut = false;
                self.format = None;
                self.drawn = None;
                self.bytes = d.data.as_ref().map_or(0, Vec::len);
                self.showing = match d.data {
                    Some(data) => Showing::Reading(data),
                    None => Showing::Failed(Why::Unread),
                };
                self.fit();
            }
            Given::Peek(i, data) => {
                if self.peeking == Some(i) {
                    self.peeked = Some((i, data.unwrap_or_default()));
                }
            }
            Given::Saved(..) => {}
        }
    }

    fn work(&mut self) -> bool {
        if let Showing::Reading(data) = &mut self.showing {
            let data = core::mem::take(data);
            self.read(data);
            return true;
        }
        if matches!(self.copy, Copying::Asked) {
            // More pixels than this never fit, and cost much memory.
            let png = match &self.showing {
                Showing::Picture(p) if p.px.len() <= MOST_SMALL as usize => {
                    encode_png_alpha(p.w as u32, p.h as u32, &p.px)
                }
                _ => None,
            };
            self.copy = Copying::Made(png);
            return true;
        }
        if let Some((i, data)) = self.peeked.take() {
            let small = decode(&data, MOST_SMALL).ok().map(|p| {
                thumb(&Pixels {
                    w: p.w as i32,
                    h: p.h as i32,
                    px: p.px,
                })
            });
            self.small.insert(i, small);
            self.peeking = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_fit_in_a_window_of_any_size() {
        for w in (LEAST.0..2000).step_by(7).chain([558, 559, 1097, 1098]) {
            for h in (LEAST.1..1200).step_by(13).chain([313, 314]) {
                for count in [0, 1, 3, 500] {
                    let p = places(w, h, count);
                    let (pill, button) = Viewer::pill(&p);
                    assert!(p.room.w > 0 && p.room.h > 60, "{w} x {h}");
                    assert!(pill.x >= 0 && pill.x + pill.w <= w, "{w} x {h}");
                    assert!(pill.y > 0 && pill.y + pill.h <= p.view.h, "{w} x {h}");
                    assert!(button >= 32, "{w} x {h}");
                    // The buttons leave the picture that fits uncovered, and
                    // the parts below each other fill the window.
                    assert!(p.room.y + p.room.h <= pill.y, "{w} x {h}");
                    assert_eq!(p.view.h, p.film.y);
                    assert_eq!(p.film.y + p.film.h, p.foot.y);
                    assert_eq!(p.foot.y + p.foot.h, h);
                    assert!(p.small.1 <= p.film.h && p.small.0 < w);
                }
            }
        }
    }
}
