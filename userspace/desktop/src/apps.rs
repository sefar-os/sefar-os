// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The built-in apps: Terminal (and the Assistant, which is a terminal
//! running `/bin/ai -i`), Files, System Monitor, Activity and Settings.

use crate::edit::Place;
use crate::events::{self, Kind};
use crate::page::{self, Page};
use crate::panes;
use crate::theme::*;
use crate::{Bar, Hit, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::look::{Accent, CARD_RADIUS, CLARITY_MAX, Look, Wallpaper};
use gui::{Canvas, Rect, Style, blend, fit, label_width};
use libsefar as os;

/// Creating this file switches the AI assistant off (see docs/ai.md).
pub const NOAI: &str = "/disk/noai";
pub const POLICY: &str = "/etc/ai/policy";

pub use crate::term::Term;

// One for each open window, a handful at a time: no need to box the big ones.
#[allow(clippy::large_enum_variant)]
pub enum App {
    Term(Term),
    Chat(crate::chat::Chat),
    Files(crate::files::Files),
    Monitor,
    Activity {
        filter: u32,
        raw: bool,
    },
    Settings {
        tab: u32,
        /// The API key being typed (Assistant tab); never drawn, only dots.
        key: String,
        /// The result of the last key action.
        note: String,
    },
    Install(crate::installer::Installer),
    /// Installing a .sr file (userspace/desktop/src/pkginstall.rs).
    Package(alloc::boxed::Box<crate::pkginstall::PkgInstall>),
    /// Copying, moving or deleting that takes long (filejob.rs).
    Job(alloc::boxed::Box<crate::filejob::Job>),
    /// Try or install, and the language (handled by the desktop itself).
    Welcome,
    /// A Linux program's window, drawn through Wayland.
    Wayland(crate::wayland::Key),
}

// Click codes inside apps.
const C_FILTER: u32 = 100;
const C_RAW: u32 = 110;
pub const C_TAB: u32 = 200;
/// The Settings tabs by number, in the order the side bar shows them.
pub const TABS: [u32; 18] = [8, 4, 6, 7, 9, 10, 11, 12, 13, 1, 14, 15, 16, 17, 5, 0, 3, 2];
/// Settings > Sound (opened from the sound panel).
pub const TAB_SOUND: u32 = 7;
// Settings > Appearance. The desktop takes these clicks (`look_click`):
// they change how all of it looks, not only this window.
pub const C_ACCENT: u32 = 5000;
pub const C_GLASS: u32 = 5010;
pub const C_CLARITY: u32 = 5020;
pub const C_WALL: u32 = 5030;
pub const C_ICONS: u32 = 5040;
pub const C_WIDGETS: u32 = 5041;
pub const C_LIGHT: u32 = 5043;
pub const C_DARK: u32 = 5044;
pub const C_METERS: u32 = 5042;
pub const C_DAYLIGHT: u32 = 5045;
// Settings > Display: a mode (by its place in the driver's list), and the
// answer to "Keep this resolution?". The desktop takes these clicks.
pub const C_MODE: u32 = 5100;
pub const C_MODE_KEEP: u32 = 5150;
pub const C_MODE_BACK: u32 = 5151;
// Settings > Display > Brightness: BRIGHT_LEVELS[code - C_BRIGHT].
pub const C_BRIGHT: u32 = 5160;
pub const BRIGHT_LEVELS: [u32; 5] = [20, 40, 60, 80, 100];
pub const C_BRIGHT_END: u32 = C_BRIGHT + BRIGHT_LEVELS.len() as u32 - 1;
// Settings > Display > Size: 100%, 200%.
pub const C_SCALE: u32 = 5170;
pub const C_SCALE_END: u32 = C_SCALE + 1;
pub const C_AI: u32 = 222;
pub const C_KEY_SAVE: u32 = 220;
pub const C_KEY_REMOVE: u32 = 221;
/// The assistant's DeepSeek API key (ai reads it before its sandbox; the
/// kernel hides /disk/secrets from every sandboxed process).
pub const AI_KEY: &str = "/disk/secrets/ai.key";

/// Save the typed key (private to the person: mode 0600) and forget it.
pub fn save_key(key: &mut String, note: &mut String, l: Lang) {
    let k = key.trim();
    if k.len() < 8 || k.bytes().any(|b| !(0x21..0x7f).contains(&b)) {
        *note = tr(
            l,
            "That does not look like an API key.",
            "هذا لا يبدو مفتاح API.",
        )
        .into();
        return;
    }
    let _ = os::mkdir("/disk/secrets");
    let _ = os::chmod("/disk/secrets", 0o700);
    let ok = os::users::write_file(AI_KEY, k).is_ok() && os::chmod(AI_KEY, 0o600).is_ok();
    // Overwrite before dropping, so the key does not linger in the heap.
    unsafe { key.as_bytes_mut().fill(0) };
    key.clear();
    *note = if ok {
        os::audit("assistant API key saved in Settings");
        tr(
            l,
            "Saved. The assistant now uses DeepSeek.",
            "حُفظ. يستخدم المساعد الآن DeepSeek.",
        )
        .into()
    } else {
        tr(l, "Could not save the key.", "تعذّر حفظ المفتاح.").into()
    };
}

/// Read once a second what Files would otherwise read on every redraw.
pub fn refresh() {
    crate::files::refresh();
}

impl App {
    pub fn files() -> App {
        App::Files(crate::files::Files::new())
    }

    /// Show the folder `to` (a Files window; the top bar's Places menu).
    pub fn go(&mut self, to: String) {
        if let App::Files(f) = self {
            f.go(to);
        }
    }

    /// The window was resized to content area `c`.
    pub fn resized(&mut self, c: Rect) {
        if let App::Term(t) = self {
            t.resize((c.w - 48) / 8, (c.h - 36) / 16);
        }
    }

    /// What is being looked at (a folder, a filter, a tab): when it
    /// changes, the window scrolls back to the top.
    pub fn view_key(&self) -> String {
        match self {
            App::Files(f) => f.view_key(),
            App::Activity { filter, raw } => format!("{filter}{raw}"),
            App::Settings { tab, .. } => format!("{tab}"),
            _ => String::new(),
        }
    }

    pub fn click(&mut self, code: u32, l: Lang) {
        match self {
            App::Files(f) => f.click(code, l),
            App::Activity { filter, raw } => {
                if code == C_RAW {
                    *raw = !*raw;
                } else if code >= C_FILTER {
                    *filter = code - C_FILTER;
                }
            }
            App::Install(st) => st.click(code),
            App::Package(st) => st.click(code),
            App::Settings { tab, key, note } => {
                if code == C_KEY_SAVE {
                    save_key(key, note, l);
                } else if code == C_KEY_REMOVE {
                    *note = if os::unlink(AI_KEY).is_ok() {
                        os::audit("assistant API key removed in Settings");
                        tr(l, "Key removed.", "أُزيل المفتاح.").into()
                    } else {
                        tr(l, "There is no saved key.", "لا يوجد مفتاح محفوظ.").into()
                    };
                } else if code == C_AI {
                    if os::stat(NOAI).is_ok() {
                        let _ = os::unlink(NOAI);
                    } else {
                        let _ = os::users::write_file(NOAI, "");
                    }
                    os::audit("assistant switched on or off in Settings");
                } else if (C_TAB..C_TAB + TABS.len() as u32).contains(&code) {
                    *tab = code - C_TAB;
                }
            }
            _ => {}
        }
    }
}

/// A click in Settings > Appearance: the look it chooses, or None if it is
/// not one of that page's controls.
pub fn look_click(code: u32, mut k: Look) -> Option<Look> {
    let at = |base: u32, n: usize| (base..base + n as u32).contains(&code);
    match code {
        C_LIGHT => k.light = true,
        C_DARK => k.light = false,
        C_GLASS => k.glass = !k.glass,
        C_ICONS => k.icons = !k.icons,
        C_WIDGETS => k.widgets = !k.widgets,
        C_METERS => k.meters = !k.meters,
        C_DAYLIGHT => k.daylight = !k.daylight,
        _ if at(C_ACCENT, Accent::ALL.len()) => k.accent = Accent::ALL[(code - C_ACCENT) as usize],
        _ if at(C_CLARITY, CLARITY_MAX as usize + 1) => k.clarity = (code - C_CLARITY) as u8,
        _ if at(C_WALL, Wallpaper::ALL.len()) => {
            k.wallpaper = Wallpaper::ALL[(code - C_WALL) as usize]
        }
        _ => return None,
    }
    Some(k)
}

/// Draw the content of window `i` into its content area `c` (clip is set).
pub fn draw(ui: &mut Ui, i: usize, focused: bool, c: Rect) {
    let mut hits: Vec<(Rect, Hit)> = Vec::new();
    let l = ui.lang;
    let hover = ui.hover;
    let trust = ui.wins[i].trust();
    let scroll = ui.wins[i].scroll;
    let mut bar: Option<Bar> = None;
    // Fixed layouts, drawn at their natural height and scrolled when the
    // window is made smaller than that.
    let natural = match ui.wins[i].app {
        App::Install(_) => 560,
        App::Package(_) => 400,
        App::Job(_) => crate::filejob::SIZE.1,
        App::Welcome => 420,
        _ => 0,
    };
    let full = c;
    let c = if natural > full.h {
        let pos = scroll.clamp(0, natural - full.h);
        bar = Some(Bar {
            track: Rect::new(full.x + full.w - 16, full.y + 6, 12, full.h - 12),
            total: natural,
            visible: full.h,
            pos,
            step: 48,
        });
        Rect::new(full.x, full.y - pos, full.w - 14, natural)
    } else {
        full
    };
    if let App::Wayland(k) = ui.wins[i].app {
        let scene = &mut ui.scene;
        if let Some(wl) = ui.wl.as_ref()
            && let Some(v) = wl.window(k)
        {
            let clip = scene.clip;
            let win = &ui.wins[i];
            let corners = (!win.max).then(|| Corners::keep(scene, win.r, clip));
            if (v.geo.2, v.geo.3) != (c.w, c.h)
                && v.app_id == "org.sefar.browser"
                && v.w > 0
                && v.h > 0
                && v.geo == (0, 0, v.w, v.h)
            {
                // Show the last browser frame while Chromium relayouts.
                resize_preview(scene, &v, c);
            } else {
                if v.geo.2 < c.w || v.geo.3 < c.h {
                    scene.fill(c, 0x000000);
                }
                blit(
                    scene,
                    &v,
                    c.x,
                    c.y,
                    clip,
                    ui.blt.for_damage(clip.w * clip.h),
                );
            }
            if let Some(k) = corners {
                k.put(scene, false);
            }
            // Menus may reach past the window: only the screen limits them.
            let screen = Rect::new(0, 0, scene.w, scene.h);
            for (x, y, p) in wl.popups(k) {
                blit(scene, &p, c.x + x, c.y + y, screen, None);
            }
        } else {
            scene.fill(c, 0x000000);
        }
        return;
    }
    let mode_left = ui.mode_left();
    let wifi = matches!(ui.wins[i].app, App::Monitor) && ui.wifi_in_use();
    let id = ui.wins[i].id;
    let modes = ui.modes_open();
    let keyboard = ui.keyboard();
    let scene = &mut ui.scene;
    match &ui.wins[i].app {
        App::Wayland(_) => {} // drawn above
        App::Term(t) => {
            let r = Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8);
            panes::draw(scene, r, CARD_RADIUS, panes::Kind::Term);
            hits.push((r, Hit::Field(Place::Term(id))));
            crate::term_view::draw(scene, t, c.x + 24, c.y + 14);
            let total = t.history.len() as i32 + t.rows;
            bar = Some(Bar {
                track: Rect::new(c.x + c.w - 22, c.y + 12, 12, c.h - 32),
                total,
                visible: t.rows,
                pos: total - t.rows - t.view,
                step: 3,
            });
            if t.view > 0 {
                let tag = tr(
                    l,
                    "Scrolled back · type to return",
                    "سجل سابق · اكتب للعودة",
                );
                let tw = label_width(Style::Small, tag) + 28;
                let r = Rect::new(c.x + c.w - tw - 34, c.y + c.h - 46, tw, 28);
                panes::draw(scene, r, 14, panes::Kind::Menu);
                scene.label_center(Style::Small, r.x, r.w, r.y + 5, tag, palette().text);
            }
            if t.view == 0 && t.alive && focused && t.cursor_on {
                let cur = Rect::new(c.x + 24 + t.cx * 8, c.y + 14 + t.cy * 16 + 13, 8, 2);
                scene.fill(cur, trust.color());
            }
            if let Some(text) = &t.ask {
                crate::edit::draw_ask(scene, &mut hits, i, c, text, hover, l);
            }
        }
        App::Files(f) => {
            let v = crate::files::View {
                f,
                id,
                scroll,
                focused,
            };
            crate::files::draw(scene, &mut hits, i, c, &v, hover, l, &mut bar);
        }
        App::Chat(chat) => {
            let (input, b) = crate::chat::draw(scene, chat, c, focused, l, scroll);
            hits.push((
                crate::chat::typing_area(input, l),
                Hit::Field(Place::Chat(id)),
            ));
            bar = Some(b);
        }
        App::Monitor => {
            let with = crate::monitor::With {
                apps: &ui.user_apps,
                picture: (scene.w, scene.h),
                wifi,
                online: ui.net.1,
                window: i,
                id,
                scroll,
                focused,
                hover,
                l,
            };
            bar = crate::monitor::draw(scene, &mut hits, c, &mut ui.monitor, &with);
        }
        App::Activity { filter, raw } => {
            draw_activity(
                scene, &mut hits, i, c, &ui.audit, *filter, *raw, hover, l, scroll, &mut bar,
            );
        }
        App::Settings { tab, key, note } => {
            let v = crate::settings::Shown {
                prefs: &ui.preferences,
                wifi: &ui.wifi,
                programs: &ui.user_apps,
                window: i,
                tab: *tab,
                key_len: key.len(),
                note,
                keyboard,
                look: ui.look,
                users: (&ui.users_pg, &ui.user, ui.installed, ui.access.avatar),
                display: &ui.display,
                mode_left,
                display_note: &ui.display_note,
                scale: gui::look::can_double(ui.scr.size).then_some(ui.scr.scale),
                picture: &ui.bg,
                modes,
                scroll,
                hover,
                l,
            };
            crate::settings::draw(scene, &mut hits, c, &v, &mut ui.sound, &mut bar);
        }
        App::Install(st) => {
            let now = os::sysinfo().uptime_ms;
            crate::installer::draw(scene, &mut hits, i, c, st, hover, l, now);
        }
        App::Welcome => crate::installer::draw_welcome(scene, &mut hits, i, c, hover, l),
        App::Job(j) => crate::filejob::draw(scene, &mut hits, i, c, j, hover, l),
        App::Package(st) => {
            let now = os::sysinfo().uptime_ms;
            crate::pkginstall::draw(scene, &mut hits, i, c, st, hover, l, now);
        }
    }
    if let Some(b) = &bar
        && b.total > b.visible
    {
        let hot = ui.hover == Hit::Scroll(i) || ui.scroll_drag_of(i);
        if hot || !matches!(ui.wins[i].app, App::Settings { .. }) || b.pos > 0 {
            crate::draw_bar(&mut ui.scene, b, hot);
        }
        hits.push((b.track, Hit::Scroll(i)));
    }
    ui.wins[i].bar = bar;
    for (r, h) in hits {
        ui.hit(r.intersect(&full), h);
    }
}

/// Activity: what the kernel wrote down, in short sentences.
#[allow(clippy::too_many_arguments)]
fn draw_activity(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    c: Rect,
    audit: &[String],
    filter: u32,
    raw: bool,
    hover: Hit,
    l: Lang,
    scroll: i32,
    bar_out: &mut Option<Bar>,
) {
    let k = palette();
    let p = Page::new(Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8), l);
    let (cw, ch) = (p.c.w, p.c.h);
    let evs: Vec<events::Event> = audit
        .iter()
        .filter_map(|a| events::describe(a, l))
        .collect();
    let count = |k: Kind| evs.iter().filter(|e| e.kind == k).count();
    // Which of them, and the log as it is.
    let names = [
        tr(l, "All", "الكل"),
        tr(l, "Agents", "الوكلاء"),
        tr(l, "Refused", "المرفوض"),
    ];
    let code = |n: usize| Hit::App(wi, C_FILTER + n as u32);
    let hot = (0..3).find(|n| hover == code(*n));
    let sw = Page::segments_width(&names, 16);
    let r = p.at(3, 7, sw, 36);
    let on = if raw { usize::MAX } else { filter as usize };
    for (n, r) in p
        .segments(s, r, &names, &[], on, hot)
        .into_iter()
        .enumerate()
    {
        hits.push((r, code(n)));
    }
    let t = tr(l, "Raw log", "السجل الخام");
    let bw = Page::button_width(false, t);
    let r = p.at(cw - 3 - bw, 7, bw, 36);
    let hit = Hit::App(wi, C_RAW);
    let kind = if raw {
        panes::Kind::On
    } else {
        panes::Kind::Ctl
    };
    p.button(s, r, kind, None, t, hover == hit, false);
    hits.push((r, hit));
    // The three counts.
    let w = (cw - 16) / 3;
    for (n, (name, v, ink)) in [
        (
            tr(l, "Requests to you", "طلبات إليك"),
            count(Kind::Request),
            warning_text(),
        ),
        (
            tr(l, "You allowed", "سمحتَ بها"),
            count(Kind::Allowed),
            success_text(),
        ),
        (
            tr(l, "Refused or blocked", "رُفضت أو مُنعت"),
            count(Kind::Refused),
            error_text(),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let q = p.part(p.at(n as i32 * (w + 8), 52, w, 78));
        page::card(s, q.c);
        q.start(s, Style::Body, q.at(16, 11, w - 32, 22), name, k.soft);
        q.start(
            s,
            Style::Title,
            q.at(16, 35, w - 32, 32),
            &format!("{v}"),
            ink,
        );
    }
    // The list.
    let q = p.part(p.at(0, 138, cw, ch - 138 - 30));
    page::card(s, q.c);
    let note = tr(
        l,
        "Written by the kernel. Programs cannot change it.",
        "تكتبه النواة، ولا تستطيع البرامج تغييره.",
    );
    p.start(
        s,
        Style::Small,
        p.at(10, ch - 25, cw - 20, 22),
        note,
        k.soft,
    );
    let (h, wide) = (q.c.h, cw - 36);
    let kept: Vec<&events::Event> = evs
        .iter()
        .rev()
        .filter(|e| match filter {
            1 => e.agent,
            2 => e.kind == Kind::Refused,
            _ => true,
        })
        .collect();
    let (total, step) = if raw {
        (audit.len() as i32, 19)
    } else {
        (kept.len() as i32, 54)
    };
    let fits = ((h - 14) / step).max(1);
    let first = scroll.clamp(0, (total - fits).max(0));
    *bar_out = Some(Bar {
        track: q.at(cw - 13, 10, 12, h - 20),
        total,
        visible: fits,
        pos: first,
        step: if raw { 3 } else { 1 },
    });
    if raw {
        // As it was written: always from the left.
        let lines = audit.iter().rev().skip(first as usize);
        for (n, line) in lines.take(fits as usize).enumerate() {
            let t = fit(Style::Small, line.trim_end(), wide);
            let y = q.c.y + 8 + n as i32 * step;
            s.label(Style::Small, q.c.x + 18, y, &t, k.soft);
        }
        return;
    }
    let now = os::sysinfo().uptime_ms / 1000;
    let shown = kept.iter().skip(first as usize).take(fits as usize);
    for (n, e) in shown.enumerate() {
        let r = q.part(q.at(18, 7 + n as i32 * step, wide, step));
        if n > 0 {
            panes::hair(s, r.at(0, 0, wide, 1));
        }
        let dot = r.at(0, 13, 10, 10);
        s.disc(dot.x + 5, dot.y + 5, 5, e.kind.color(), 255);
        let t = format!("{} · {}", e.who, e.text);
        r.start(s, Style::Body, r.at(24, 7, wide - 24, 22), &t, k.text);
        let t = format!("{} · pid {}", events::ago(now, e.secs, l), e.pid);
        r.start(s, Style::Small, r.at(24, 29, wide - 24, 18), &t, k.soft);
    }
    if kept.is_empty() {
        let t = tr(l, "Nothing here yet.", "لا شيء هنا بعد.");
        q.start(s, Style::Body, q.at(18, 14, wide, 24), t, k.soft);
    }
}

/// The side of the window `w`, whose frame is `r`: the strip of it that is
/// glass, on the screen. None: all of it is one page.
pub fn side(w: &crate::Win, r: Rect, l: Lang) -> Option<Rect> {
    let c = w.content();
    let (wide, foot) = match &w.app {
        App::Files(f) => (crate::files::side(c.w)?, crate::files::foot(f)),
        App::Settings { .. } => (crate::settings::side(c.w), 0),
        _ => return None,
    };
    let wide = wide + c.x - r.x;
    let x = if l == Lang::Ar { r.x + r.w - wide } else { r.x };
    Some(Rect::new(x, r.y, wide, r.h - foot))
}

pub const C_MODES: u32 = 5152;
pub fn settings_page(n: u32, l: Lang) -> (Icon, &'static str) {
    match n {
        0 => (Icon::Security, tr(l, "Security", "الأمان")),
        1 => (Icon::Language, tr(l, "Language", "اللغة")),
        2 => (Icon::About, tr(l, "About Sefar", "حول سفار")),
        3 => (Icon::Agent, tr(l, "Assistant", "المساعد")),
        4 => (Icon::Appearance, tr(l, "Appearance", "المظهر")),
        5 => (Icon::Users, tr(l, "Users", "المستخدمون")),
        6 => (Icon::Display, tr(l, "Display", "الشاشة")),
        8 => (Icon::Settings, tr(l, "Network", "الشبكة")),
        9 => (Icon::Settings, tr(l, "Notifications", "الإشعارات")),
        10 => (Icon::Settings, tr(l, "Accessibility", "تسهيل الاستخدام")),
        11 => (Icon::Settings, tr(l, "Keyboard", "لوحة المفاتيح")),
        12 => (
            Icon::Settings,
            tr(l, "Mouse & Touchpad", "الفأرة ولوحة اللمس"),
        ),
        13 => (Icon::Settings, tr(l, "Power & Lock", "الطاقة والقفل")),
        14 => (Icon::Settings, tr(l, "Date & Time", "التاريخ والوقت")),
        15 => (Icon::Settings, tr(l, "Apps", "التطبيقات")),
        16 => (Icon::Settings, tr(l, "Storage", "التخزين")),
        17 => (Icon::Settings, tr(l, "System Update", "تحديث النظام")),
        _ => (Icon::Sound, tr(l, "Sound", "الصوت")),
    }
}

fn resize_preview(scene: &mut gui::Canvas, v: &crate::wayland::View, c: Rect) {
    let _programs = gui::timing::within(gui::timing::Part::Programs);
    let area = c.intersect(&scene.clip);
    if area.is_empty() {
        return;
    }
    // Reuse the horizontal mapping for every scanline.
    let columns: Vec<_> = (area.x..area.x + area.w)
        .map(|x| ((x - c.x) * v.w / c.w) as usize)
        .collect();
    for y in area.y..area.y + area.h {
        let src = ((y - c.y) * v.h / c.h * v.pitch) as usize;
        let dst = (y * scene.w + area.x) as usize;
        let out = &mut scene.px[dst..dst + columns.len()];
        for (pixel, &x) in out.iter_mut().zip(&columns) {
            *pixel = v.px[src + x];
        }
    }
}

/// What is under the round bottom corners of a program's window: the
/// program's own picture is square, and would cover them.
pub(super) struct Corners(Vec<(usize, u32, u32)>);

impl Corners {
    /// Before the picture is drawn in `area`, for the window `win`.
    pub fn keep(scene: &Canvas, win: Rect, area: Rect) -> Corners {
        let radius = crate::RADIUS - 1;
        // Inside the frame's line, one pixel wide.
        let r = Rect::new(win.x + 1, win.y + 1, win.w - 2, win.h - 2);
        let area = area.intersect(&Rect::new(0, 0, scene.w, scene.h));
        let mut kept = Vec::new();
        for y in r.y + r.h - radius..r.y + r.h {
            for x in (r.x..r.x + radius).chain(r.x + r.w - radius..r.x + r.w) {
                let cover = gui::rr_cover(r, radius, x, y);
                if cover < 16 && area.contains(x, y) {
                    let at = (y * scene.w + x) as usize;
                    kept.push((at, scene.px[at], cover));
                }
            }
        }
        Corners(kept)
    }

    /// After it. `done`: what was kept had the corners drawn already.
    pub fn put(self, scene: &mut Canvas, done: bool) {
        for (at, old, cover) in self.0 {
            let cover = if done { 0 } else { cover * 255 / 16 };
            scene.px[at] = blend(old, scene.px[at], cover);
        }
    }
}

/// Draw the visible part of a Wayland surface with its top-left at (x, y).
pub(super) fn blit(
    scene: &mut gui::Canvas,
    v: &crate::wayland::View,
    x: i32,
    y: i32,
    clip: Rect,
    generation: Option<u64>,
) {
    let _programs = gui::timing::within(gui::timing::Part::Programs);
    let (gx, gy, gw, gh) = v.geo;
    let area = clip.intersect(&Rect::new(x, y, gw, gh));
    if area.is_empty() {
        return;
    }
    if let Some(g) = generation
        && v.layer == Some(g)
        && area.w * area.h >= 16384
    {
        let rect = os::gpu::CopyRect {
            src: ((area.x - x + gx) as u16, (area.y - y + gy) as u16),
            dst: (area.x as u16, area.y as u16),
            width: area.w as u16,
            height: area.h as u16,
        };
        let driver = gui::timing::within(gui::timing::Part::ProgramsByDriver);
        // SAFETY: synchronous copy of this lease into the active scene.
        // The server runs on this thread and no client maps either bank.
        let done = unsafe { os::gpu::compose_layer(g, rect) }.is_ok();
        drop(driver);
        if done {
            return;
        }
    }
    for row in area.y..area.y + area.h {
        let sy = row - y + gy;
        let sx = area.x - x + gx;
        let src = (sy * v.pitch + sx) as usize;
        let dst = (row * scene.w + area.x) as usize;
        let n = area.w as usize;
        if let (Some(from), Some(to)) = (v.px.get(src..src + n), scene.px.get_mut(dst..dst + n)) {
            to.copy_from_slice(from);
        }
    }
}
