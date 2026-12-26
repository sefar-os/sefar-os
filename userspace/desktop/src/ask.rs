// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The consent sheet (docs/design/liquid-glass, "Sefar's own style"): over
//! a blurred, dimmed screen, who asks on a coloured side inside the open
//! saffron ring, what is asked beside it. The kernel holds the request; no
//! program can draw this page or answer it. Refuse is the default; allowing
//! needs a click, and wakes up after a moment.

use crate::page::Page;
use crate::panes::{self, Kind};
use crate::said::{Said, say};
use crate::theme::*;
use crate::{Hit, Ui, consent_diff, scope_text, userapps};
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use gui::{Canvas, Rect, Sign, Style, fit, label_width, look};
use libsefar::{self as os, ConsentRequest};

/// Whose request it is: the picture in the ring and the side's colour.
fn asker(ui: &Ui, req: &ConsentRequest, said: &Said) -> (Icon, Option<Vec<u8>>, Kind) {
    if req.program == "ai" {
        return (Icon::Agent, None, Kind::Violet);
    }
    if said.bad {
        return (Icon::Install, None, Kind::Red);
    }
    let app = ui
        .started
        .iter()
        .find(|s| s.0 == req.pid)
        .and_then(|s| ui.user_apps.iter().find(|a| a.id == s.1));
    if let Some(a) = app {
        if a.id == userapps::BROWSER_ID {
            return (Icon::Browser, None, Kind::Orange);
        }
        return (Icon::App, a.icon.clone(), Kind::Blue);
    }
    // An app that goes, by its own icon.
    let goes = |a: &&crate::userapps::UserApp| req.text.contains(&format!("({})?", a.id));
    if req.program == "app"
        && req.text.starts_with("Remove the app ")
        && let Some(a) = ui.user_apps.iter().find(goes)
    {
        return (Icon::App, a.icon.clone(), Kind::Blue);
    }
    match req.program.as_str() {
        "browser" | "chrome" | "content_shell" => (Icon::Browser, None, Kind::Orange),
        "app" | "installer" | "install" => (Icon::Install, None, Kind::Blue),
        _ => (Icon::App, None, Kind::Blue),
    }
}

/// The ring of Sefar, open at the upper right, with round ends.
fn open_ring(s: &mut Canvas, cx: i32, cy: i32, r: i32) {
    let gap = |dx: i32, dy: i32| dx > 0 && dy < 0 && -2 * dy > dx && -dy < 2 * dx;
    for (more, a) in [(9, 14), (6, 20), (3, 30)] {
        s.ring(cx, cy, r + more, 8 + 2 * more, SAFFRON, a, gap);
    }
    s.ring(cx, cy, r, 8, SAFFRON, 255, gap);
    // The ends of the arc: 27 and 63 degrees above the right.
    let m = r - 4;
    for (x, y) in [
        (m * 229 / 256, m * 114 / 256),
        (m * 114 / 256, m * 229 / 256),
    ] {
        s.disc(cx + x, cy - y, 4, SAFFRON, 255);
    }
}

/// A name and what it is, in the middle of a line.
fn fact(s: &mut Canvas, p: &Page, r: Rect, name: &str, value: &str, more: &str) {
    let (text, soft) = (palette().text, palette().soft);
    let room = r.w - label_width(Style::Body, name) - label_width(Style::Body, more) - 10;
    let value = fit(Style::Strong, value, room.max(40));
    let a = label_width(Style::Body, name);
    let b = label_width(Style::Strong, &value);
    let c = label_width(Style::Body, more);
    let q = p.part(r);
    let mut x = (r.w - a - b - c - 6) / 2;
    q.start(s, Style::Body, q.at(x, 0, a + 1, r.h), name, soft);
    x += a + 6;
    // A Latin name and what follows it read from the left in both.
    let inner = Page {
        rtl: p.rtl && gui::is_rtl(&value),
        ..p.part(q.at(x, 0, b + c, r.h))
    };
    inner.start(s, Style::Strong, inner.at(0, 0, b + 1, r.h), &value, text);
    inner.start(s, Style::Body, inner.at(b, 0, c + 1, r.h), more, soft);
}

/// A line of the page: how tall it is, and what it is.
enum Part {
    Title(Style, String),
    Text(String),
    Flag,
    Diff,
    More,
    Rows,
    Field(u8),
}

impl Ui {
    pub fn draw_consent(&mut self) {
        let Some(c) = &self.consent else { return };
        let req = c.req.clone();
        let (open, admin, wrong) = (c.open, c.admin, c.admin_error);
        let (name, dots, focus) = (
            c.admin_name.clone(),
            c.admin_pass.chars().count(),
            c.admin_focus,
        );
        let armed = self.armed();
        let l = self.lang;
        let ask_name = admin && !os::users::is_admin(&self.user);
        let said = say(&req.program, &req.text, &req.detail, l == Lang::Ar);
        let (box_title, lines) = if said.known {
            (String::new(), Vec::new())
        } else {
            consent_diff(&req, &said.path, l)
        };
        let (art, own, hue) = asker(self, &req, &said);
        let (sw, sh) = (self.scene.w, self.scene.h);
        self.scene.shade(
            Rect::new(0, 0, sw, sh),
            0x060A10,
            if is_light() { 82 } else { 120 },
        );
        let w = 820.min(sw - 16);
        let side = 272.min(w / 3);
        let mw = w - 11 - side - 26 - 33;
        // What its sandbox allows, and what ten minutes would cover.
        let names = [
            (
                os::cap::FS_WRITE,
                tr(l, "write files in its places", "الكتابة في أماكنه"),
            ),
            (os::cap::NET, tr(l, "network", "الشبكة")),
            (os::cap::SPAWN, tr(l, "start programs", "تشغيل البرامج")),
            (os::cap::DISPLAY, tr(l, "screen", "الشاشة")),
        ];
        let can: Vec<&str> = names
            .iter()
            .filter(|(b, _)| req.caps & b != 0)
            .map(|(_, n)| *n)
            .collect();
        let mut rows = said.rows.clone();
        if !req.scope.is_empty() && !admin {
            rows.push((
                tr(l, "10 minutes cover", "تشمل 10 دقائق"),
                scope_text(&req.scope, l),
            ));
        }
        rows.push((
            tr(l, "Sandbox allows", "يسمح له العزل بـ"),
            if can.is_empty() {
                tr(l, "nothing", "لا شيء").into()
            } else {
                can.join(tr(l, ", ", "، "))
            },
        ));
        let value_w = mw - 32 - 132;
        let row_h = |v: &str| 6 + 22 * (gui::breaks(Style::Body, v, value_w).len() as i32 + 1);
        // The page, from its top.
        let mut parts = Vec::new();
        let long = gui::breaks(Style::Title, &said.title, mw).len();
        let st = if long < 2 {
            Style::Title
        } else {
            Style::Heading
        };
        parts.push(Part::Title(st, said.title.clone()));
        if !said.sub.is_empty() {
            parts.push(Part::Text(said.sub.clone()));
        }
        if !said.flag.is_empty() {
            parts.push(Part::Flag);
        }
        if !lines.is_empty() || !box_title.is_empty() {
            parts.push(Part::Diff);
        }
        if !said.bad {
            parts.push(Part::More);
        }
        if open || said.bad {
            parts.push(Part::Rows);
        }
        if ask_name {
            parts.push(Part::Field(0));
        }
        if admin {
            parts.push(Part::Field(1));
        }
        let height = |part: &Part, shown: i32| -> i32 {
            match part {
                Part::Title(st, t) => {
                    let n = gui::breaks(*st, t, mw).len().min(4) as i32 + 1;
                    n * if *st == Style::Title { 39 } else { 28 } + 4
                }
                Part::Text(t) => 23 * (gui::breaks(Style::Body, t, mw).len().min(2) as i32 + 1),
                Part::Flag => 32,
                Part::Diff => 42 + 26 * shown + if lines.len() as i32 > shown { 22 } else { 0 },
                Part::More => 24,
                Part::Rows => 20 + rows.iter().map(|r| row_h(&r.1)).sum::<i32>(),
                Part::Field(_) => 58,
            }
        };
        // 13 between the parts, the mark above, the buttons below.
        let whole = |shown: i32| -> i32 {
            let all: i32 = parts.iter().map(|p| height(p, shown) + 13).sum();
            11 + 22 + 24 + 13 + all + 52 + 13 + 19 + 16 + 11
        };
        let mut shown = lines.len().min(8) as i32;
        while shown > 2 && whole(shown) > sh - 16 {
            shown -= 1;
        }
        let h = whole(shown).max(462 - 22).min(sh - 8);
        let d = Rect::new((sw - w) / 2, (sh - h) / 2, w, h);
        let s = &mut self.scene;
        panes::shadow(s, d, 46, look::SHADOW_PANEL);
        panes::draw(s, d, 46, Kind::Ask);
        let p = Page::new(d, l);
        let (text, soft) = (palette().text, palette().soft);

        // Who asks: facts filled in by the kernel.
        let who = p.at(11, 11, side, h - 22);
        panes::draw(s, who, 35, hue);
        let q = p.part(who);
        let (cx, cy) = (who.x + side / 2, who.y + 44 + 92);
        open_ring(s, cx, cy, 83);
        match &own {
            Some(px) => userapps::draw_icon(s, px, cx - 48, cy - 48, 96),
            None => icon(s, art, cx - 48, cy - 48, 96, false),
        }
        let program = if req.program == "ai" {
            String::from(tr(l, "Assistant", "المساعد"))
        } else {
            req.program.clone()
        };
        let user = if req.uid == 0 {
            String::from(tr(l, "root (administrator)", "root (المدير)"))
        } else {
            os::users::users()
                .into_iter()
                .find(|u| u.uid == req.uid)
                .map_or(
                    format!("{} {}", tr(l, "user", "المستخدم"), req.uid),
                    |u| u.name,
                )
        };
        let y = who.h - 26 - 48;
        let own = if req.program == "ai" { "ai " } else { "" };
        // The dot stands beside the name: at the right if that is Arabic.
        let pid = match gui::is_rtl(&program) {
            true => format!("{own}pid {} · ", req.pid),
            false => format!(" · {own}pid {}", req.pid),
        };
        let r = q.at(14, y, side - 28, 24);
        fact(s, &q, r, tr(l, "Asked by", "يطلبه"), &program, &pid);
        let r = q.at(14, y + 24, side - 28, 24);
        fact(s, &q, r, tr(l, "Runs as", "يعمل باسم"), &user, "");

        // What is asked.
        let m = p.part(p.at(11 + side + 26, 33, mw, h - 33 - 27));
        let mark = m.at(0, 3, 18, 18);
        seal(s, mark.x + 9, mark.y + 9, 9, SAFFRON);
        let r = m.at(27, 0, mw - 27, 24);
        m.start(
            s,
            Style::Strong,
            r,
            tr(l, "System request", "طلب من النظام"),
            text,
        );
        let mut hits: Vec<(Rect, Hit)> = Vec::new();
        let mut y = 24 + 13;
        for part in &parts {
            let ph = height(part, shown);
            let r = m.at(0, y, mw, ph);
            match part {
                Part::Title(st, t) => {
                    let step = if *st == Style::Title { 39 } else { 28 };
                    few_lines(s, &m, *st, r, step, 5, t, text);
                }
                Part::Text(t) => few_lines(s, &m, Style::Body, r, 23, 3, t, soft),
                Part::Flag => {
                    let fw = (label_width(Style::Strong, &said.flag) + 49).min(mw);
                    let b = m.at(0, y, fw, 32);
                    panes::draw(s, b, 16, if said.bad { Kind::Bad } else { Kind::Warn });
                    let q = m.part(b);
                    s.sign(Sign::Warn, q.at(11, 7, 17, 17), text, 255);
                    q.start(s, Style::Strong, q.at(35, 0, fw - 47, 32), &said.flag, text);
                }
                Part::Diff => {
                    panes::draw(s, r, 18, Kind::Panel);
                    let q = m.part(r);
                    let head = q.at(16, 8, mw - 32, 22);
                    q.start(s, Style::Small, head, &box_title, soft);
                    for (i, (k, t)) in lines.iter().take(shown as usize).enumerate() {
                        let row = q.at(12, 32 + 26 * i as i32, mw - 24, 26);
                        let (tint, sign) = match k {
                            '+' => (Some(0x1F9D6A), "+"),
                            '-' => (Some(0xD64555), "−"),
                            _ => (None, ""),
                        };
                        if let Some(c) = tint {
                            s.round_rect(row, 9, c, 64);
                        }
                        // The file's own lines keep their own direction.
                        let y = row.y + 3;
                        s.label(Style::Body, row.x + 10, y, sign, text);
                        let t = fit(Style::Body, t, row.w - 40);
                        let ink = if *k == ' ' { soft } else { text };
                        if gui::is_rtl(&t) {
                            s.label_right(Style::Body, row.x + row.w - 10, y, &t, ink);
                        } else {
                            s.label(Style::Body, row.x + 30, y, &t, ink);
                        }
                    }
                    let left = lines.len() as i32 - shown;
                    if left > 0 {
                        let t = format!("… {} {}", left, tr(l, "more lines", "سطرًا آخر"));
                        let r = q.at(22, 32 + 26 * shown, mw - 44, 22);
                        q.start(s, Style::Small, r, &t, soft);
                    }
                }
                Part::More => {
                    let t = if open {
                        tr(l, "Hide details", "إخفاء التفاصيل")
                    } else {
                        tr(l, "Show details", "إظهار التفاصيل")
                    };
                    let tw = label_width(Style::Strong, t);
                    let b = m.at(0, y, tw + 25, 24);
                    if self.hover == Hit::ConsentMore {
                        let line = m.at(0, y + 23, tw, 1);
                        s.shade(line, text, 160);
                    }
                    m.start(s, Style::Strong, m.at(0, y, tw + 2, 24), t, text);
                    let a = m.at(tw + 5, y + 4, 16, 16);
                    if open {
                        // The same sign, upside down.
                        for dx in [-4, 4] {
                            s.line(a.x + 8 + dx, a.y + 10, a.x + 8, a.y + 6, 2, text);
                        }
                    } else {
                        s.sign(Sign::Chevron, a, text, 255);
                    }
                    hits.push((b, Hit::ConsentMore));
                }
                Part::Rows => {
                    panes::draw(s, r, 18, Kind::Panel);
                    let q = m.part(r);
                    let mut y = 10;
                    for (k, v) in &rows {
                        let rh = row_h(v);
                        q.start(s, Style::Small, q.at(16, y + 3, 118, 22), k, soft);
                        let at = q.at(148, y + 3, value_w, rh - 6);
                        q.lines(s, Style::Body, at, 22, v, text);
                        y += rh;
                    }
                }
                Part::Field(f) => {
                    panes::draw(s, r, 29, Kind::Pass);
                    if wrong {
                        s.round_outline(r, 29, CARMINE, 255);
                        s.round_outline(r.grow(1), 30, CARMINE, 150);
                    } else if focus == *f {
                        s.round_outline(r, 29, 0x2AA57F, 255);
                        s.round_outline(r.grow(1), 30, 0x2AA57F, 150);
                    }
                    let q = m.part(r);
                    let sign = if *f == 0 { Sign::Info } else { Sign::Lock };
                    s.sign(sign, q.at(20, 19, 20, 20), text, 255);
                    let label = match (*f, ask_name, l) {
                        _ if wrong && *f == 1 => tr(
                            l,
                            "Wrong administrator name or password",
                            "اسم المدير أو كلمة المرور غير صحيحة",
                        )
                        .into(),
                        (0, ..) => tr(l, "Administrator's name", "اسم المدير").into(),
                        (_, true, _) => {
                            tr(l, "Administrator's password", "كلمة مرور المدير").into()
                        }
                        (_, _, Lang::Ar) => format!("كلمة مرور {} (المدير)", self.user),
                        _ => format!("Password of {} (administrator)", self.user),
                    };
                    let ink = if wrong && *f == 1 { error_text() } else { soft };
                    q.start(s, Style::Small, q.at(54, 9, mw - 74, 18), &label, ink);
                    let value = match f {
                        0 => name.clone(),
                        _ => "•".repeat(dots),
                    };
                    let v = fit(Style::Strong, &value, mw - 80);
                    let at = q.at(54, 29, mw - 74, 20);
                    q.start(s, Style::Strong, at, &v, text);
                    if focus == *f {
                        let x = 54 + label_width(Style::Strong, &v) + 1;
                        s.fill(q.at(x, 30, 2, 17), text);
                    }
                    hits.push((r, Hit::ConsentField(*f)));
                }
            }
            y += ph + 13;
        }
        // The buttons, and that only the system shows this page.
        let by = h - 33 - 27 - 19 - 13 - 52;
        let ten = !req.scope.is_empty() && !admin;
        let n = if ten { 3 } else { 2 };
        let bw = (mw - 10 * (n - 1)) / n;
        let go = if said.bad { Kind::Stop } else { Kind::Go };
        let mut x = 0;
        let mut buttons = vec![(Hit::Refuse, Kind::Press, tr(l, "Refuse", "رفض"))];
        if ten {
            let t = tr(l, "Allow for 10 min", "السماح 10 دقائق");
            buttons.push((Hit::AllowSession, Kind::Press, t));
        }
        buttons.push((
            Hit::Allow,
            if armed { go } else { Kind::Press },
            match said.bad {
                true => tr(l, "Erase and install", "المحو والتثبيت"),
                false => tr(l, "Allow once", "السماح مرة واحدة"),
            },
        ));
        for (hit, kind, t) in buttons {
            let b = m.at(x, by, bw, 52);
            let hover = self.hover == hit;
            if hit == Hit::Refuse {
                panes::button(s, b, 26, kind, hover);
                let tw = label_width(Style::Strong, t);
                let q = m.part(b);
                let at = (bw - tw - 10 - 36) / 2;
                q.start(s, Style::Strong, q.at(at, 0, tw + 2, 52), t, text);
                let k = q.at(at + tw + 10, 15, 36, 22);
                s.round_outline(k, 7, text, 140);
                s.label_center(Style::Small, k.x, k.w, k.y + 3, "Esc", text);
            } else {
                m.button(s, b, kind, None, t, hover, !armed);
            }
            hits.push((b, hit));
            x += bw + 10;
        }
        let only = tr(
            l,
            "Only Sefar OS can show this page. Programs cannot draw it or answer it.",
            "هذه الصفحة يعرضها Sefar OS وحده، ولا يستطيع أي برنامج رسمها أو الرد عليها.",
        );
        m.start(s, Style::Small, m.at(0, by + 65, mw, 19), only, soft);
        for (b, hit) in hits {
            self.hit(b, hit);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn few_lines(
    s: &mut Canvas,
    p: &Page,
    st: Style,
    r: Rect,
    step: i32,
    most: usize,
    text: &str,
    c: u32,
) {
    let cuts = gui::breaks(st, text, r.w);
    let mut from = 0;
    for (i, to) in cuts.iter().copied().chain([text.len()]).enumerate() {
        let last = i + 1 == most;
        let row = Rect::new(r.x, r.y + i as i32 * step, r.w, step);
        // The last line that fits is cut with dots, never in silence.
        let t = if last { &text[from..] } else { &text[from..to] };
        p.start(s, st, row, t.trim(), c);
        if last {
            break;
        }
        from = to;
    }
}
