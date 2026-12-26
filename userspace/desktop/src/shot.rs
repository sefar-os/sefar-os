// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Taking a picture of the screen. Only the desktop does it, and only
//! after the person pressed "Capture" here: no program can ask for one, and
//! none is told. Never of the lock screen, or while a password or a
//! permission is being asked for. It is saved as PNG in their Pictures.

use crate::documents::Tool;
use crate::shot_view::{self, CardPart, DELAYS, Grab, Mode, PARTS, Part, SMALL, View};
use crate::*;
use alloc::sync::Arc;
use sefar_picture::scale::{Pixels, cover};

/// The first code of `Hit::Shot` for the card, after those of `PARTS`.
const CARD: u8 = 32;
const CARD_PARTS: [CardPart; 4] = [
    CardPart::Copy,
    CardPart::Open,
    CardPart::Delete,
    CardPart::Card,
];
const CANCEL: u8 = 64;
/// How long the card stays, unless the pointer is on it.
const CARD_MS: u64 = 6000;

struct Card {
    path: String,
    small: Vec<u32>,
    /// The file, for "Copy".
    png: Arc<[u8]>,
    until: u64,
}

#[derive(Default)]
pub struct Shots {
    /// The choice made last, offered again.
    view: Option<View>,
    /// The person is choosing: the mouse and the keys are for the tool.
    pub open: bool,
    /// The window chosen (`Win::id`).
    window: Option<u64>,
    /// The area as it was, what is held of it, and from where.
    grab: Option<(Rect, Grab, (i32, i32))>,
    /// When to take it, and the seconds left that are shown.
    due: Option<(u64, u64)>,
    card: Option<Card>,
}

impl Shots {
    /// Waiting to take one.
    pub fn counting(&self) -> bool {
        self.due.is_some()
    }

    /// Something of it is on the screen.
    pub fn shown(&self) -> bool {
        self.open || self.due.is_some() || self.card.is_some()
    }
}

impl Ui {
    /// A secret is on the screen, or being typed: no picture is taken.
    fn private_screen(&self) -> bool {
        let page = &self.users_pg.fields;
        let typed = !page[1].is_empty() || !page[3].is_empty();
        self.locked
            || self.gate.is_some()
            || self.consent.is_some()
            || self.wifi_prompt.is_some()
            || self.wins.iter().any(|w| {
                !w.minimized
                    && matches!(&w.app, App::Settings { key, .. } if typed || !key.is_empty())
            })
    }

    fn refuse_shot(&mut self) {
        self.shots.open = false;
        self.shots.due = None;
        let t = self.t(
            "No picture is taken while a password is on the screen",
            "لا تُلتقط صورة وعلى الشاشة كلمة مرور",
        );
        self.say(t.into(), 4000);
    }

    pub fn open_shot(&mut self) {
        self.panel = Panel::None;
        if self.private_screen() {
            return self.refuse_shot();
        }
        let (w, h) = (self.scene.w, self.scene.h);
        let screen = Rect::new(0, 0, w, h);
        let mut v = self
            .shots
            .view
            .filter(|v| v.area.intersect(&screen) == v.area)
            .unwrap_or(View::new(w, h));
        let front = self.focused();
        self.shots.window = front.map(|i| self.wins[i].id);
        v.window = front.map(|i| self.wins[i].r);
        self.shots.view = Some(v);
        self.shots.open = true;
        self.shots.due = None;
        self.shots.card = None;
        self.shots.grab = None;
    }

    /// The mouse moved, or one of its buttons did, while choosing.
    pub fn shot_mouse(&mut self, pressed: bool, right: bool) -> bool {
        let Some(v) = self.shots.view else {
            return false;
        };
        let (w, h) = (self.scene.w, self.scene.h);
        let at = (self.mx, self.my);
        if right {
            self.shots.open = false;
            return true;
        }
        if let Some((start, grab, from)) = self.shots.grab {
            if self.buttons & 1 == 0 {
                self.shots.grab = None;
                return true;
            }
            let area = shot_view::dragged(start, grab, from, at, w, h);
            self.move_area(v, area);
            return false;
        }
        if !pressed {
            return false;
        }
        let part = match self.hit_at(at.0, at.1) {
            Hit::Shot(n) => PARTS.get(n as usize).copied().unwrap_or(Part::Bar),
            _ => Part::Screen,
        };
        let v = self.shots.view.insert(v);
        match part {
            Part::Mode(m) => v.mode = m,
            Part::Delay => v.delay = (v.delay + 1) % DELAYS.len(),
            Part::Pointer => v.pointer = !v.pointer,
            Part::Take => self.start_shot(),
            Part::Close => self.shots.open = false,
            Part::Screen if v.mode == Mode::Area => {
                self.shots.grab = Some((v.area, v.grab_at(at.0, at.1), at));
            }
            Part::Screen if v.mode == Mode::Window => {
                let under = |w: &&Win| !w.minimized && w.r.contains(at.0, at.1);
                if let Some(win) = self.wins.iter().rev().find(under) {
                    v.window = Some(win.r);
                    self.shots.window = Some(win.id);
                }
            }
            Part::Screen | Part::Bar => {}
        }
        true
    }

    fn move_area(&mut self, v: View, area: Rect) {
        if area == v.area {
            return;
        }
        let (w, h, ar) = (self.scene.w, self.scene.h, self.lang == Lang::Ar);
        let new = View { area, ..v };
        self.shots.view = Some(new);
        let changed = shot_view::bounds(&v, ar, w, h).union(&shot_view::bounds(&new, ar, w, h));
        self.invalidate(changed);
    }

    /// A key while choosing: Enter takes it, Esc leaves, the arrows move
    /// the area (faster with Shift).
    pub fn shot_key(&mut self, e: &Event) -> bool {
        let far = if e.c & os::HELD_SHIFT != 0 { 10 } else { 1 };
        let (dx, dy) = match e.b {
            key::ESCAPE => {
                self.shots.open = false;
                return true;
            }
            key::ENTER => {
                self.start_shot();
                return true;
            }
            key::LEFT => (-far, 0),
            key::RIGHT => (far, 0),
            key::UP => (0, -far),
            key::DOWN => (0, far),
            _ => return false,
        };
        if let Some(v) = self.shots.view
            && v.mode == Mode::Area
        {
            let (w, h) = (self.scene.w, self.scene.h);
            let area = shot_view::dragged(v.area, Grab::Whole, (0, 0), (dx, dy), w, h);
            self.move_area(v, area);
        }
        false
    }

    /// "Capture" was pressed.
    fn start_shot(&mut self) {
        let Some(v) = self.shots.view else { return };
        if v.taken(self.scene.w, self.scene.h).is_none() {
            let t = self.t("No window is open", "لا توجد نافذة مفتوحة");
            return self.say(t.into(), 3000);
        }
        self.shots.open = false;
        self.shots.grab = None;
        match u64::from(DELAYS[v.delay % DELAYS.len()]) {
            0 => self.take_shot(v),
            n => self.shots.due = Some((os::uptime_ms() + n * 1000, n)),
        }
    }

    /// Each turn of the main loop: the wait, and the card's end.
    pub fn shot_tick(&mut self, now: u64) -> bool {
        if self.shots.open && self.private_screen() {
            self.refuse_shot();
            return true;
        }
        if let Some((due, shown)) = self.shots.due {
            if now >= due {
                self.shots.due = None;
                if let Some(v) = self.shots.view {
                    self.take_shot(v);
                }
                return true;
            }
            let left = (due - now).div_ceil(1000);
            self.shots.due = Some((due, left));
            if left != shown {
                return true;
            }
        }
        let on_card = matches!(self.hover, Hit::Shot(n) if (CARD..CANCEL).contains(&n));
        if let Some(c) = &mut self.shots.card {
            if on_card {
                c.until = c.until.max(now + 2000);
            } else if now >= c.until {
                self.shots.card = None;
                return true;
            }
        }
        false
    }

    /// Draw the screen without the tool, keep the part chosen, and save it.
    fn take_shot(&mut self, v: View) {
        if self.private_screen() {
            return self.refuse_shot();
        }
        let (w, h) = (self.scene.w, self.scene.h);
        let r = if v.mode == Mode::Window {
            // It may have moved during the wait, or be gone.
            let id = self.shots.window;
            let at = self.wins.iter().position(|w| Some(w.id) == id);
            at.map(|i| {
                self.wins[i].minimized = false;
                let i = self.raise(i);
                self.wins[i].r.intersect(&Rect::new(0, 0, w, h))
            })
        } else {
            v.taken(w, h)
        };
        let Some(r) = r.filter(|r| !r.is_empty()) else {
            let t = self.t("The window is closed", "أُغلقت النافذة");
            return self.say(t.into(), 3000);
        };
        self.shots.card = None;
        self.pill = None;
        self.hover = Hit::Nothing;
        self.render_scene();
        let mut px = Vec::with_capacity((r.w * r.h) as usize);
        for y in r.y..r.y + r.h {
            let row = &self.scene.px[(y * w + r.x) as usize..][..r.w as usize];
            px.extend(row.iter().map(|q| q & 0xff_ffff));
        }
        if v.pointer {
            for (dy, row) in CURSOR.iter().enumerate() {
                for (dx, &c) in row.iter().enumerate() {
                    let (x, y) = (self.mx + dx as i32, self.my + dy as i32);
                    let ink = match c {
                        b'#' => INK,
                        b'o' => WHITE,
                        _ => continue,
                    };
                    if r.contains(x, y) {
                        px[((y - r.y) * r.w + x - r.x) as usize] = ink;
                    }
                }
            }
        }
        let png = sefar_picture::encode_png(r.w as u32, r.h as u32, &px);
        self.as_person();
        let saved = png.and_then(|d| {
            let name = shot_view::file_name(os::local_time());
            let path = files::save_picture(&name, &d).ok()?;
            Some((path, d.into()))
        });
        self.as_system();
        let Some((path, png)) = saved else {
            let t = self.t("The picture could not be saved", "تعذّر حفظ الصورة");
            return self.say(t.into(), 5000);
        };
        os::audit("a picture of the screen was taken and saved");
        // Seen small, over the window's colour.
        for q in &mut px {
            *q |= 0xff00_0000;
        }
        let whole = Pixels { w: r.w, h: r.h, px };
        self.shots.card = Some(Card {
            path,
            png,
            small: cover(&whole, SMALL.0, SMALL.1, palette().window),
            until: os::uptime_ms() + CARD_MS,
        });
    }

    /// A click on the card, or on the wait.
    pub fn shot_click(&mut self, code: u8) {
        if code == CANCEL {
            self.shots.due = None;
            return;
        }
        let Some(part) = code
            .checked_sub(CARD)
            .and_then(|n| CARD_PARTS.get(n as usize))
        else {
            return;
        };
        match part {
            CardPart::Card => {}
            CardPart::Copy => {
                if let Some(png) = self.shots.card.as_ref().map(|c| c.png.clone()) {
                    self.copy_picture(png);
                }
            }
            CardPart::Open => {
                if let Some(c) = self.shots.card.take() {
                    self.open_document(Tool::Images, Some(c.path));
                }
            }
            CardPart::Delete => {
                if let Some(c) = self.shots.card.take() {
                    self.as_person();
                    let gone = files::discard(&c.path);
                    self.as_system();
                    let t = match gone {
                        Ok(()) => self.t("✓Moved to the Trash", "✓نُقلت إلى سلة المهملات"),
                        Err(_) => self.t("The picture was not deleted", "لم تُحذف الصورة"),
                    };
                    self.say(t.into(), 3000);
                }
            }
        }
    }

    pub fn draw_shot(&mut self) {
        let look = shot_view::Look {
            piece: |c, r, radius, piece, lit| {
                let kind = match piece {
                    shot_view::Piece::Bar => panes::Kind::Menu,
                    shot_view::Piece::Button => panes::Kind::Press,
                    _ => panes::Kind::On,
                };
                panes::button(c, r, radius, kind, lit);
            },
            palette: palette(),
            accent: accent(),
            edge: edge(),
            arabic: self.lang == Lang::Ar,
        };
        let over = match self.hover {
            Hit::Shot(n) => Some(n),
            _ => None,
        };
        if let Some(c) = &self.shots.card {
            let word = self.t("Saved in Pictures", "حُفظت في الصور");
            let hover = over
                .and_then(|n| n.checked_sub(CARD))
                .and_then(|n| CARD_PARTS.get(n as usize))
                .copied();
            let hits = shot_view::draw_card(&mut self.scene, &c.small, word, &look, hover);
            for (r, part) in hits {
                let n = CARD_PARTS.iter().position(|p| *p == part).unwrap_or(3);
                self.hit(r, Hit::Shot(CARD + n as u8));
            }
        }
        if let Some((_, left)) = self.shots.due {
            let word = self.t("Capturing in", "الالتقاط بعد");
            let text = format!("{word} {left}");
            let w = label_width(Style::Body, &text) + 44;
            let b = Rect::new((self.scene.w - w) / 2, PILL_Y, w, PILL_H);
            self.scene.shadow(b, PILL_H / 2, 12, 4, 70);
            panes::draw(&mut self.scene, b, PILL_H / 2, panes::Kind::Menu);
            self.scene
                .label(Style::Body, b.x + 22, b.y + 11, &text, palette().text);
            // A click there gives it up.
            self.hit(b, Hit::Shot(CANCEL));
        }
        if self.shots.open
            && let Some(v) = self.shots.view
        {
            let hover = over.and_then(|n| PARTS.get(n as usize)).copied();
            for (r, part) in shot_view::draw(&mut self.scene, &v, &look, hover) {
                let n = PARTS.iter().position(|p| *p == part);
                let hit = match n {
                    Some(n) if part != Part::Screen => Hit::Shot(n as u8),
                    _ => Hit::Nothing,
                };
                self.hit(r, hit);
            }
        }
    }
}
