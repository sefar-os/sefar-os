// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The Sefar OS look: palette, trust colours, the seal, app icons and the
//! wallpaper. See docs/design/identity.md and docs/design/design-plan.md.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use gui::look::{self, DARK, Look};
use gui::{Canvas, Rect, blend, rgb};

pub const INK: u32 = DARK.shadow;
pub const WHITE: u32 = 0xffffff;
static LIGHT_MODE: AtomicBool = AtomicBool::new(false);
pub fn is_light() -> bool {
    LIGHT_MODE.load(Relaxed)
}
static ARABIC: AtomicBool = AtomicBool::new(false);
/// The desktop is in Arabic: its pages start at the right.
pub fn is_arabic() -> bool {
    ARABIC.load(Relaxed)
}
pub fn set_language(l: Lang) {
    ARABIC.store(l == Lang::Ar, Relaxed);
}
static CONTRAST: AtomicBool = AtomicBool::new(false);
pub fn set_contrast(on: bool) {
    CONTRAST.store(on, Relaxed);
}
pub fn palette() -> &'static look::Palette {
    const DAY: look::Palette = look::Palette {
        text: 0x000000,
        soft: 0x0a1220,
        muted: 0x303744,
        ..look::LIGHT
    };
    const NIGHT: look::Palette = look::Palette {
        text: 0xffffff,
        soft: 0xf8faff,
        muted: 0xe3e9ff,
        ..DARK
    };
    match (CONTRAST.load(Relaxed), is_light()) {
        (true, true) => &DAY,
        (true, false) => &NIGHT,
        (false, true) => &look::LIGHT,
        (false, false) => &DARK,
    }
}
pub fn edge() -> u32 {
    if is_light() { palette().text } else { WHITE }
}
pub fn error_text() -> u32 {
    if is_light() { 0xaa2638 } else { 0xffa7ae }
}
pub fn success_text() -> u32 {
    if is_light() { 0x14664d } else { 0x63dbb6 }
}
pub fn warning_text() -> u32 {
    if is_light() { 0x884709 } else { 0xffbd65 }
}
pub fn link_text() -> u32 {
    if is_light() { 0x215da4 } else { 0x9bc3ff }
}

// Trust colours: who is behind a window. Only the desktop has these; no
// choice in Settings > Appearance changes them.
pub const JADE: u32 = rgb(0x3c, 0xcf, 0x9f);
pub const LAPIS: u32 = rgb(0x5b, 0x8d, 0xef);
pub const SAFFRON: u32 = rgb(0xf2, 0xa5, 0x41);
pub const CARMINE: u32 = rgb(0xe2, 0x55, 0x5f);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ar,
}

// The person's look (Settings > Appearance), for drawing code that does not
// have the desktop's state at hand. `set_look` keeps it.
static ACCENT: AtomicU32 = AtomicU32::new(look::Accent::Blue.color());

pub fn set_look(l: &Look) {
    LIGHT_MODE.store(l.light, Relaxed);
    ACCENT.store(l.accent.color(), Relaxed);
}

/// The accent as it was chosen, before the light theme deepens it.
pub fn chosen_accent() -> u32 {
    ACCENT.load(Relaxed)
}

/// The accent colour the person chose: selections, switches that are on,
/// chosen options, focused fields. Never a window's frame, its trust label
/// or the consent sheet: those code paths do not call this.
pub fn accent() -> u32 {
    let a = ACCENT.load(Relaxed);
    if is_light() {
        blend(a, 0x173659, 65)
    } else {
        a
    }
}

/// Pick the text for the current language.
pub fn tr(l: Lang, en: &'static str, ar: &'static str) -> &'static str {
    if l == Lang::Ar { ar } else { en }
}

/// Who is behind a window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trust {
    System,
    User,
    Agent,
}

impl Trust {
    pub fn color(self) -> u32 {
        let base = match self {
            Trust::System => JADE,
            Trust::User => LAPIS,
            Trust::Agent => SAFFRON,
        };
        if is_light() {
            blend(base, 0x08192a, 112)
        } else {
            base
        }
    }
    pub fn label(self, l: Lang) -> &'static str {
        match self {
            Trust::System => tr(l, "SYSTEM", "النظام"),
            Trust::User => tr(l, "YOU", "أنت"),
            Trust::Agent => tr(l, "AGENT · SANDBOXED", "وكيل · معزول"),
        }
    }
}

/// The seal: a ring open at the upper right, and a dot. It stamps the
/// system's requests and marks agents; the brand is the M (`gui::logo`).
pub fn seal(s: &mut Canvas, cx: i32, cy: i32, rad: i32, color: u32) {
    let thick = (rad / 4).max(2);
    s.ring(cx, cy, rad, thick, color, 255, move |dx, dy| {
        dx > 0 && dy < 0 && (dx + dy).abs() < rad * 2 / 3
    });
    s.disc(cx, cy, (rad * 3 / 10).max(2), color, 255);
}

pub use crate::icons::Icon;
use crate::icons::SIZES;

static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icons.rgba"));

pub fn pixels(which: Icon, size: usize) -> (&'static [u8], usize) {
    let stride = SIZES.iter().map(|n| n * n * 4).sum::<usize>();
    let mut offset = which as usize * stride;
    for n in SIZES {
        let len = n * n * 4;
        if n >= size || n == 96 {
            return (&ATLAS[offset..offset + len], n);
        }
        offset += len;
    }
    unreachable!()
}

pub fn icon(s: &mut Canvas, which: Icon, x: i32, y: i32, size: i32, hover: bool) {
    let (rgba, side) = pixels(which, size as usize);
    crate::userapps::draw_rgba(s, rgba, side, x, y, size);
    if hover {
        s.round_outline(Rect::new(x, y, size, size), size / 5, WHITE, 100);
    }
}

/// A rounded rectangle filled with a top-to-bottom gradient.
fn vgrad(s: &mut Canvas, r: Rect, rad: i32, top: u32, bottom: u32) {
    let saved = s.clip;
    for i in 0..r.h {
        let c = blend(top, bottom, (i * 255 / r.h.max(1)) as u32);
        s.clip = Rect::new(r.x, r.y + i, r.w, 1).intersect(&saved);
        s.round_rect(r, rad, c, 255);
    }
    s.clip = saved;
}

/// A disc filled with a top-to-bottom gradient.
pub fn dgrad(s: &mut Canvas, cx: i32, cy: i32, rad: i32, top: u32, bottom: u32) {
    vgrad(
        s,
        Rect::new(cx - rad, cy - rad, rad * 2, rad * 2),
        rad,
        top,
        bottom,
    );
}

pub fn wallpaper(bg: &mut Canvas, which: look::Wallpaper) {
    paint_wallpaper(bg, which, is_light(), false);
}
fn paint_wallpaper(bg: &mut Canvas, which: look::Wallpaper, light: bool, small: bool) {
    use look::Wallpaper::*;
    let name = match (which, light) {
        (Silk, true) => "silk-light",
        // Waves keeps the dark artwork even when the desktop uses light mode.
        (Silk, false) | (Waves, _) => "silk-dark",
        (Tassili, true) => "tassili-light",
        (Tassili, false) => "tassili-dark",
        (Photo, _) => "wallpaper",
        (Plain, _) => return plain(bg),
    };
    let path = alloc::format!(
        "/usr/share/sefar/{}{}.bmp",
        name,
        if small { "-small" } else { "" }
    );
    if !load_picture(bg, &path) {
        if matches!(which, Tassili | Photo) {
            scene(bg)
        } else {
            waves(bg)
        }
    }
}

/// Allocate each preview once. Repaints and pointer movement never reopen the images.
pub fn preview(s: &mut Canvas, r: Rect, index: usize) {
    preview_theme(s, r, index, is_light())
}
pub fn preview_theme(s: &mut Canvas, r: Rect, index: usize, light: bool) {
    use libsefar::thread::Mutex;
    static CACHE: Mutex<[Option<Canvas>; 7]> = Mutex::new([const { None }; 7]);
    let slot = if light && index < 2 { 5 + index } else { index };
    let mut cache = CACHE.lock();
    if cache[slot].is_none()
        && let Some(mut thumb) = Canvas::new(160, 90)
    {
        paint_wallpaper(&mut thumb, look::Wallpaper::ALL[index], light, true);
        cache[slot] = Some(thumb);
    }
    if let Some(t) = &cache[slot] {
        let step = (t.w * 256 / r.w.max(1)).min(t.h * 256 / r.h.max(1));
        for y in 0..r.h {
            let ty = (t.h * 256 + (2 * y - r.h) * step) / 512;
            for x in 0..r.w {
                let dx = (7 - x.min(r.w - 1 - x)).max(0);
                let dy = (7 - y.min(r.h - 1 - y)).max(0);
                if dx * dx + dy * dy > 49 {
                    continue;
                }
                let tx = (t.w * 256 + (2 * x - r.w) * step) / 512;
                s.pixel(r.x + x, r.y + y, t.px[(ty * t.w + tx) as usize]);
            }
        }
    }
}

/// A sheet of the waves, between its top and bottom edges (x and y in
/// thousandths of the screen, x rising). Its colour runs from its top edge
/// through `mid` (when given) to its bottom edge, each changing along x
/// with a strength (0 to 255): faint at the top, bright at the bottom rim,
/// with a glow falling below it (how far, in thousandths of the height,
/// and how strong).
struct Sheet {
    top: &'static [(i32, i32)],
    bottom: &'static [(i32, i32)],
    upper: &'static [(i32, u32, u32)],
    mid: &'static [(i32, u32, u32)],
    lower: &'static [(i32, u32, u32)],
    glow: (i32, u32),
}

/// The waves of the mock-up of the desktop (docs/design/mockups/desktop.jpg),
/// measured from it and drawn in code until a clean file of it comes
/// (decision 6): a violet-to-cyan sheet sweeping across the lower left,
/// a warm one, peach to violet, in the upper right.
const SHEETS: [Sheet; 3] = [
    Sheet {
        top: &[
            (-100, 300),
            (0, 330),
            (150, 400),
            (300, 470),
            (500, 503),
            (700, 560),
            (900, 650),
            (1100, 720),
        ],
        bottom: &[
            (-100, 600),
            (0, 615),
            (150, 668),
            (300, 772),
            (500, 714),
            (700, 700),
            (900, 745),
            (1100, 790),
        ],
        upper: &[
            (0, 0x1a2a6a, 40),
            (300, 0x1a3a7a, 50),
            (500, 0x284878, 70),
            (800, 0x203a60, 30),
            (950, 0x203a60, 0),
        ],
        mid: &[],
        lower: &[
            (0, 0x9e40cb, 235),
            (150, 0x7a50d8, 230),
            (300, 0x4bbde8, 240),
            (500, 0x5ed6e1, 240),
            (700, 0x3aa0d0, 170),
            (900, 0x2a70b0, 60),
            (1000, 0x2a70b0, 0),
        ],
        glow: (200, 110),
    },
    // The back of the warm sheet: a pink layer behind its crest, at the
    // right, that carries the crest's line on to the edge.
    Sheet {
        top: &[
            (800, 320),
            (856, 214),
            (900, 205),
            (967, 198),
            (1000, 192),
            (1100, 180),
        ],
        bottom: &[
            (800, 320),
            (856, 240),
            (900, 300),
            (967, 335),
            (1000, 350),
            (1100, 375),
        ],
        upper: &[
            (820, 0xc4556c, 0),
            (870, 0xc4556c, 220),
            (1000, 0xcc5a72, 235),
        ],
        mid: &[],
        lower: &[
            (820, 0xd0607a, 0),
            (870, 0xd0607a, 230),
            (1000, 0xd0607a, 240),
        ],
        glow: (0, 0),
    },
    // The warm sheet: from a point low in the middle, its crest rising to
    // the upper right, peach at the top, violet at its rim.
    Sheet {
        top: &[
            (660, 640),
            (700, 590),
            (780, 400),
            (856, 222),
            (930, 280),
            (967, 318),
            (1000, 335),
            (1100, 360),
        ],
        bottom: &[
            (660, 640),
            (700, 640),
            (780, 640),
            (856, 595),
            (967, 556),
            (1000, 550),
            (1100, 540),
        ],
        upper: &[
            (670, 0xfbad7d, 0),
            (740, 0xf8946a, 170),
            (820, 0xfb8684, 240),
            (950, 0xfbad7d, 250),
        ],
        mid: &[
            (670, 0xd9606e, 0),
            (740, 0xd9606e, 190),
            (820, 0xd9606e, 235),
        ],
        lower: &[
            (670, 0x9d44b8, 0),
            (740, 0x9d44b8, 180),
            (820, 0xa848c0, 225),
            (1000, 0xb14ccf, 235),
        ],
        glow: (190, 120),
    },
];

fn waves(bg: &mut Canvas) {
    let (w, h) = (bg.w, bg.h);
    if w <= 0 || h <= 0 {
        return;
    }
    // Deep navy, bluer toward the upper right (as measured).
    let (tl, tr, bl, br) = (
        rgb(0x0a, 0x13, 0x28),
        rgb(0x14, 0x36, 0x4f),
        rgb(0x08, 0x14, 0x3c),
        rgb(0x0d, 0x1c, 0x33),
    );
    for y in 0..h {
        let v = (y * 255 / h) as u32;
        let (l, r) = (blend(tl, bl, v), blend(tr, br, v));
        for x in 0..w {
            bg.px[(y * w + x) as usize] = blend(l, r, (x * 255 / w) as u32);
        }
    }
    for s in &SHEETS {
        sheet(bg, s);
    }
}

/// The y of a Catmull-Rom curve through `p` (x and y in thousandths) at
/// `u`, both in sixteenths of a thousandth (whole thousandths would leave
/// steps on a steep edge); None outside its ends.
fn spline(p: &[(i32, i32)], u: i32) -> Option<i32> {
    let i = p
        .windows(2)
        .position(|s| s[0].0 * 16 <= u && u < s[1].0 * 16)?;
    let at = |k: isize| p[(i as isize + k).clamp(0, p.len() as isize - 1) as usize].1 as i64 * 16;
    let (p0, p1, p2, p3) = (at(-1), at(0), at(1), at(2));
    let span = ((p[i + 1].0 - p[i].0) * 16).max(1) as i64;
    let t = (u - p[i].0 * 16) as i64 * 1024 / span;
    let (t2, t3) = (t * t / 1024, t * t * t / (1024 * 1024));
    let y = (2 * p1 * 1024
        + (p2 - p0) * t
        + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2
        + (3 * p1 - p0 - 3 * p2 + p3) * t3)
        / 2048;
    Some(y as i32)
}

/// Colour and strength at `u` (thousandths), between the stops.
fn stop(c: &[(i32, u32, u32)], u: i32) -> (u32, u32) {
    let (first, last) = (c[0], c[c.len() - 1]);
    if u <= first.0 {
        return (first.1, first.2);
    }
    if u >= last.0 {
        return (last.1, last.2);
    }
    let i = c.windows(2).position(|s| u < s[1].0).unwrap_or(0);
    let (a, b) = (c[i], c[i + 1]);
    let t = ((u - a.0) * 255 / (b.0 - a.0).max(1)) as u32;
    (blend(a.1, b.1, t), (a.2 * (255 - t) + b.2 * t) / 255)
}

/// Lay one sheet over the wallpaper, a column at a time. Heights are in
/// sixteenths of a pixel; the top edge fades in over the height it climbs
/// within the column (at least a pixel and a half), so a steep edge stays
/// smooth.
fn sheet(bg: &mut Canvas, s: &Sheet) {
    let (w, h) = (bg.w as i64, bg.h as i64);
    let glow = s.glow.0 as i64 * h * 16 / 1000;
    let down = |v: i32| v as i64 * h / 1000;
    for x in 0..w {
        let (u, next) = ((x * 16000 / w) as i32, ((x + 1) * 16000 / w) as i32);
        let (Some(t), Some(b)) = (spline(s.top, u), spline(s.bottom, u)) else {
            continue;
        };
        let (t, b) = (down(t), down(b));
        let tn = spline(s.top, next).map_or(t, down);
        let (cu, au) = stop(s.upper, u / 16);
        let (cl, al) = stop(s.lower, u / 16);
        let mid = (!s.mid.is_empty()).then(|| stop(s.mid, u / 16));
        if au == 0 && al == 0 {
            continue;
        }
        let (e0, e1) = (t.min(tn) - 12, t.max(tn) + 12);
        let span = (b - t).max(16);
        // The sheet at `yc` (sixteenths of a pixel), or None below it.
        let body = |yc: i64| -> Option<(u32, u32)> {
            if yc >= b {
                return None;
            }
            // From the top edge (0) to the bottom one (256).
            let f = ((yc - t).max(0) * 256 / span).min(256) as u32;
            let (col, a) = match mid {
                Some((cm, am)) if f < 128 => {
                    (blend(cu, cm, f * 2), au + am.saturating_sub(au) * f / 128)
                }
                Some((cm, am)) => {
                    let g = ((f - 128) * 2).min(255);
                    (blend(cm, cl, g), (am * (255 - g) + al * g) / 255)
                }
                None => {
                    // Brighter toward the rim.
                    let e = f * f / 256;
                    (
                        blend(cu, cl, e.min(255)),
                        au + al.saturating_sub(au) * e / 256,
                    )
                }
            };
            // The rim: its last pixels lighten.
            let rim = (b - yc) / 16;
            let col = if rim <= 3 {
                blend(col, edge(), (50 - rim * 12) as u32)
            } else {
                col
            };
            let cover = ((yc - e0) * 256 / (e1 - e0)).clamp(0, 256) as u32;
            Some((col, a * cover / 256))
        };
        // The glow under the rim.
        let under = |yc: i64| -> (u32, u32) {
            let g = (256 - (yc - b).max(0) * 256 / glow.max(1)).max(0) as u32;
            (
                blend(cl, rgb(0x10, 0x14, 0x40), 90),
                al * s.glow.1 / 255 * g / 256 * g / 256,
            )
        };
        for y in (e0 / 16).max(0)..((b + glow) / 16 + 1).min(h) {
            let yc = y * 16 + 8;
            let (col, a) = match body(yc) {
                // The pixel the rim crosses: the sheet and its glow, each
                // as much as it covers.
                Some((sc, sa)) if yc + 8 > b => {
                    let k = ((b - (yc - 8)) * 256 / 16).clamp(0, 256) as u32;
                    let (gc, ga) = under(b);
                    (blend(gc, sc, k.min(255)), (sa * k + ga * (256 - k)) / 256)
                }
                Some(v) => v,
                None if yc - 8 < b => {
                    let k = ((b - (yc - 8)) * 256 / 16).clamp(0, 256) as u32;
                    let (sc, sa) = body(b - 1).unwrap_or(under(b));
                    let (gc, ga) = under(yc);
                    (blend(gc, sc, k.min(255)), (sa * k + ga * (256 - k)) / 256)
                }
                None => under(yc),
            };
            let i = (y * w + x) as usize;
            bg.px[i] = blend(bg.px[i], col, a.min(255));
        }
    }
}

/// The plain wallpaper: the deep blue of the logo, a little lighter toward
/// the bottom, with a faint glow of the logo's blue low on the right.
fn plain(bg: &mut Canvas) {
    let (w, h) = (bg.w, bg.h);
    let (top, bottom, glow) = (DARK.deep, rgb(0x16, 0x24, 0x3a), rgb(0x1f, 0x4e, 0xd4));
    let (gx, gy, gr) = (w * 3 / 4, h * 9 / 10, (w.max(h) * 7 / 10).max(1) as i64);
    for y in 0..h {
        let line = blend(top, bottom, (y * 255 / h.max(1)) as u32);
        for x in 0..w {
            let (dx, dy) = ((x - gx) as i64, (y - gy) as i64);
            // 256 at the middle of the glow, 0 at its edge and beyond.
            let near = 256 - ((dx * dx + dy * dy) * 256 / (gr * gr)).min(256);
            let a = (near * near * 46 / 65536) as u32;
            bg.px[(y * w + x) as usize] = blend(line, glow, a);
        }
    }
}

/// Fill `bg` with a 24- or 32-bit BMP, scaled to cover the screen (the
/// overflow cropped evenly) with bilinear sampling. False if the file is
/// missing or not a BMP we understand.
fn load_picture(bg: &mut Canvas, path: &str) -> bool {
    use libsefar::{close, o, open, read};
    let Ok(fd) = open(path, o::READ) else {
        return false;
    };
    let mut data = alloc::vec::Vec::new();
    let mut buf = alloc::vec![0u8; 65536];
    while let Ok(n) = read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
    }
    let _ = close(fd);
    let u32_at = |i: usize| {
        data.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let u16_at = |i: usize| data.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    if data.get(0..2) != Some(b"BM") {
        return false;
    }
    let (Some(off), Some(pw), Some(ph), Some(bpp)) =
        (u32_at(10), u32_at(18), u32_at(22), u16_at(28))
    else {
        return false;
    };
    let (pw, ph_raw) = (pw as i32, ph as i32);
    let (ph, top_down) = (ph_raw.abs(), ph_raw < 0);
    let bytes = (bpp / 8) as usize;
    if pw <= 1 || ph <= 1 || !(bytes == 3 || bytes == 4) {
        return false;
    }
    let stride = (pw as usize * bytes).div_ceil(4) * 4;
    let off = off as usize;
    if data.len() < off + stride * ph as usize {
        return false;
    }
    let px = |x: i32, y: i32| -> [u32; 3] {
        let row = if top_down { y } else { ph - 1 - y } as usize;
        let i = off + row * stride + x as usize * bytes;
        [data[i + 2] as u32, data[i + 1] as u32, data[i] as u32]
    };
    let (w, h) = (bg.w, bg.h);
    // Cover: the larger of the two scales, in 1/256 picture pixels.
    let step = (pw * 256 / w).min(ph * 256 / h).max(1);
    let (ox, oy) = ((pw * 256 - step * w) / 2, (ph * 256 - step * h) / 2);
    for y in 0..h {
        let fy = (oy + y * step).clamp(0, (ph - 1) * 256);
        let (y0, ay) = (fy >> 8, (fy & 255) as u32);
        let y1 = (y0 + 1).min(ph - 1);
        for x in 0..w {
            let fx = (ox + x * step).clamp(0, (pw - 1) * 256);
            let (x0, ax) = (fx >> 8, (fx & 255) as u32);
            let x1 = (x0 + 1).min(pw - 1);
            let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
            let mut out = [0u32; 3];
            for k in 0..3 {
                let top = a[k] * (256 - ax) + b[k] * ax;
                let bot = c[k] * (256 - ax) + d[k] * ax;
                out[k] = (top * (256 - ay) + bot * ay) >> 16;
            }
            bg.px[(y * w + x) as usize] = rgb(out[0] as u8, out[1] as u8, out[2] as u8);
        }
    }
    true
}

/// The drawn scene, used when the picture is missing.
fn scene(bg: &mut Canvas) {
    let (w, h) = (bg.w, bg.h);
    let sky = [
        (0, rgb(0x07, 0x0c, 0x24)),
        (40, rgb(0x14, 0x1e, 0x4c)),
        (58, rgb(0x3a, 0x32, 0x6c)),
        (68, rgb(0x9a, 0x62, 0x78)),
        (74, rgb(0xe0, 0x95, 0x6a)),
        (100, rgb(0xe0, 0x95, 0x6a)),
    ];
    for y in 0..h {
        let c = ramp(
            &sky,
            y * 100 / h.max(1),
            y * 100 % h.max(1) * 256 / h.max(1),
        );
        for x in 0..w {
            bg.px[(y * w + x) as usize] = c;
        }
    }
    // Stars, thinning toward the horizon.
    let mut seed = 0x2545_f491u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..(w * h / 2600) {
        let x = (rnd() % w as u32) as i32;
        let y = (rnd() % (h as u32 * 55 / 100)) as i32;
        let a = 60 + rnd() % 180;
        let a = a * (h - y) as u32 / h as u32;
        if rnd() % 9 == 0 {
            bg.disc(x, y, 1, WHITE, a);
        } else {
            bg.mix(x, y, WHITE, a);
        }
    }
    // The rim of a planet: a wide, faint arc.
    let (pcx, pcy, pr) = (w * 55 / 100, h * 125 / 100, w * 80 / 100);
    for (k, a) in [(0, 70u32), (4, 34), (10, 16), (20, 8)] {
        bg.ring(pcx, pcy, pr + k, 3, rgb(0x6a, 0x9c, 0xff), a, |_, _| false);
    }
    // The moon, lit from the right, with a few craters.
    let (mx, my, mr) = (w * 67 / 100, h * 25 / 100, h * 9 / 100);
    for y in my - mr..=my + mr {
        for x in mx - mr..=mx + mr {
            let (dx, dy) = (x - mx, y - my);
            let d2 = dx * dx + dy * dy;
            if d2 > mr * mr || x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let lit = ((dx + mr) * 255 / (2 * mr)).clamp(0, 255) as u32;
            let mut c = blend(rgb(0x2c, 0x33, 0x4a), rgb(0xd4, 0xd8, 0xe2), lit);
            for (cx, cy, cr) in [(-30, -20, 14), (25, 30, 10), (10, -40, 8), (-10, 35, 12)] {
                let (ex, ey) = (dx - cx * mr / 100, dy - cy * mr / 100);
                if ex * ex + ey * ey < (cr * mr / 100).pow(2) {
                    c = blend(c, rgb(0x60, 0x66, 0x78), 70);
                }
            }
            // Soft edge.
            let edge = mr * mr - d2;
            let a = (edge * 255 / (2 * mr).max(1)).clamp(0, 255) as u32;
            bg.mix(x, y, c, a);
        }
    }
    let glow_c = rgb(0x9f, 0xb4, 0xff);
    for y in (my - mr * 2).max(0)..(my + mr * 2).min(h) {
        for x in (mx - mr * 2).max(0)..(mx + mr * 2).min(w) {
            let d = gui::isqrt(((x - mx).pow(2) + (y - my).pow(2)) as u32) as i32;
            if d > mr && d < mr * 2 {
                let t = (mr * 2 - d) * 50 / mr;
                bg.mix(x, y, glow_c, (t * t / 50) as u32);
            }
        }
    }
    // Far mountains, then nearer ones.
    ridge(
        bg,
        h * 64 / 100,
        &[(w / 3, h / 14), (w / 7, h / 40), (w / 17, h / 90)],
        rgb(0x4a, 0x3c, 0x6c),
        rgb(0x6c, 0x4c, 0x70),
    );
    ridge(
        bg,
        h * 70 / 100,
        &[(w / 4, h / 22), (w / 9, h / 60), (w / 23, h / 140)],
        rgb(0x6e, 0x40, 0x52),
        rgb(0x9a, 0x5a, 0x50),
    );
    // The mesa on the right, lit from the left.
    mesa(bg, w * 83 / 100, h * 47 / 100, w * 5 / 100, h * 76 / 100);
    // Dunes.
    dunes(
        bg,
        h * 76 / 100,
        rgb(0xd2, 0x8a, 0x58),
        rgb(0x8c, 0x4c, 0x34),
        0,
    );
    dunes(
        bg,
        h * 86 / 100,
        rgb(0xc0, 0x76, 0x4a),
        rgb(0x5e, 0x34, 0x28),
        w / 3,
    );
}

/// A colour from stops (percent, colour) at `pct` plus a 0..256 fraction.
fn ramp(stops: &[(i32, u32)], pct: i32, frac: i32) -> u32 {
    for st in stops.windows(2) {
        let ((p0, c0), (p1, c1)) = (st[0], st[1]);
        if pct < p1 {
            let t = ((pct - p0) * 256 + frac) / (p1 - p0).max(1);
            return blend(c0, c1, t.clamp(0, 255) as u32);
        }
    }
    stops[stops.len() - 1].1
}

/// A smooth bump in -amp..amp with the given period (no floats needed).
fn wave(x: i32, period: i32, amp: i32) -> i32 {
    let p = period.max(2);
    let t = x.rem_euclid(p) * 512 / p - 256; // -256..256
    // 1 - 2t^2 shape, folded: a rounded triangle wave.
    let u = 256 - t.abs() * 2; // -256..256
    let v = u * (512 - u.abs()) / 256; // smoothed
    v * amp / 256
}

fn ridge(bg: &mut Canvas, base: i32, waves: &[(i32, i32)], top: u32, low: u32) {
    let (w, h) = (bg.w, bg.h);
    for x in 0..w {
        let mut y0 = base;
        for (k, &(p, a)) in waves.iter().enumerate() {
            y0 -= wave(x + k as i32 * 977 + p / 3, p, a);
        }
        let y0 = y0.clamp(0, h);
        for y in y0..h {
            let t = ((y - y0) * 255 / (h / 8).max(1)).min(255) as u32;
            bg.px[(y * w + x) as usize] = blend(top, low, t);
        }
    }
}

fn mesa(bg: &mut Canvas, cx: i32, top: i32, half: i32, base: i32) {
    let (w, h) = (bg.w, bg.h);
    let lit = rgb(0xc8, 0x6c, 0x48);
    let shade = rgb(0x6a, 0x30, 0x2a);
    for y in top.max(0)..base.min(h) {
        let k = (y - top) * 100 / (base - top).max(1);
        // Steep cliffs with a wider foot; a little ledge at 30%.
        let spread = half + half * k * k / 6000 + if k > 30 { half / 8 } else { 0 };
        let jag = wave(y, 37, 2) + wave(y, 97, 4);
        let (x0, x1) = (cx - spread + jag, cx + spread * 8 / 10 - jag);
        for x in x0.max(0)..x1.min(w) {
            let t = ((x - x0) * 255 / (x1 - x0).max(1)) as u32;
            let mut c = blend(lit, shade, t);
            if y % 17 < 2 {
                c = blend(c, shade, 40); // strata
            }
            bg.px[(y * w + x) as usize] = c;
        }
    }
}

fn dunes(bg: &mut Canvas, base: i32, top: u32, low: u32, shift: i32) {
    let (w, h) = (bg.w, bg.h);
    for x in 0..w {
        let y0 = (base - wave(x + shift, w * 2 / 3, h / 30) - wave(x * 3 + shift, w, h / 90))
            .clamp(0, h);
        for y in y0..h {
            let t = ((y - y0) * 255 / (h - y0).max(1)) as u32;
            // A lit crest, then shade.
            let c = if y - y0 < 3 {
                blend(top, edge(), 40)
            } else {
                blend(top, low, t)
            };
            bg.px[(y * w + x) as usize] = c;
        }
    }
}

/// A round gauge: a faint track and an arc clockwise from the top to `pct`.
pub fn dial(s: &mut Canvas, cx: i32, cy: i32, rad: i32, pct: i32, col: u32) {
    let th = (rad / 6).max(3);
    s.ring(cx, cy, rad, th, WHITE, 40, |_, _| false);
    let lim = pct.clamp(0, 100) * 10;
    s.ring(cx, cy, rad, th, col, 255, move |dx, dy| turn(dx, -dy) > lim);
}

/// The clockwise turn from straight up to (x, y), 0..1000 (a "diamond
/// angle": monotonic, close enough to the true angle for a gauge).
fn turn(x: i32, y: i32) -> i32 {
    let q = |a: i32, b: i32| a * 250 / (a + b).max(1);
    if x >= 0 && y >= 0 {
        q(x, y)
    } else if x >= 0 {
        250 + q(-y, x)
    } else if y < 0 {
        500 + q(-x, -y)
    } else {
        750 + q(y, -x)
    }
}
