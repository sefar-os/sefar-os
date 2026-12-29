// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The pieces the desktop is made of (docs/design/glass-2): glass for what
//! floats or leads somewhere (the top bar, the dock, menus, a window's side),
//! never glass on glass, and plain colours for all that is read or pressed.
//! The numbers are those of `NEW` in docs/design/glass-2/src/page.js.
//!
//! Glass shows the wallpaper, never the windows under it, so a piece that
//! stays where it is always looks the same: what is drawn a second time is
//! kept, and copied from then on.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use gui::glass::{Behind, Pane, Rim, Sun, mix, saturate};
use gui::look::{self, Look};
use gui::{Canvas, Rect};
use libsefar::thread::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bar,
    Dock,
    Menu,
    /// The side of a window, from its top to its foot.
    Side,
    Field,
    Panel,
    Pass,
    Term,
    Ask,
    Warn,
    Bad,
    Ctl,
    /// A tool that stands on the page itself: raised, with a shadow.
    Pill,
    /// The chosen one of a few choices.
    Thumb,
    On,
    Close,
    Minimize,
    Maximize,
    Press,
    Go,
    Stop,
    Blue,
    Violet,
    Orange,
    Red,
}

/// The numbers of a kind: the rim's width and depth, how much the tint
/// covers in the middle (dark, light; percent), the tint (dark, light), how
/// much of that is left at the edge (dark, light; percent).
struct Glass {
    band: i32,
    thick: i32,
    cover: [u32; 2],
    tint: [u32; 2],
    edge: [u32; 2],
    /// The strength of the light on its rim, in percent.
    calm: u32,
    lamp: bool,
}

/// A piece that is not glass: its colour (dark, light), how much it covers
/// (0 to 255), and how strong the line round it is.
struct Flat {
    color: [u32; 2],
    alpha: [u32; 2],
    line: [u32; 2],
}

enum Make {
    Glass(Glass),
    Flat(Flat),
}

const W: u32 = 0xF7F9FC;
const THIN: [u32; 2] = [22, 22];
const RIMMED: [u32; 2] = [22, 62];
/// What a plain piece is shaded with: white in the dark, ink in the light.
const EDGE: [u32; 2] = [0xFFFFFF, 0x0F1724];

const fn glass(
    band: i32,
    thick: i32,
    cover: [u32; 2],
    tint: [u32; 2],
    edge: [u32; 2],
    calm: u32,
) -> Make {
    Make::Glass(Glass {
        band,
        thick,
        cover,
        tint,
        edge,
        calm,
        lamp: false,
    })
}

const fn flat(color: [u32; 2], alpha: [u32; 2], line: [u32; 2]) -> Make {
    Make::Flat(Flat { color, alpha, line })
}

const fn solid(color: [u32; 2]) -> Make {
    flat(color, [255; 2], [0; 2])
}

impl Kind {
    fn make(self) -> Make {
        match self {
            Kind::Bar => glass(2, 4, [44, 56], [0x111924, W], RIMMED, 35),
            Kind::Dock => glass(6, 18, [42, 44], [0x344058, W], THIN, 60),
            Kind::Menu => glass(2, 4, [84, 84], [0x222630, 0xFAFBFD], THIN, 60),
            Kind::Side => glass(1, 0, [80, 80], [0x1E222B, 0xF0F2F6], [100, 100], 0),
            Kind::Field => glass(3, 8, [52, 68], [0x111924, W], RIMMED, 60),
            Kind::Ask => match glass(4, 12, [84, 86], [0x222630, 0xFAFBFD], THIN, 80) {
                Make::Glass(g) => Make::Glass(Glass { lamp: true, ..g }),
                flat => flat,
            },
            Kind::Panel => solid([look::DARK.card, look::LIGHT.card]),
            Kind::Term => flat(
                [look::DARK.terminal, look::LIGHT.terminal],
                [255; 2],
                [26, 30],
            ),
            Kind::Pass => flat([0x2B303B, 0xFFFFFF], [255; 2], [44, 58]),
            Kind::Ctl => flat(EDGE, [22, 18], [0; 2]),
            Kind::Press => flat(EDGE, [34, 24], [0; 2]),
            Kind::Pill => flat([0xFFFFFF; 2], [23, 242], [28, 26]),
            Kind::Thumb => solid([0x5A606D, 0xFFFFFF]),
            Kind::On => solid([on_tint(false), on_tint(true)]),
            Kind::Go => solid([0x147052; 2]),
            Kind::Stop => solid([0xB02236; 2]),
            Kind::Close => solid([look::CLOSE; 2]),
            Kind::Minimize => solid([look::MINIMIZE; 2]),
            Kind::Maximize => solid([look::MAXIMIZE; 2]),
            Kind::Warn => solid([0x4A3216, 0xFFECD0]),
            Kind::Bad => solid([0x5C1624, 0xFFDEE2]),
            Kind::Blue => solid([0x1E3A6C, 0xD8E6FC]),
            Kind::Violet => solid([0x3E2A6C, 0xE8DEFC]),
            Kind::Orange => solid([0x5E3218, 0xFCE6D2]),
            Kind::Red => solid([0x5E1C2A, 0xFCDDE1]),
        }
    }

    /// The colour that stands for it where there is no glass.
    fn color(self) -> u32 {
        let n = usize::from(crate::theme::is_light());
        match self.make() {
            Make::Glass(g) => g.tint[n],
            Make::Flat(f) => f.color[n],
        }
    }
}

/// The accent under white text: as dark as the text needs (4.5 to 1).
fn on_tint(light: bool) -> u32 {
    let a = crate::theme::chosen_accent();
    if a == look::Accent::Blue.color() {
        return if light { 0x245AB2 } else { 0x2164CA };
    }
    let ch = |s: u32| a >> s & 255;
    let shine = (ch(16).pow(2) * 218 + ch(8).pow(2) * 732 + ch(0).pow(2) * 74) >> 10;
    // The square root of 0.17 / shine, in 1/256.
    let k = (11_000 * 65_536 / shine.max(1) as u64).isqrt().min(230) as u32;
    let k = if light { k * 15 / 16 } else { k };
    ((ch(16) * k) >> 8) << 16 | ((ch(8) * k) >> 8) << 8 | (ch(0) * k) >> 8
}

/// A piece kept: where it is, and where its pixels start in the store. The
/// top byte of a pixel says how much of what is under it shows (0: none).
struct Kept {
    key: Key,
    area: Rect,
    at: usize,
    /// The frame that showed it last.
    last: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    r: Rect,
    radius: i32,
    kind: Kind,
}

struct State {
    soft: Canvas,
    frost: Canvas,
    store: Canvas,
    used: usize,
    frame: u32,
    kept: Vec<Kept>,
    /// Pieces drawn once: a second time keeps them.
    seen: [Option<Key>; 64],
    next: usize,
    rims: Vec<(i32, i32, Rim)>,
    look: Look,
    sun: Sun,
    /// The lock screen: what is behind is the blurred picture itself.
    cloth: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static PRESSED: AtomicBool = AtomicBool::new(false);

/// Whether the left button is down: a piece under the pointer shows it.
pub fn set_pressed(on: bool) {
    PRESSED.store(on, Relaxed);
}

impl State {
    fn new(w: i32, h: i32, look: Look) -> Option<State> {
        Some(State {
            soft: Canvas::new(w, h)?,
            frost: Canvas::new(w, h)?,
            store: Canvas::new(w, h * 3)?,
            used: 0,
            frame: 0,
            kept: Vec::new(),
            seen: [None; 64],
            next: 0,
            rims: Vec::new(),
            look,
            sun: Sun::at(600),
            cloth: false,
        })
    }

    fn forget(&mut self) {
        self.used = 0;
        self.kept.clear();
        self.seen = [None; 64];
    }

    /// Room for `size` more pixels in the store. When it is full, what the
    /// last frames did not show goes. False: all of it is on the screen, and
    /// throwing it out would only have it worked out again next frame.
    fn make_room(&mut self, size: usize) -> bool {
        if self.used + size <= self.store.px.len() {
            return true;
        }
        let (now, mut to) = (self.frame, 0);
        let px = &mut *self.store.px;
        self.kept.retain_mut(|e| {
            if now.wrapping_sub(e.last) > 8 {
                return false;
            }
            let len = (e.area.w * e.area.h) as usize;
            px.copy_within(e.at..e.at + len, to);
            e.at = to;
            to += len;
            true
        });
        self.used = to;
        self.used + size <= self.store.px.len()
    }

    fn release(self) {
        for c in [self.soft, self.frost, self.store] {
            crate::blt::release_pixels(c.px);
        }
    }

    /// How much of the tint covers, from the percent it has by default: as
    /// the page's `through`, never clearer than text can stand.
    fn cover(&self, percent: u32) -> u32 {
        if !self.look.glass {
            return 256;
        }
        let more = 25 * (2 + self.look.clarity.min(look::CLARITY_MAX) as u32);
        let more = more.min(if self.look.light { 120 } else { 135 });
        256 - ((100 - percent) * more * 256 / 10_000).min(256)
    }

    fn rim(&mut self, band: i32, thick: i32) -> usize {
        if let Some(i) = self.rims.iter().position(|r| (r.0, r.1) == (band, thick)) {
            return i;
        }
        self.rims.push((band, thick, Rim::new(band, thick)));
        self.rims.len() - 1
    }

    fn draw(&mut self, s: &mut Canvas, k: Key, g: &Glass) {
        if (s.w, s.h) != (self.soft.w, self.soft.h) {
            return s.round_rect(k.r, k.radius, k.kind.color(), 255);
        }
        // Only a strip of it shows, and nothing in it bends: quick anyway.
        if k.kind == Kind::Side {
            return self.straight(s, k, g);
        }
        if let Some(i) = self.kept.iter().position(|e| e.key == k) {
            self.kept[i].last = self.frame;
            return self.copy(s, i);
        }
        let screen = Rect::new(0, 0, s.w, s.h);
        let area = k.r.intersect(&screen);
        let size = (area.w * area.h) as usize;
        if self.seen.contains(&Some(k)) && self.make_room(size) {
            let at = self.used;
            self.used += size;
            self.paint(k, g, area, at);
            self.kept.push(Kept {
                key: k,
                area,
                at,
                last: self.frame,
            });
            let i = self.kept.len() - 1;
            return self.copy(s, i);
        }
        self.seen[self.next] = Some(k);
        self.next = (self.next + 1) % self.seen.len();
        self.straight(s, k, g);
    }

    /// The pane for `k`, ready to draw, with the picture behind it.
    fn pane(&mut self, k: Key, g: &Glass) -> (Pane<'_>, Behind<'_>) {
        let (light, on) = (self.look.light, self.look.glass);
        let n = usize::from(light);
        let i = if on {
            self.rim(g.band, g.thick)
        } else {
            self.rim(2, 0)
        };
        let cover = self.cover(g.cover[n]);
        let (w, h) = (self.soft.w, self.soft.h);
        let pane = Pane {
            r: k.r,
            radius: k.radius,
            rim: &self.rims[i].2,
            tint: g.tint[n],
            cover,
            edge_cover: if on { cover * g.edge[n] / 100 } else { 256 },
            sun: if g.lamp {
                Sun::above(0xFFB052)
            } else {
                self.sun
            },
            calm: g.calm * 256 / 100,
            light,
        };
        let body = &*self.frost.px;
        let soft = if self.cloth {
            &*self.frost.px
        } else {
            &*self.soft.px
        };
        (pane, Behind { soft, body, w, h })
    }

    /// Work the whole piece out into the store.
    fn paint(&mut self, k: Key, g: &Glass, area: Rect, at: usize) {
        let len = (area.w * area.h) as usize;
        // The store leaves `self` while the pane borrows the rest of it.
        let store = core::mem::take(&mut self.store.px);
        let out = core::cell::RefCell::new(&mut store[at..at + len]);
        out.borrow_mut().fill(255 << 24);
        let i = |x: i32, y: i32| ((y - area.y) * area.w + x - area.x) as usize;
        {
            let (p, b) = self.pane(k, g);
            p.draw(
                &b,
                area,
                |x, y, c, a| out.borrow_mut()[i(x, y)] = c | (255 - a.min(255)) << 24,
                |y, from, to| {
                    let n = i(from, y);
                    let to_px = &mut out.borrow_mut()[n..n + (to - from) as usize];
                    let src = &b.body[(y * b.w + from) as usize..];
                    for (d, &c) in to_px.iter_mut().zip(src) {
                        *d = mix(c, p.tint, p.cover);
                    }
                },
            );
        }
        self.store.px = store;
    }

    /// Draw it on the scene, only what the clip shows.
    fn straight(&mut self, s: &mut Canvas, k: Key, g: &Glass) {
        let (p, b) = self.pane(k, g);
        let (clip, w) = (s.clip, s.w);
        let px = core::cell::RefCell::new(&mut *s.px);
        p.draw(
            &b,
            clip,
            |x, y, c, a| {
                let d = &mut px.borrow_mut()[(y * w + x) as usize];
                *d = if a >= 256 { c } else { mix(*d, c, a) };
            },
            |y, from, to| {
                let i = (y * w + from) as usize;
                let n = (to - from) as usize;
                let row = &mut px.borrow_mut()[i..i + n];
                for (d, &c) in row.iter_mut().zip(&b.body[i..i + n]) {
                    *d = mix(c, p.tint, p.cover);
                }
            },
        );
    }

    fn copy(&self, s: &mut Canvas, i: usize) {
        let e = &self.kept[i];
        let v = e.area.intersect(&s.clip);
        let (r, rad) = (e.key.r, e.key.radius);
        for y in v.y..v.y + v.h {
            let from = e.at + ((y - e.area.y) * e.area.w + v.x - e.area.x) as usize;
            let src = &self.store.px[from..from + v.w as usize];
            let to = (y * s.w + v.x) as usize;
            let dst = &mut s.px[to..to + v.w as usize];
            if y >= r.y + rad && y < r.y + r.h - rad {
                dst.copy_from_slice(src);
                continue;
            }
            for (d, &c) in dst.iter_mut().zip(src) {
                *d = match c >> 24 {
                    0 => c,
                    255 => continue,
                    t => mix(c & 0xFFFFFF, *d, t),
                };
            }
        }
    }
}

/// A frame begins: what the last ones showed is worth keeping.
pub fn next_frame() {
    if let Some(g) = STATE.lock().as_mut() {
        g.frame = g.frame.wrapping_add(1);
    }
}

/// Release glass buffers until the display wakes.
pub fn release_cache() {
    if let Some(state) = STATE.lock().take() {
        state.release();
    }
}

/// The wallpaper, the theme or the size changed: work out what the glass
/// shows of it. False with no memory for it (nothing is glass then).
pub fn set_picture(bg: &Canvas, tmp: &mut Canvas, look: Look) -> bool {
    let mut state = STATE.lock();
    if state
        .as_ref()
        .is_some_and(|s| (s.soft.w, s.soft.h) != (bg.w, bg.h))
        && let Some(old) = state.take()
    {
        old.release();
    }
    if state.is_none() {
        *state = State::new(bg.w, bg.h, look);
    }
    let Some(g) = state.as_mut() else {
        return false;
    };
    // Colours seen through glass are a little stronger.
    let k = if look.light { 287 } else { 333 };
    for (d, &c) in g.soft.px.iter_mut().zip(bg.px.iter()) {
        *d = saturate(c, k);
    }
    g.frost.copy_from(&g.soft);
    g.frost.blur(tmp, 16, 3);
    g.soft.blur(tmp, 1, 3);
    g.look = look;
    g.sun = sun_now(&look);
    g.forget();
    true
}

/// The choices changed, but not the wallpaper's colours.
pub fn set_look(look: Look) {
    if let Some(g) = STATE.lock().as_mut() {
        g.look = look;
        g.sun = sun_now(&look);
        g.forget();
    }
}

fn sun_now(look: &Look) -> Sun {
    if !look.daylight {
        return Sun::at(600);
    }
    let t = libsefar::local_time();
    // Ten minutes at a time: the rims are worked out anew at each step.
    Sun::at((t.3 as i32 * 60 + t.4 as i32) / 10 * 10)
}

/// Move the light with the hour. True when the screen should be redrawn.
pub fn follow_sun() -> bool {
    let mut state = STATE.lock();
    let Some(g) = state.as_mut() else {
        return false;
    };
    let sun = sun_now(&g.look);
    if g.sun == sun {
        return false;
    }
    g.sun = sun;
    g.forget();
    true
}

/// Behind the glass is the blurred wallpaper (the lock screen), or the
/// wallpaper itself.
pub fn set_cloth(on: bool) {
    if let Some(g) = STATE.lock().as_mut()
        && g.cloth != on
    {
        g.cloth = on;
        g.forget();
    }
}

/// Fill the clip with the blurred wallpaper (behind the lock screen).
pub fn cloth(s: &mut Canvas, bg: &Canvas) {
    let _wallpaper = gui::timing::within(gui::timing::Part::Wallpaper);
    let clip = s.clip;
    match STATE.lock().as_ref() {
        Some(g) if (g.frost.w, g.frost.h) == (s.w, s.h) => s.copy_rect(&g.frost, clip),
        _ => s.copy_rect(bg, clip),
    }
}

/// Draw a piece.
pub fn draw(s: &mut Canvas, r: Rect, radius: i32, kind: Kind) {
    let _glass = gui::timing::within(gui::timing::Part::Glass);
    let radius = radius.min(r.w / 2).min(r.h / 2).max(0);
    if r.intersect(&s.clip).is_empty() {
        return;
    }
    let g = match kind.make() {
        Make::Glass(g) => g,
        Make::Flat(f) => {
            let n = usize::from(crate::theme::is_light());
            s.round_rect(r, radius, f.color[n], f.alpha[n]);
            if f.line[n] > 0 {
                s.round_outline(r, radius, crate::theme::edge(), f.line[n]);
            }
            return;
        }
    };
    let key = Key { r, radius, kind };
    match STATE.lock().as_mut() {
        Some(st) => st.draw(s, key, &g),
        None => s.round_rect(r, radius, kind.color(), 255),
    }
    // Over a white page a menu needs a line of its own.
    if matches!(kind, Kind::Menu | Kind::Ask) && crate::theme::is_light() {
        outline(s, r, radius, 34);
    }
}

/// The window being drawn is not in front: nothing in it wears the accent.
static BEHIND: AtomicBool = AtomicBool::new(false);

pub fn set_behind(on: bool) {
    BEHIND.store(on, Relaxed);
}

pub fn behind() -> bool {
    BEHIND.load(Relaxed)
}

/// The side of a window that is not in front.
fn dead() -> u32 {
    if crate::theme::is_light() {
        0xF3F4F6
    } else {
        0x24272E
    }
}

/// The body of a window: a plain page, and at one of its ends `side`, of
/// glass while the window is in front.
pub fn window(s: &mut Canvas, r: Rect, radius: i32, side: Option<Rect>, back: bool) {
    let saved = s.clip;
    let page = crate::theme::palette().window;
    let Some(side) = side else {
        s.round_rect(r, radius, page, 255);
        return line(s, r, radius, back);
    };
    // The side as far as the window goes, with the window's own corners.
    s.clip = saved.intersect(&side);
    if back {
        s.round_rect(r, radius, dead(), 255);
    } else {
        draw(s, r, radius, Kind::Side);
    }
    let left = side.x <= r.x;
    let edge = if left { side.x + side.w - 1 } else { side.x };
    hair(s, Rect::new(edge, side.y, 1, side.h));
    let rest = if left {
        Rect::new(side.x + side.w, r.y, r.x + r.w - side.x - side.w, r.h)
    } else {
        Rect::new(r.x, r.y, side.x - r.x, r.h)
    };
    s.clip = saved.intersect(&rest);
    s.round_rect(r, radius, page, 255);
    if side.h < r.h {
        s.clip = saved.intersect(&Rect::new(side.x, side.y + side.h, side.w, r.h - side.h));
        s.round_rect(r, radius, page, 255);
    }
    s.clip = saved;
    line(s, r, radius, back);
}

/// A line round something large, without going over all that is inside it.
fn outline(s: &mut Canvas, r: Rect, radius: i32, alpha: u32) {
    let saved = s.clip;
    let n = radius.max(1);
    for part in [
        Rect::new(r.x, r.y, r.w, n),
        Rect::new(r.x, r.y + r.h - n, r.w, n),
        Rect::new(r.x, r.y + n, 1, r.h - 2 * n),
        Rect::new(r.x + r.w - 1, r.y + n, 1, r.h - 2 * n),
    ] {
        s.clip = saved.intersect(&part);
        s.round_outline(r, radius, crate::theme::edge(), alpha);
    }
    s.clip = saved;
}

/// The thin line round a window.
fn line(s: &mut Canvas, r: Rect, radius: i32, back: bool) {
    if radius == 0 {
        return;
    }
    if crate::theme::is_light() {
        outline(s, r, radius, if back { 34 } else { 46 });
    } else {
        outline(s, r, radius, if back { 26 } else { 38 });
    }
}

/// A picture in the side of a window that is not in front loses its colour.
pub fn fade(s: &mut Canvas, r: Rect) {
    if behind() {
        s.shade(r, dead(), 110);
    }
}

/// A piece one can press: a little stronger under the pointer, and more
/// while pressed.
pub fn button(s: &mut Canvas, r: Rect, radius: i32, kind: Kind, hover: bool) {
    draw(s, r, radius, kind);
    if hover {
        let ink = match kind {
            Kind::On | Kind::Go | Kind::Stop => 0xFFFFFF,
            _ => crate::theme::edge(),
        };
        s.round_rect(r, radius, ink, wash());
    }
}

fn wash() -> u32 {
    if PRESSED.load(Relaxed) { 38 } else { 20 }
}

/// What is under the pointer, on something that has no piece of its own.
pub fn glow(s: &mut Canvas, r: Rect, radius: i32) {
    s.round_rect(r, radius, crate::theme::edge(), wash());
}

/// A soft light around something small (the window's buttons).
pub fn halo(s: &mut Canvas, r: Rect, radius: i32, spread: i32, color: u32, strength: u32) {
    let v = r.grow(spread).intersect(&s.clip);
    for y in v.y..v.y + v.h {
        for x in v.x..v.x + v.w {
            let away = |a: i32, from: i32, len: i32| {
                (from + radius - a)
                    .max(a - (from + len - radius - 1))
                    .max(0)
            };
            let (dx, dy) = (away(x, r.x, r.w), away(y, r.y, r.h));
            let d = gui::isqrt((dx * dx + dy * dy) as u32 * 16) as i32 - radius * 4;
            if (1..spread * 4).contains(&d) {
                let t = (spread * 4 - d) as u32;
                s.mix(
                    x,
                    y,
                    color,
                    strength * t * t / (spread * spread * 16) as u32,
                );
            }
        }
    }
}

/// The colour a chosen row or picture has over the page: a wash of the
/// accent, so that names stay plain.
pub fn chosen(s: &mut Canvas, r: Rect, radius: i32) {
    if behind() {
        return s.round_rect(r, radius, crate::theme::edge(), 22);
    }
    let a = if crate::theme::is_light() { 38 } else { 66 };
    s.round_rect(r, radius, crate::theme::chosen_accent(), a);
}

/// A faint wash under the pointer, on a row that is not glass itself.
pub fn hovered(s: &mut Canvas, r: Rect, radius: i32) {
    s.round_rect(r, radius, crate::theme::edge(), 20);
}

/// The shadow under a piece that floats.
pub fn shadow(s: &mut Canvas, r: Rect, radius: i32, sh: look::Shadow) {
    let a = if crate::theme::is_light() {
        sh.alpha / 2
    } else {
        sh.alpha
    };
    s.shadow(r, radius, sh.spread, sh.down, a);
}

/// The line between two rows of a card.
pub fn hair(s: &mut Canvas, r: Rect) {
    s.shade(r, crate::theme::edge(), 23);
}

/// A meter: its track, and how much of it is full (0 to 1000).
pub fn meter(s: &mut Canvas, r: Rect, permille: u32, color: u32) {
    let rad = r.h / 2;
    s.round_rect(r, rad, crate::theme::palette().text, 56);
    let w = (r.w * permille.min(1000) as i32 / 1000).max(r.h.min(4));
    s.round_rect(Rect::new(r.x, r.y, w, r.h), rad, color, 255);
}
