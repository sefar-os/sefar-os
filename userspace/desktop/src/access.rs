// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Surfaces shared by first run, login and the locked session.
//! Authentication and account creation remain in gate.rs.
use crate::page::{Page, focus_ring};
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::{Hit, Ui, gate, logo, sound, weekday};
use alloc::{format, string::String, vec::Vec};
use gui::{Canvas, Rect, Sign, Style, fit, label_width, look};
use libsefar::{self as os, key, users};

const SWITCH: u32 = 14;
const POWER: u32 = 15;
const NETWORK: u32 = 16;
const MUTE: u32 = 17;
const THEME: u32 = 18;
const BACK: u32 = 19;
const PHOTO: u32 = 20;
const EYE: u32 = 30;
/// Another keyboard: EN or FR, in the password field.
const KEYS: u32 = 33;
const MORE: u32 = 35;
const RESTART: u32 = 36;
const OFF: u32 = 37;
const PREV: u32 = 38;
const NEXT: u32 = 39;

#[derive(Default)]
pub struct Access {
    pub splash: bool,
    pub avatar: usize,
    pub reveal: [bool; 3],
    menu: u32,
    page: usize,
}
impl Access {
    pub fn reset_lock(&mut self) {
        *self = Self {
            avatar: self.avatar,
            splash: true,
            ..Self::default()
        };
    }
}
pub fn light_background(k: gui::look::Look) -> bool {
    k.light
        && matches!(
            k.wallpaper,
            gui::look::Wallpaper::Silk | gui::look::Wallpaper::Tassili
        )
}
pub fn avatar_for(name: &str) -> usize {
    if !users::valid_name(name) {
        return 0;
    }
    users::read_file(&format!("/disk/.avatar-{}", name))
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n < 6)
        .unwrap_or(0)
}
pub fn save_avatar(name: &str, id: usize) {
    if users::valid_name(name) && id < 6 {
        let _ = users::write_file(&format!("/disk/.avatar-{}", name), &format!("{}", id));
    }
}
pub(crate) fn portrait(s: &mut Canvas, x: i32, y: i32, r: i32, id: usize) {
    // Three RGB portraits sampled from the approved account artwork.
    const ATLAS: &[u8; 120 * 120 * 3 * 3] = include_bytes!("../../../assets/sefar/avatars.rgb");
    s.disc(x, y, r + 2, WHITE, 240);
    if id >= 3 {
        s.disc(x, y, r, [0x6666ce, 0x158f99, 0xc96b35][id % 3], 255);
        s.disc(x, y - r / 4, r / 4, WHITE, 255);
        s.ring(x, y + r * 4 / 5, r / 2, r / 3, WHITE, 255, |_, dy| dy >= 0);
        return;
    }
    for dy in -r..r {
        for dx in -r..r {
            if dx * dx + dy * dy >= r * r {
                continue;
            }
            let i = (id * 120 * 120 + (((dy + r) * 60 / r) * 120 + (dx + r) * 60 / r) as usize) * 3;
            s.pixel(
                x + dx,
                y + dy,
                gui::rgb(ATLAS[i], ATLAS[i + 1], ATLAS[i + 2]),
            );
        }
    }
}
fn padlock(s: &mut Canvas, x: i32, y: i32, k: i32, col: u32) {
    s.ring(x, y - 4 * k, 5 * k, k + 1, col, 255, |_, dy| dy > 0);
    for dx in [-5 * k, 5 * k] {
        s.line(x + dx, y - 4 * k, x + dx, y, k + 1, col);
    }
    s.round_outline(Rect::new(x - 8 * k, y - k, 16 * k, 11 * k), 3 * k, col, 255);
    if k > 1 {
        s.round_outline(
            Rect::new(x - 8 * k + 1, y - k + 1, 16 * k - 2, 11 * k - 2),
            3 * k - 1,
            col,
            255,
        );
    }
}
type Hits = Vec<(Rect, Hit)>;

#[allow(clippy::too_many_arguments)]
fn field(
    s: &mut Canvas,
    hits: &mut Hits,
    r: Rect,
    id: usize,
    value: &str,
    focus: bool,
    reveal: bool,
    submit: Option<Hit>,
    keys: &str,
    l: Lang,
) {
    // Everything from the start of the line: the right in Arabic.
    let p = Page::new(r, l);
    let rad = r.h / 2;
    let (fg, soft) = (palette().text, palette().soft);
    panes::shadow(s, r, rad, look::SHADOW_CARD);
    panes::draw(s, r, rad, Kind::Field);
    if focus {
        focus_ring(s, r, rad);
    }
    hits.push((r, Hit::Gate(gate::FIELD + id as u32)));
    let mut end = r.w - 16;
    if let Some(hit) = submit {
        let d = r.h - 14;
        let b = p.at(r.w - 7 - d, 7, d, d);
        p.button(s, b, Kind::On, None, "", false, false);
        // The arrow follows the line: to the left in Arabic.
        let (cx, cy, k) = (b.x + d / 2, b.y + d / 2, if p.rtl { -1 } else { 1 });
        s.line(cx - 7 * k, cy, cx + 7 * k, cy, 2, WHITE);
        for a in [-6, 6] {
            s.line(cx + k, cy + a, cx + 7 * k, cy, 2, WHITE);
        }
        hits.push((b, hit));
        end = r.w - 7 - d - 13;
    }
    let lead = if r.h > 50 { 21 } else { 17 };
    let at = p.at(lead, (r.h - 20) / 2, 20, 20);
    if id == 0 {
        let (x, mid) = (at.x + 10, at.y + 10);
        s.ring(x, mid - 5, 5, 2, soft, 255, |_, _| false);
        s.ring(x, mid + 11, 9, 2, soft, 255, |_, dy| dy > 0);
    } else {
        s.sign(Sign::Lock, at, soft, 255);
        let eye = p.at(end - 20, (r.h - 20) / 2, 20, 20);
        s.sign(Sign::Eye, eye, soft, 255);
        if reveal {
            s.line(eye.x + 2, eye.y + 2, eye.x + 18, eye.y + 18, 2, soft);
        }
        hits.push((
            Rect::new(eye.x - 8, r.y, 36, r.h),
            Hit::Gate(EYE + id as u32),
        ));
        end -= 36;
        // What it is written with: a letter of a password has another
        // place on another keyboard, and dots do not show it.
        let b = p.at(end - 32, (r.h - 24) / 2, 32, 24);
        s.round_outline(b, 7, soft, 130);
        s.label_center(Style::Small, b.x, b.w, b.y + 4, keys, soft);
        hits.push((Rect::new(b.x - 3, r.y, 38, r.h), Hit::Gate(KEYS)));
        end -= 42;
    }
    let label = match id {
        0 => tr(l, "Username", "اسم المستخدم"),
        1 => tr(l, "Password", "كلمة المرور"),
        _ => tr(l, "Confirm password", "تأكيد كلمة المرور"),
    };
    let x = lead + 33;
    let max = end - x;
    let text = if value.is_empty() {
        String::from(label)
    } else if id > 0 && !reveal {
        "•".repeat(
            value
                .chars()
                .count()
                .min((max / label_width(Style::Body, "•").max(1)).max(1) as usize),
        )
    } else {
        let mut tail = value;
        while !tail.is_empty() && label_width(Style::Body, tail) > max {
            tail = &tail[tail.chars().next().unwrap().len_utf8()..];
        }
        String::from(tail)
    };
    let ink = if value.is_empty() { soft } else { fg };
    p.start(s, Style::Body, p.at(x + 5, 0, max, r.h), &text, ink);
    if focus {
        let w = label_width(Style::Body, &text);
        let x = if value.is_empty() { x } else { x + 7 + w };
        s.fill(p.at(x, (r.h - 20) / 2, 2, 20), accent());
    }
}
fn setup(s: &mut Canvas, hits: &mut Hits, g: &gate::Gate, a: &Access, keys: &str, l: Lang) {
    let (w, h) = (s.w, s.h);
    let cx = w / 2;
    let cw = 548.min(w - 32);
    let ch = 494.min(h - 98);
    let top = (h - ch) / 2;
    let card = Rect::new(cx - cw / 2, top, cw, ch);
    panes::shadow(s, card, 34, look::SHADOW_PANEL);
    panes::draw(s, card, 34, Kind::Menu);
    let x = card.x + 36;
    let width = cw - 72;
    let compact = ch < 482;
    let y = top + if compact { 12 } else { 25 };
    s.label_center(
        Style::Title,
        0,
        w,
        y,
        tr(l, "Create your account", "إنشاء حسابك"),
        palette().text,
    );
    let ay = y + if compact { 64 } else { 94 };
    let radius = if compact { 22 } else { 37 };
    for n in 0..4 {
        let ax = cx + (2 * n - 3) * width / 8;
        let r = Rect::new(
            ax - radius - 5,
            ay - radius - 5,
            2 * radius + 10,
            2 * radius + 10,
        );
        if n == 3 {
            let b = Rect::new(ax - radius, ay - radius, 2 * radius, 2 * radius);
            panes::draw(s, b, radius, Kind::Ctl);
            s.line(ax - 11, ay, ax + 11, ay, 2, palette().text);
            s.line(ax, ay - 11, ax, ay + 11, 2, palette().text);
            hits.push((r, Hit::Gate(MORE)));
        } else {
            let id = (n as usize) + a.page * 3;
            portrait(s, ax, ay, radius, id);
            if a.avatar == id {
                s.ring(ax, ay, radius + 5, 3, accent(), 255, |_, _| false);
                let (u, v) = (ax + radius * 3 / 4, ay + radius * 3 / 4);
                s.disc(u, v, 12, WHITE, 255);
                s.disc(u, v, 10, accent(), 255);
                s.line(u - 5, v, u - 1, v + 4, 2, WHITE);
                s.line(u - 1, v + 4, u + 5, v - 4, 2, WHITE);
            }
            hits.push((r, Hit::Gate(PHOTO + id as u32)));
        }
    }
    let fh = if compact { 36 } else { 44 };
    let fy = ay + radius + if compact { 11 } else { 23 };
    for i in 0..3 {
        let y = fy + i as i32 * (fh + 10) + if i == 2 { 24 } else { 0 };
        field(
            s,
            hits,
            Rect::new(x, y, width, fh),
            i,
            &g.fields[i],
            g.focus == i,
            a.reveal[i],
            None,
            keys,
            l,
        );
    }
    let pw = &g.fields[1];
    let n = pw.chars().count();
    let (strength, col, msg) = if n == 0 {
        (
            0,
            accent(),
            tr(l, "At least 4 characters", "4 أحرف على الأقل"),
        )
    } else if n < 8 {
        (1, error_text(), tr(l, "Weak", "ضعيفة"))
    } else if n < 12 || !pw.chars().any(|c| !c.is_alphabetic()) {
        (2, warning_text(), tr(l, "Fair", "متوسطة"))
    } else {
        (3, success_text(), tr(l, "Strong", "قوية"))
    };
    let sy = fy + 2 * fh + 24;
    let length = width - 170;
    let p = Page::new(card, l);
    let y = sy - card.y;
    s.round_rect(p.at(48, y, length, 6), 3, edge(), 38);
    if strength > 0 {
        s.round_rect(p.at(48, y, length * strength / 3, 6), 3, col, 255);
    }
    let ink = if n == 0 { palette().soft } else { col };
    p.end(
        s,
        Style::Small,
        p.at(52 + length, y - 5, width - length - 26, 16),
        msg,
        ink,
    );
    let by = top + ch - 64;
    let (msg, col) = if let Some((en, ar)) = g.error {
        (tr(l, en, ar), error_text())
    } else {
        (
            tr(
                l,
                "Administrator account · root will use the same password",
                "حساب مدير · سيستخدم root كلمة المرور نفسها",
            ),
            palette().soft,
        )
    };
    s.label_center(Style::Small, x, width, by - 25, msg, col);
    let p = Page::new(card, l);
    for (i, t, code) in [
        (0, tr(l, "Back", "رجوع"), BACK),
        (1, tr(l, "Continue", "متابعة"), gate::SUBMIT),
    ] {
        let r = p.at(36 + i * (width / 2 + 8), by - card.y, width / 2 - 8, 43);
        let kind = if i == 1 { Kind::On } else { Kind::Press };
        p.button(s, r, kind, None, t, false, false);
        hits.push((r, Hit::Gate(code)));
    }
}
impl Ui {
    pub fn draw_access(&mut self) {
        let keys = crate::settings::keyboard_sign(self.keyboard());
        let l = self.lang;
        let s = &mut self.scene;
        let (w, h) = (s.w, s.h);
        let cx = w / 2;
        let a = &self.access;
        let splash = a.splash && self.gate.is_none();
        panes::set_cloth(!splash);
        if splash {
            s.copy_rect(&self.bg, s.clip);
        } else {
            panes::cloth(s, &self.bg);
        }
        let light = light_background(self.look);
        let ink = if light { 0x0a1c39 } else { WHITE };
        if !splash {
            s.shade(
                Rect::new(0, 0, w, h),
                if light { 0xcee0ff } else { 0x05162b },
                42,
            );
        }
        let mut hits = Vec::new();
        if splash {
            let (yr, mo, d, hr, min, _) = os::local_time();
            let y = (h / 4 - 52).max(78);
            padlock(s, cx, y, 2, ink);
            s.label_center(
                Style::Clock,
                0,
                w,
                y + 24,
                &format!("{:02}:{:02}", hr, min),
                ink,
            );
            let months = if l == Lang::Ar {
                [
                    "يناير",
                    "فبراير",
                    "مارس",
                    "أبريل",
                    "مايو",
                    "يونيو",
                    "يوليو",
                    "أغسطس",
                    "سبتمبر",
                    "أكتوبر",
                    "نوفمبر",
                    "ديسمبر",
                ]
            } else {
                [
                    "January",
                    "February",
                    "March",
                    "April",
                    "May",
                    "June",
                    "July",
                    "August",
                    "September",
                    "October",
                    "November",
                    "December",
                ]
            };
            let days = if l == Lang::Ar {
                [
                    "الأحد",
                    "الاثنين",
                    "الثلاثاء",
                    "الأربعاء",
                    "الخميس",
                    "الجمعة",
                    "السبت",
                ]
            } else {
                [
                    "Sunday",
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                ]
            };
            s.label_center(
                Style::Heading,
                0,
                w,
                y + 152,
                &format!(
                    "{}, {} {}",
                    days[weekday(yr, mo, d)],
                    d,
                    months[(mo as usize).clamp(1, 12) - 1]
                ),
                ink,
            );
            for dir in [-1, 1] {
                s.line(cx, h - 94, cx + 10 * dir, h - 84, 2, ink);
            }
            s.label_center(
                Style::Body,
                0,
                w,
                h - 69,
                tr(l, "Press any key to unlock", "اضغط أي مفتاح لفتح القفل"),
                ink,
            );
        } else if let Some(g) = &self.gate
            && matches!(g.mode, gate::Mode::Setup)
        {
            if a.menu == BACK {
                let w = 440.min(w - 32);
                let r = Rect::new(cx - w / 2, h / 2 - 114, w, 228);
                panes::shadow(s, r, 34, look::SHADOW_PANEL);
                panes::draw(s, r, 34, Kind::Menu);
                s.label_center(
                    Style::Title,
                    r.x,
                    w,
                    r.y + 26,
                    tr(l, "Welcome to Sefar OS", "مرحبًا بك في سفار"),
                    palette().text,
                );
                let p = Page::new(r, Lang::En);
                for (i, t, code) in [(0, "English", gate::LANG_EN), (1, "العربية", gate::LANG_AR)]
                {
                    let b = Rect::new(r.x + 24 + i * (w / 2 - 18), r.y + 86, w / 2 - 30, 46);
                    let on = (i == 0) == (l == Lang::En);
                    let kind = if on { Kind::On } else { Kind::Press };
                    p.button(s, b, kind, None, t, false, false);
                    hits.push((b, Hit::Gate(code)));
                }
                let b = Rect::new(r.x + 24, r.y + 158, w - 48, 44);
                let t = tr(l, "Continue", "متابعة");
                p.button(s, b, Kind::Go, None, t, false, false);
                hits.push((b, Hit::Gate(NEXT)));
            } else {
                setup(s, &mut hits, g, a, keys, l);
            }
        } else {
            let g = self.gate.as_ref();
            let other = g.is_some_and(|g| g.other);
            let name = if let Some(g) = g {
                if other {
                    tr(l, "Other user", "مستخدم آخر")
                } else {
                    g.users.get(g.sel).map_or("", String::as_str)
                }
            } else {
                &self.user
            };
            let id = g
                .and_then(|g| g.avatars.get(g.sel))
                .copied()
                .unwrap_or(a.avatar);
            let r = (h * 12 / 100).clamp(48, 96);
            let y = h / 2 - if other { 120 } else { 88 };
            let o = r + 12;
            let ring = Rect::new(cx - o, y - o, 2 * o, 2 * o);
            panes::shadow(s, ring, o, look::SHADOW_WINDOW);
            panes::draw(s, ring, o, Kind::Field);
            portrait(s, cx, y, r, id);
            let title = y + o + 14;
            s.label_center(
                Style::Title,
                0,
                w,
                title,
                &fit(Style::Title, name, w - 48),
                ink,
            );
            let fw = 430.min(w - 44);
            let mut fy = title + 50;
            if let Some(g) = g
                && other
            {
                field(
                    s,
                    &mut hits,
                    Rect::new(cx - fw / 2, fy, fw, 52),
                    0,
                    &g.fields[0],
                    g.focus == 0,
                    false,
                    None,
                    keys,
                    l,
                );
                fy += 62;
            }
            let pw = g.map_or(&self.password, |g| &g.fields[1]);
            let submit = if g.is_some() {
                Hit::Gate(gate::SUBMIT)
            } else {
                Hit::Unlock
            };
            field(
                s,
                &mut hits,
                Rect::new(cx - fw / 2, fy, fw, 60),
                1,
                pw,
                g.is_none_or(|g| g.focus == 1),
                a.reveal[1],
                Some(submit),
                keys,
                l,
            );
            let error = g
                .and_then(|g| g.error)
                .map(|(en, ar)| tr(l, en, ar))
                .or_else(|| {
                    self.lock_error
                        .then(|| tr(l, "Wrong password", "كلمة المرور غير صحيحة"))
                });
            if let Some(msg) = error {
                s.label_center(
                    Style::Strong,
                    0,
                    w,
                    fy + 68,
                    msg,
                    if light { 0x841029 } else { 0xffc2be },
                );
            }
            if let Some(g) = g {
                let b = Rect::new(cx - 104, fy + 98, 208, 40);
                let text = tr(l, "Switch user", "تبديل المستخدم");
                let left = cx - label_width(Style::Strong, text) / 2 - 12;
                s.ring(left, b.y + 15, 5, 2, ink, 255, |_, _| false);
                s.ring(left, b.y + 29, 8, 2, ink, 255, |_, dy| dy > 0);
                s.label(Style::Strong, left + 18, b.y + 10, text, ink);
                hits.push((b, Hit::Gate(SWITCH)));
                if a.menu == SWITCH {
                    hits.clear();
                    let rows = (h / 62 - 3).clamp(2, 6) as usize;
                    let count = g.users.len().saturating_sub(a.page * rows).min(rows);
                    let bh = 108 + count as i32 * 52;
                    let b = Rect::new(cx - 180, (h - bh) / 2, 360, bh);
                    overlay(s, b);
                    s.label_center(Style::Heading, b.x, b.w, b.y + 15, text, palette().text);
                    for j in 0..count {
                        let i = a.page * rows + j;
                        let r = Rect::new(b.x + 14, b.y + 50 + j as i32 * 52, 332, 46);
                        panes::draw(s, r, 23, Kind::Ctl);
                        portrait(s, r.x + 26, r.y + 23, 16, g.avatars[i]);
                        s.label(
                            Style::Body,
                            r.x + 56,
                            r.y + 13,
                            &fit(Style::Body, &g.users[i], 250),
                            palette().text,
                        );
                        hits.push((r, Hit::Gate(gate::USER + i as u32)));
                    }
                    for (dx, width, t, id) in [
                        (16, 42, "<", PREV),
                        (62, 236, tr(l, "Other user…", "مستخدم آخر…"), gate::OTHER),
                        (302, 42, ">", NEXT),
                    ] {
                        if id == PREV && a.page == 0
                            || id == NEXT && (a.page + 1) * rows >= g.users.len()
                        {
                            continue;
                        }
                        let r = Rect::new(b.x + dx, b.y + bh - 50, width, 38);
                        s.label_center(Style::Strong, r.x, r.w, r.y + 9, t, link_text());
                        hits.push((r, Hit::Gate(id)));
                    }
                }
            }
        }
        logo::figure(s, 26, 22, 30);
        s.label(
            Style::Heading,
            26 + logo::figure_width(30) + 9,
            25,
            "Sefar OS",
            ink,
        );
        let cap = Rect::new(w - 18 - 189, h - 58, 189, 40);
        panes::shadow(s, cap, 20, look::SHADOW_CARD);
        panes::draw(s, cap, 20, Kind::Bar);
        let ink = palette().text;
        for (j, code) in [THEME, gate::LANG_EN, NETWORK, MUTE, POWER]
            .into_iter()
            .enumerate()
        {
            let x = cap.x + 26 + j as i32 * 34;
            let r = Rect::new(x - 9, cap.y + 11, 18, 18);
            let sign = match code {
                THEME => Sign::Sun,
                NETWORK => Sign::Wifi,
                MUTE => Sign::Volume,
                POWER => Sign::Power,
                _ => {
                    let t = tr(l, "EN", "ع");
                    s.label_center(Style::Strong, x - 22, 44, cap.y + 10, t, ink);
                    hits.push((Rect::new(x - 17, cap.y, 34, 40), Hit::Gate(code)));
                    continue;
                }
            };
            // Fainter while it is off.
            let on = match code {
                NETWORK => self.wifi.connected(),
                MUTE => !self.sound.muted,
                _ => true,
            };
            s.sign(sign, r, ink, if on { 255 } else { 120 });
            if code == MUTE && !on {
                s.line(r.x, r.y, r.x + 18, r.y + 18, 2, ink);
            }
            hits.push((Rect::new(x - 17, cap.y, 34, 40), Hit::Gate(code)));
        }
        if matches!(a.menu, POWER | NETWORK) {
            hits.clear();
            let b = Rect::new(w - 262, h - 172, 238, 110);
            overlay(s, b);
            if a.menu == POWER {
                for (i, t, c) in [
                    (0, tr(l, "Restart", "إعادة التشغيل"), RESTART),
                    (1, tr(l, "Shut down", "إيقاف التشغيل"), OFF),
                ] {
                    let r = Rect::new(b.x + 10, b.y + 9 + i * 48, 218, 43);
                    panes::draw(s, r, 21, Kind::Ctl);
                    s.label_center(
                        Style::Strong,
                        r.x,
                        r.w,
                        r.y + 11,
                        t,
                        if i == 0 { palette().text } else { error_text() },
                    );
                    hits.push((r, Hit::Gate(c)));
                }
            } else {
                s.label_center(Style::Heading, b.x, b.w, b.y + 19, "Wi-Fi", palette().text);
                let msg = if self.wifi.connected() {
                    tr(l, "Connected", "متصل")
                } else {
                    tr(l, "Not connected", "غير متصل")
                };
                s.label_center(Style::Body, b.x, b.w, b.y + 60, msg, palette().soft);
            }
        }
        self.hits.extend(hits);
    }

    pub fn access_key(&mut self, b: i32) -> bool {
        if self.access.menu != 0 {
            self.access.menu = 0;
            return true;
        }
        if self.access.splash {
            self.access.splash = false;
            return true;
        }
        if b == key::ESCAPE || b == key::TAB {
            self.access.reveal = [false; 3];
        }
        false
    }
    pub fn access_click(&mut self, h: Hit) {
        let menu = self.access.menu;
        self.access.menu = 0;
        let Hit::Gate(c) = h else {
            if menu != 0 {
                return;
            }
            if self.access.splash {
                self.access.splash = false;
            } else if self.gate.is_none() && h == Hit::Unlock {
                self.try_unlock();
            }
            return;
        };
        match c {
            THEME => {
                let mut k = self.look;
                k.light = !k.light;
                self.set_look(k);
            }
            gate::LANG_EN | gate::LANG_AR if menu == BACK => {
                self.gate_click(c);
                self.access.menu = BACK;
            }
            NEXT if menu == BACK => {}
            gate::LANG_EN => {
                self.lang = if self.lang == Lang::En {
                    Lang::Ar
                } else {
                    Lang::En
                };
                self.save_language();
            }
            KEYS => self.next_keyboard(),
            MUTE => {
                if self.sound.up {
                    self.sound_click(sound::S_MUTE);
                }
            }
            NETWORK | POWER | SWITCH => {
                self.access.menu = c;
                self.access.reveal = [false; 3];
                if c == SWITCH {
                    self.access.page = 0;
                }
            }
            RESTART | OFF if menu == POWER => {
                let _ = if c == RESTART {
                    os::reboot()
                } else {
                    os::shutdown()
                };
            }
            PREV | NEXT if menu == SWITCH => {
                self.access.menu = SWITCH;
                if c == PREV {
                    self.access.page = self.access.page.saturating_sub(1);
                } else {
                    self.access.page += 1;
                }
            }
            MORE => {
                self.access.page ^= 1;
                self.access.avatar = self.access.page * 3;
            }
            PHOTO..=25 => self.access.avatar = (c - PHOTO) as usize,
            31 | 32 => {
                let v = &mut self.access.reveal[(c - EYE) as usize];
                *v = !*v;
            }
            BACK => {
                self.access.reveal = [false; 3];
                self.access.menu = BACK;
            }
            _ => {
                if c >= gate::USER || c == gate::OTHER {
                    self.access.reveal = [false; 3];
                }
                self.gate_click(c);
            }
        }
    }
}
fn overlay(s: &mut Canvas, b: Rect) {
    s.shade(Rect::new(0, 0, s.w, s.h), INK, 90);
    panes::shadow(s, b, 30, look::SHADOW_PANEL);
    panes::draw(s, b, 30, Kind::Menu);
}
