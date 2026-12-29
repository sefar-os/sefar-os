// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Settings, as drawn in docs/design/glass-2: the pages at
//! the start of the line, and beside them the one that is open, its choices
//! in cards. A page taller than the window scrolls beside the list.

use crate::apps::*;
use crate::page::{self, Page};
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::{Bar, Hit};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::look::{Accent, CLARITY_MAX, Look, Wallpaper};
use gui::{Canvas, Rect, Sign, Style, label_width};
use libsefar as os;

type Hits = Vec<(Rect, Hit)>;

const SIDE_W: i32 = 228;
/// A row of a panel, and the first one's place under its name.
const ROW: i32 = 42;
const FIRST: i32 = 32;
/// Between two panels.
pub const GAP: i32 = 13;

/// How tall a panel of `rows` rows is.
pub const fn tall(rows: i32) -> i32 {
    FIRST + rows * (ROW + 1) + 11
}

/// A panel with a name, `h` high, from `y` in the page; its inside.
pub fn panel(s: &mut Canvas, p: &Page, y: i32, h: i32, name: &str) -> Page {
    let r = p.at(0, y, p.c.w, h);
    if is_light() {
        s.round_rect(r, 13, 0xeff1f5, 255);
    } else {
        page::card(s, r);
    }
    let q = p.part(r);
    let at = q.at(17, 7, r.w - 34, 22);
    q.start(
        s,
        if label_width(Style::Heading, name) < r.w - 92 {
            Style::Heading
        } else {
            Style::Strong
        },
        at,
        name,
        palette().text,
    );
    q
}

/// Row `n` of a panel, with a line over all but the first.
pub fn row(s: &mut Canvas, q: &Page, n: i32) -> Page {
    let r = q.at(18, FIRST + n * (ROW + 1), q.c.w - 36, ROW);
    if n > 0 {
        panes::hair(s, Rect::new(r.x, r.y - 1, r.w, 1));
    }
    q.part(r)
}

/// What a row is about.
pub fn label(s: &mut Canvas, r: &Page, text: &str) {
    let at = r.at(0, 0, r.c.w, ROW);
    r.start(s, Style::Body, at, text, palette().text);
}

/// A switch at the end of a row.
fn switch(s: &mut Canvas, hits: &mut Hits, r: &Page, on: bool, hit: Hit, hover: Hit) {
    let b = r.at(r.c.w - 52, (ROW - 26) / 2, 52, 26);
    r.switch(s, b, on, hover == hit);
    hits.push((b, hit));
}

/// Two or more choices at the end of a row: (name, chosen, hit).
fn choices(s: &mut Canvas, hits: &mut Hits, r: &Page, all: &[(&str, bool, Hit)], hover: Hit) {
    let names: Vec<&str> = all.iter().map(|a| a.0).collect();
    let w = Page::segments_width(&names, 17);
    let on = all.iter().position(|a| a.1).unwrap_or(usize::MAX);
    let hot = all.iter().position(|a| a.2 == hover);
    let b = r.at(r.c.w - w, (ROW - 34) / 2, w, 34);
    for (b, a) in r.segments(s, b, &names, &[], on, hot).into_iter().zip(all) {
        hits.push((b, a.2));
    }
}

/// Lines of small text under a panel. Gives where what follows goes.
fn notes(s: &mut Canvas, p: &Page, y: i32, text: &str) -> i32 {
    let at = p.at(16, y, p.c.w - 32, 0);
    y + p.lines(s, Style::Small, at, 20, text, palette().soft)
}

/// How wide the list of pages is with the edge of the window's content.
pub fn side(w: i32) -> i32 {
    // A narrow window shows the pictures of the pages only.
    16 + if w - 16 < 635 { 46 } else { SIDE_W }
}

#[path = "pages.rs"]
mod pages;
#[path = "preferences.rs"]
mod preferences;
#[path = "system_cfg.rs"]
mod system_cfg;
pub use preferences::Preferences;
pub(crate) use preferences::reading;
use preferences::*;
pub fn keyboard_sign(n: usize) -> &'static str {
    KEYBOARDS[n].0
}
pub struct Shown<'a> {
    pub prefs: &'a Preferences,
    pub wifi: &'a crate::wifi_menu::Info,
    pub programs: &'a [crate::userapps::UserApp],
    pub window: usize,
    pub tab: u32,
    pub key_len: usize,
    pub note: &'a str,
    /// Which of `KEYBOARDS` types now.
    pub keyboard: usize,
    pub look: Look,
    pub users: (&'a crate::users_page::Page, &'a str, bool, usize),
    pub display: &'a os::DisplayInfo,
    /// Seconds left to keep the new mode.
    pub mode_left: Option<u64>,
    pub display_note: &'a str,
    /// How large everything is, 1 or 2; None: this screen has no choice.
    pub scale: Option<i32>,
    pub picture: &'a Canvas,
    /// The menu of the modes is open.
    pub modes: bool,
    pub scroll: i32,
    pub hover: Hit,
    pub l: Lang,
}

pub fn draw(
    s: &mut Canvas,
    hits: &mut Hits,
    whole: Rect,
    v: &Shown,
    snd: &mut crate::sound::Sound,
    bar: &mut Option<Bar>,
) {
    let (l, hover, wi) = (v.l, v.hover, v.window);
    let c = Rect::new(whole.x + 8, whole.y, whole.w - 16, whole.h - 8);
    let p = Page::new(c, l);
    let side = side(whole.w) - 16;
    navigation(s, hits, &p, side, v);
    // The page, which scrolls by itself.
    let sheet = p.at(side + 21, 0, c.w - side - 21, c.h);
    let natural = natural(s, &p.part(sheet), v);
    let pos = v.scroll.clamp(0, (natural - sheet.h).max(0));
    let q = p.part(sheet);
    *bar = Some(Bar {
        track: q.at(sheet.w - if q.rtl { 1 } else { 4 }, 46, 12, sheet.h - 56),
        total: natural,
        visible: sheet.h,
        pos,
        step: 48,
    });
    // The bar is beside the panels, as they keep their width.
    let inner = q.at(2, -pos, sheet.w - 4, natural.max(sheet.h));
    let p = p.part(inner);
    let saved = s.clip;
    // The shadows of what stands at the edge may go a little over it.
    s.clip = Rect::new(sheet.x - 4, sheet.y, sheet.w + 8, sheet.h + 8).intersect(&saved);
    let mut own = Vec::new();
    let one = v.prefs.app.as_ref().filter(|_| v.tab == 15);
    let searching = v.prefs.searching();
    let name = match one {
        _ if searching => tr(l, "Search", "البحث"),
        Some(one) => &one.name,
        None => settings_page(v.tab, l).1,
    };
    let mut x = 10;
    if one.is_some() && !searching {
        back(s, &mut own, &p, p.at(4, 6, 36, 34), v);
        x = 50;
    }
    let mut w = p.c.w - 22 - x;
    if !searching && v.users.2 && system_cfg::LOCKED.contains(&v.tab) {
        w -= lock(s, &mut own, &p, v) + 10;
    }
    let title = p.at(x, 7, w, 32);
    p.start(s, Style::Title, title, name, palette().text);
    let y = 53;
    match v.tab {
        _ if searching => {
            pages::found(s, &mut own, &p, y, v);
        }
        0 => security(s, &mut own, &p, y, v),
        4 => appearance(s, &mut own, &p, y, v),
        5 => crate::users_page::draw(s, &mut own, wi, &p, y, v.users, hover),
        6 => display(s, &mut own, &p, y, v),
        7 => crate::sound::draw_settings(s, &mut own, &p, y, snd, hover),
        _ => {
            pages::draw(s, &mut own, &p, y, v);
        }
    }
    s.clip = saved;
    for (r, h) in own {
        let r = r.intersect(&sheet);
        if !r.is_empty() {
            hits.push((r, h));
        }
    }
}

/// How tall the open page is.
fn natural(s: &mut Canvas, p: &Page, v: &Shown) -> i32 {
    match v.tab {
        _ if v.prefs.searching() => measured(s, p, v),
        4 => 53 + 237 + 109 + WALLS + tall(4) + 3 * GAP + 62,
        6 => {
            let asked = v.mode_left.map_or(PREVIEW, |_| tall(1) + GAP);
            53 + asked + tall(4 + v.scale.is_some() as i32) + 60
        }
        5 => crate::users_page::tall(v.users.0, v.users.2) + 53,
        0 => 53 + 72 + GAP + 380 + 110,
        7 => 53 + crate::sound::TALL + 10,
        _ => measured(s, p, v),
    }
}

/// The height of a page made of rows: it is laid out, and nothing drawn.
fn measured(s: &mut Canvas, p: &Page, v: &Shown) -> i32 {
    let saved = s.clip;
    s.clip = Rect::new(0, 0, 0, 0);
    let inner = p.part(p.at(2, 0, p.c.w - 4, p.c.h));
    let mut none = Vec::new();
    let h = if v.prefs.searching() {
        pages::found(s, &mut none, &inner, 53, v)
    } else {
        pages::draw(s, &mut none, &inner, 53, v)
    };
    s.clip = saved;
    h
}

/// The lock at the end of a page's title: who opened it, or a button that
/// asks for an administrator's password. Gives its width.
fn lock(s: &mut Canvas, hits: &mut Hits, p: &Page, v: &Shown) -> i32 {
    let by = v.users.0.unlocked.as_deref();
    let t = match by {
        Some(by) => format!("{} {}", tr(v.l, "Unlocked by", "مفتوح بواسطة"), by),
        None => tr(v.l, "Unlock to change", "افتح القفل للتغيير").into(),
    };
    let w = label_width(Style::Small, &t) + 48;
    let b = p.at(p.c.w - 12 - w, 6, w, 34);
    let code = match by {
        Some(_) => crate::users_page::C_LOCK,
        None => system_cfg::ASK,
    };
    let hit = Hit::App(v.window, code);
    panes::button(s, b, 17, Kind::Ctl, v.hover == hit);
    let q = p.part(b);
    let ink = match by {
        Some(_) => success_text(),
        None => warning_text(),
    };
    s.sign(Sign::Lock, q.at(14, 9, 16, 16), ink, 255);
    q.start(s, Style::Small, q.at(36, 0, w - 46, 34), &t, palette().text);
    hits.push((b, hit));
    w
}

const WALLS: i32 = 155;

/// The theme, the glass, the wallpaper and what the desktop shows. Clicks
/// here go to the desktop (`look_click`): they change how all of it looks.
fn appearance(s: &mut Canvas, hits: &mut Hits, p: &Page, mut y: i32, v: &Shown) {
    let (l, k, hover) = (v.l, v.look, v.hover);
    let hit = |code: u32| Hit::App(v.window, code);
    let q = panel(s, p, y, 237, tr(l, "Theme", "السمة"));
    previews(s, hits, &q, v);
    y += 237 + GAP;
    panes::hair(s, q.at(17, 182, q.c.w - 40, 1));
    let r = q.part(q.at(17, 186, q.c.w - 42, ROW));
    label(s, &r, tr(l, "Accent color", "لون التمييز"));
    let n = Accent::ALL.len() as i32;
    for (i, a) in Accent::ALL.into_iter().enumerate() {
        let pitch = if r.c.w >= 430 { 44 } else { 34 };
        let b = r.at(r.c.w - 26 - pitch * (n - i as i32 - 1), 9, 26, 26);
        let code = hit(C_ACCENT + i as u32);
        if a == k.accent || hover == code {
            let ink = if a == k.accent { 255 } else { 90 };
            for g in [3, 4] {
                s.round_outline(b.grow(g), 9 + g, palette().text, ink);
            }
        }
        s.round_rect(b, 9, a.color(), 255);
        hits.push((b.grow(4), code));
    }

    let q = panel(s, p, y, 109, tr(l, "Liquid Glass", "الزجاج السائل"));
    y += 109 + GAP;
    let head = q.part(q.at(17, -3, q.c.w - 30, ROW));
    switch(s, hits, &head, k.glass, hit(C_GLASS), hover);
    let r = q.part(q.at(17, 27, q.c.w - 31, ROW));
    label(s, &r, tr(l, "Transparency", "الشفافية"));
    let steps = CLARITY_MAX as i32;
    let width = (r.c.w - 147).clamp(115, 228);
    let track = r.at(r.c.w - width, 8, width, 26);
    let at = 60 + 220 * k.clarity.min(CLARITY_MAX) as u32;
    page::slider(s, &r, track, at, k.glass);
    if k.glass {
        for i in 0..=steps {
            let stride = (width - 26) / steps;
            let b = r.at(r.c.w - width + 13 - stride / 2 + i * stride, 0, stride, ROW);
            hits.push((b, hit(C_CLARITY + i as u32)));
        }
    }
    panes::hair(s, q.at(17, 66, q.c.w - 34, 1));
    let r = q.part(q.at(17, 65, q.c.w - 30, ROW));
    let t = tr(l, "Adaptive edge lighting", "إضاءة الحواف التلقائية");
    label(s, &r, t);
    switch(s, hits, &r, k.daylight, hit(C_DAYLIGHT), hover);

    let q = panel(s, p, y, WALLS, tr(l, "Wallpaper", "الخلفية"));
    y += WALLS + GAP + 16;
    let n = 5;
    let w = (q.c.w - 36 - 12 * (n - 1)) / n;
    for (i, a) in Wallpaper::ALL.into_iter().take(4).enumerate() {
        let r = q.at(18 + i as i32 * (w + 12), 42, w, 70);
        let code = hit(C_WALL + i as u32);
        if (!v.prefs.photo && a == k.wallpaper) || hover == code {
            let ink = if a == k.wallpaper { 255 } else { 110 };
            for g in [3, 4] {
                s.round_outline(r.grow(g), 9 + g, accent(), ink);
            }
        }
        crate::theme::preview(s, r, i);
        let name = gui::fit(
            if w > 100 { Style::Body } else { Style::Small },
            if i == 3 && l == Lang::En {
                "Desert Night"
            } else {
                a.name(l == Lang::Ar)
            },
            w + 8,
        );
        s.label_center(
            if w > 100 { Style::Body } else { Style::Small },
            r.x,
            w,
            r.y + 76,
            &name,
            palette().text,
        );
        hits.push((Rect::new(r.x, r.y, w, 98), code));
    }

    let r = q.at(18 + 4 * (w + 12), 42, w, 70);
    if v.prefs.error || v.prefs.photo {
        s.round_outline(
            r.grow(2),
            12,
            if v.prefs.error {
                error_text()
            } else {
                accent()
            },
            255,
        );
    }
    let ink = if v.hover == hit(PHOTO) {
        accent()
    } else {
        palette().soft
    };
    s.round_outline(r, 10, ink, 64);
    let (x, cy) = (r.x + w / 2, r.y + 35);
    s.line(x - 8, cy, x + 8, cy, 2, ink);
    s.line(x, cy - 8, x, cy + 8, 2, ink);
    hits.push((Rect::new(r.x, r.y, w, 98), hit(PHOTO)));
    let name = if v.prefs.error {
        tr(l, "Try again", "حاول مجددًا")
    } else if v.prefs.photo {
        if v.users.2 {
            tr(l, "My photo", "صورتي")
        } else {
            tr(l, "Until lock", "حتى القفل")
        }
    } else {
        tr(l, "Add photo", "إضافة صورة")
    };
    let st = if w > 100 { Style::Body } else { Style::Small };
    s.label_center(
        st,
        r.x,
        w,
        r.y + 76,
        &gui::fit(st, name, w + 8),
        palette().text,
    );
    let q = panel(s, p, y, tall(4), tr(l, "Desktop", "سطح المكتب"));
    let plain = row(s, &q, 3);
    label(s, &plain, tr(l, "Plain blue wallpaper", "خلفية زرقاء سادة"));
    switch(
        s,
        hits,
        &plain,
        k.wallpaper == Wallpaper::ALL[4],
        hit(C_WALL
            + if k.wallpaper == Wallpaper::ALL[4] {
                0
            } else {
                4
            }),
        hover,
    );
    y += tall(4) + 8;
    let shown = [
        (
            tr(l, "Icons on the desktop", "الأيقونات على سطح المكتب"),
            k.icons,
            C_ICONS,
        ),
        (
            tr(l, "Clock and system monitor", "الساعة ومراقب النظام"),
            k.widgets,
            C_WIDGETS,
        ),
        (
            tr(
                l,
                "Processor and memory in the top bar",
                "المعالج والذاكرة في الشريط العلوي",
            ),
            k.meters,
            C_METERS,
        ),
    ];
    for (n, (text, on, code)) in shown.into_iter().enumerate() {
        let r = row(s, &q, n as i32);
        label(s, &r, text);
        switch(s, hits, &r, on, hit(code), hover);
    }
    let t = tr(
        l,
        "Silk and Tassili follow the theme.",
        "حرير سفار وطاسيلي يتبعان السمة.",
    );
    notes(s, p, y, t);
}

const PREVIEW: i32 = 216;

/// Use only the properties actually reported by the Sefar display driver.
fn display(s: &mut Canvas, hits: &mut Hits, p: &Page, mut y: i32, v: &Shown) {
    let (l, d, hover) = (v.l, v.display, v.hover);
    let hit = |code: u32| Hit::App(v.window, code);
    let (text, soft) = (palette().text, palette().soft);
    let now = d.picture.or(d.firmware);
    let sized =
        |m: Option<(u32, u32)>| m.map_or(String::from("—"), |(w, h)| format!("{w} × {h}"));
    let size = sized(now);
    let selectable = d.driver && !d.modes.is_empty() && v.mode_left.is_none();
    if v.mode_left.is_none() {
        screen(s, v.picture, p.c.x + p.c.w / 2, p.c.y + y + 2);
        let t = tr(l, "Main Display", "الشاشة الرئيسية");
        s.label_center(Style::Body, p.c.x, p.c.w, p.c.y + y + 178, t, text);
        y += PREVIEW;
    }
    let rows = tall(4 + v.scale.is_some() as i32);
    let q = panel(s, p, y, rows, tr(l, "Screen", "الشاشة"));
    y += rows + 8;
    // Its brightness: the driver's five steps, with its safe minimum.
    let r = row(s, &q, 0);
    label(s, &r, tr(l, "Brightness", "السطوع"));
    let part = d.brightness.map_or("—".into(), |v| format!("{v}%"));
    r.end(s, Style::Body, r.at(r.c.w - 54, 0, 54, ROW), &part, soft);
    let w = (r.c.w - 250).clamp(60, 180);
    let track = r.at(r.c.w - 66 - w, (ROW - 26) / 2, w, 26);
    page::slider(
        s,
        &r,
        track,
        d.brightness.unwrap_or(0).min(100) * 10,
        d.driver,
    );
    if d.driver {
        let mut from = 0;
        for (i, level) in BRIGHT_LEVELS.iter().enumerate() {
            let to = BRIGHT_LEVELS.get(i + 1).map_or(100, |n| (level + n) / 2) as i32;
            let b = r.at(
                r.c.w - 66 - w + w * from / 100,
                0,
                w * (to - from) / 100,
                ROW,
            );
            hits.push((b, hit(C_BRIGHT + i as u32)));
            from = to;
        }
    }
    let r = row(s, &q, 1);
    label(s, &r, tr(l, "Resolution", "الدقة"));
    if selectable {
        let w = label_width(Style::Body, &size) + 62;
        let b = r.at(r.c.w - w, 4, w, 34);
        let code = hit(C_MODES);
        r.button(s, b, Kind::Ctl, None, "", hover == code, false);
        let i = r.part(b);
        i.start(s, Style::Body, i.at(16, 0, w - 46, 34), &size, text);
        let a = i.at(w - 32, 8, 18, 18);
        let (x, y, k) = (a.x + 9, a.y + 9, if v.modes { -1 } else { 1 });
        s.line(x - 5, y - 2 * k, x, y + 3 * k, 2, text);
        s.line(x, y + 3 * k, x + 5, y - 2 * k, 2, text);
        hits.push((b, code));
    } else {
        r.end(s, Style::Body, r.at(r.c.w - 200, 0, 200, ROW), &size, soft);
    }
    if let Some(now) = v.scale {
        let r = row(s, &q, 4);
        label(s, &r, tr(l, "Size of everything", "حجم العناصر"));
        let all = [
            ("100%", now == 1, hit(C_SCALE)),
            ("200%", now == 2, hit(C_SCALE_END)),
        ];
        choices(s, hits, &r, &all, hover);
    }
    let card = d
        .card
        .map_or("—".into(), |(a, b)| format!("{a:04X}:{b:04X}"));
    for (n, name, value) in [
        (2, tr(l, "Boot resolution", "دقة الإقلاع"), sized(d.firmware)),
        (3, tr(l, "Graphics adapter", "بطاقة الرسوميات"), card),
    ] {
        let r = row(s, &q, n);
        label(s, &r, name);
        r.end(s, Style::Body, r.at(r.c.w - 200, 0, 200, ROW), &value, soft);
    }
    if let Some(secs) = v.mode_left {
        y += GAP - 8;
        let t = tr(l, "Keep this resolution?", "هل تبقي هذه الدقة؟");
        let q = panel(s, p, y, tall(1), t);
        y += tall(1) + 8;
        let r = row(s, &q, 0);
        let keep = tr(l, "Keep", "أبقِها");
        let back = format!("{} ({})", tr(l, "Go back", "ارجع"), secs);
        let mut end = r.c.w;
        for (t, code, kind) in [
            (keep, C_MODE_KEEP, Kind::On),
            (back.as_str(), C_MODE_BACK, Kind::Ctl),
        ] {
            let w = label_width(Style::Strong, t) + 36;
            let b = r.at(end - w, 3, w, 36);
            end -= w + 8;
            r.button(s, b, kind, None, t, hover == hit(code), false);
            hits.push((b, hit(code)));
        }
        let why = tr(
            l,
            "With no answer it goes back by itself.",
            "إن لم تُجب ترجع وحدها.",
        );
        r.start(s, Style::Small, r.at(0, 0, end - 8, ROW), why, soft);
    }
    if !v.display_note.is_empty() {
        notes(s, p, y, v.display_note);
    } else if !d.driver {
        let t = tr(
            l,
            "Firmware display. Open a signed .sr driver in Files to change modes.",
            "شاشة الإقلاع. افتح درايفر .sr موقعًا من الملفات لتغيير الدقة.",
        );
        notes(s, p, y, t);
    }
}

/// The computer's screen on its stand, with the wallpaper on it.
fn screen(s: &mut Canvas, bg: &Canvas, cx: i32, y: i32) {
    let (w, h) = (208, 130);
    let x = cx - w / 2;
    let stand = palette().muted;
    s.round_rect(Rect::new(cx - 9, y + h + 8, 18, 22), 3, stand, 150);
    s.round_rect(Rect::new(cx - 35, y + h + 28, 70, 6), 3, stand, 200);
    let frame = Rect::new(x - 6, y, w + 12, h + 12);
    panes::shadow(s, frame, 14, gui::look::SHADOW_CARD);
    s.round_rect(frame, 14, INK, 255);
    let inner = Rect::new(x, y + 6, w, h);
    let area = inner.intersect(&s.clip);
    for py in area.y..area.y + area.h {
        let sy = (py - inner.y) * bg.h / h;
        for px in area.x..area.x + area.w {
            let sx = (px - x) * bg.w / w;
            let a = gui::rr_cover(inner, 9, px, py);
            s.mix(px, py, bg.px[(sy * bg.w + sx) as usize], (a * 16).min(255));
        }
    }
}

/// What the assistant may do: whether there is one, and the rules, from the
/// policy file, which nothing can write.
fn security(s: &mut Canvas, hits: &mut Hits, p: &Page, mut y: i32, v: &Shown) {
    let l = v.l;
    let (text, soft) = (palette().text, palette().soft);
    let q = p.part(p.at(0, y, p.c.w, 72));
    page::card(s, q.c);
    let at = q.at(18, 22, 28, 28);
    icon(s, Icon::Agent, at.x + 2, at.y + 2, 24, false);
    let w = q.c.w - 150;
    let t = tr(l, "AI assistant", "المساعد الذكي");
    q.start(s, Style::Strong, q.at(60, 14, w, 22), t, text);
    let t = tr(
        l,
        "Off removes it from the system",
        "الإيقاف يُخرجه من النظام كلياً",
    );
    q.start(s, Style::Small, q.at(60, 37, w, 20), t, soft);
    let b = q.at(q.c.w - 70, 23, 52, 26);
    let code = Hit::App(v.window, C_AI);
    q.switch(s, b, os::stat(NOAI).is_err(), v.hover == code);
    hits.push((b, code));
    y += 72 + GAP;

    let policy = os::users::read_file(POLICY).unwrap_or_default();
    let rules: Vec<Vec<&str>> = policy
        .lines()
        .map(|a| a.split_whitespace().collect::<Vec<_>>())
        .filter(|f| f.len() == 3 && f[0] == "tool")
        .collect();
    const STEP: i32 = 30;
    let h = FIRST + 8 + rules.len() as i32 * STEP + 34;
    let t = tr(l, "What the assistant may do", "ما يُسمح للمساعد بفعله");
    let q = panel(s, p, y, h, t);
    let from = format!("{} {}", tr(l, "from", "من"), POLICY);
    let w = q.c.w - 36;
    q.end(
        s,
        Style::Small,
        q.at(18 + w / 2, 12, w / 2, 20),
        &from,
        soft,
    );
    for (n, f) in rules.iter().enumerate() {
        let r = q.part(q.at(18, FIRST + 8 + n as i32 * STEP, w, STEP));
        r.start(
            s,
            Style::Body,
            r.at(0, 0, w, STEP),
            &tool_name(f[1], l),
            soft,
        );
        let (t, ink) = match f[2] {
            "allow" => (tr(l, "Allow", "مسموح"), success_text()),
            "confirm" => (tr(l, "Ask me", "اسألني"), warning_text()),
            _ => (tr(l, "Never", "أبداً"), error_text()),
        };
        page::chip(s, &r, w, t, ink);
    }
    let roots = policy
        .lines()
        .find_map(|x| x.strip_prefix("write_roots"))
        .map_or(String::new(), |r| {
            r.split_whitespace().collect::<Vec<_>>().join("  ")
        });
    let t = format!("{}  {}", tr(l, "May write in:", "يكتب في:"), roots);
    q.start(s, Style::Small, q.at(18, h - 32, w, 20), &t, soft);
    let t = tr(
        l,
        "Enforced twice: by the assistant's gateway and by the kernel sandbox.",
        "تُفرض مرتين: في بوابة المساعد وفي عزل النواة.",
    );
    let y = notes(s, p, y + h + 8, t) + 10;
    links(
        s,
        hits,
        p,
        y,
        v,
        &[
            (tr(l, "Automatic lock", "القفل التلقائي"), 13),
            (
                tr(l, "Apps on this computer", "التطبيقات على هذا الحاسوب"),
                15,
            ),
        ],
    );
}

/// A card with buttons to other pages, for the pages not made of rows.
fn links(s: &mut Canvas, hits: &mut Hits, p: &Page, y: i32, v: &Shown, all: &[(&str, u32)]) {
    pages::Flow {
        s,
        hits,
        p: *p,
        y,
        v,
    }
    .links(all);
}

/// The assistant's DeepSeek API key (typed hidden).
fn assistant(s: &mut Canvas, hits: &mut Hits, p: &Page, y: i32, v: &Shown) -> i32 {
    let (l, hover) = (v.l, v.hover);
    let (text, soft) = (palette().text, palette().soft);
    let saved = os::stat(AI_KEY).is_ok();
    let h = if v.note.is_empty() { 152 } else { 178 };
    let q = p.part(p.at(0, y, p.c.w, h));
    page::card(s, q.c);
    let ink = if saved {
        success_text()
    } else {
        palette().muted
    };
    let at = q.at(18, 18, 28, 28);
    seal(s, at.x + 14, at.y + 14, 11, ink);
    let w = q.c.w - 78;
    let t = tr(l, "DeepSeek, over https", "الاتصال بـDeepSeek عبر https");
    q.start(s, Style::Strong, q.at(60, 12, w, 22), t, text);
    let t = if saved {
        tr(
            l,
            "A key is saved: the assistant talks to DeepSeek directly",
            "يوجد مفتاح محفوظ: المساعد يتصل بـDeepSeek مباشرة",
        )
    } else {
        tr(
            l,
            "No key: the assistant uses its built-in planner",
            "لا يوجد مفتاح: المساعد يستعمل مخطّطه المدمج",
        )
    };
    q.start(s, Style::Small, q.at(60, 35, w, 20), t, soft);
    panes::hair(s, q.at(18, 70, q.c.w - 36, 1));
    // The field: dots only, never the characters.
    let bw = 96;
    let f = q.at(18, 88, q.c.w - 36 - 2 * (bw + 8), 44);
    let n = v.key_len.min(((f.w - 70) / 9).max(0) as usize);
    let dots = "•".repeat(n);
    let hint = tr(l, "API key: type or paste it", "اكتب مفتاح API أو الصقه");
    q.plain_field(s, f, &dots, true, false, Some(Sign::Lock), hint);
    for (i, code, kind, t) in [
        (1, C_KEY_SAVE, Kind::On, tr(l, "Save", "حفظ")),
        (0, C_KEY_REMOVE, Kind::Ctl, tr(l, "Remove", "إزالة")),
    ] {
        let b = q.at(q.c.w - 18 - bw - i * (bw + 8), 88, bw, 44);
        let hit = Hit::App(v.window, code);
        q.button(s, b, kind, None, t, hover == hit, false);
        hits.push((b, hit));
    }
    if !v.note.is_empty() {
        let at = q.at(18, 142, q.c.w - 36, 24);
        q.start(s, Style::Body, at, v.note, warning_text());
    }
    let mut y = y + h + 12;
    for t in [
        tr(
            l,
            "The key is kept in /disk/secrets/ai.key, private to you. The kernel hides that folder from the assistant and from every program it runs: only the connection to api.deepseek.com uses it.",
            "يُحفظ المفتاح في ‎/disk/secrets/ai.key‎، خاصًا بك. تُخفي النواة هذا المجلد عن المساعد وعن كل برنامج يشغّله: لا يستعمله إلا الاتصال بـapi.deepseek.com.",
        ),
        tr(
            l,
            "Your requests go to DeepSeek, under DeepSeek's terms.",
            "تُرسل طلباتك إلى DeepSeek وتخضع لشروطها.",
        ),
    ] {
        y = notes(s, p, y, t) + 6;
    }
    y
}

fn tool_name(tool: &str, l: Lang) -> String {
    let (en, ar) = match tool {
        "list_dir" => ("List folders", "عرض المجلدات"),
        "read_file" => ("Read files", "قراءة الملفات"),
        "system_info" => ("Read system status", "قراءة حالة النظام"),
        "processes" => ("List programs", "عرض البرامج"),
        "ping" => ("Ping a host", "اختبار الاتصال"),
        "make_dir" => ("Make folders", "إنشاء المجلدات"),
        "write_file" => ("Write files", "كتابة الملفات"),
        "delete" => ("Delete files", "حذف الملفات"),
        "http_get" => ("Fetch web pages", "جلب صفحات الويب"),
        "run" => ("Run programs", "تشغيل البرامج"),
        other => return other.into(),
    };
    tr(l, en, ar).into()
}
