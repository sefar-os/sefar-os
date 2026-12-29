// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The pages of Settings drawn as rows in cards (docs/design/settings-pages-2):
//! a page says what its rows are, and `Flow` lays them out. What a page does
//! not know how to do yet is not on it.

use super::system_cfg as sys;
use super::*;
use crate::machine::CITIES;

/// What stands at the end of a row; the first is at the very end.
pub(super) enum End<'a> {
    Text(String),
    Ink(String, u32),
    Switch(bool, Hit),
    Press(Option<Sign>, &'a str, Hit),
    /// A button for what cannot be undone.
    Danger(Option<Sign>, &'a str, Hit),
    /// Goes to another page.
    Go(&'a str, Hit),
    Choose(Vec<(&'a str, bool, Hit)>),
    /// Opens a menu of choices.
    Pick(String, Hit),
    /// Steps on a line: the one now, how many, the first one's code, and
    /// the words at its two ends.
    Steps(u32, u32, u32, &'a str, &'a str),
    /// A field: what is typed, its place in `System::typed`, its width.
    Field(&'a str, usize, i32),
    Lock,
    /// The row opens a page.
    Opens,
}

/// What stands at the start of a row.
pub(super) enum Mark<'a> {
    None,
    /// A sign on a tile of colour (top, bottom).
    Tile(Sign, u32, u32),
    Dot(u32),
    Art(Art<'a>),
    Signal(i32),
    /// Two letters on a key.
    Key(&'a str, bool),
}

#[derive(Clone, Copy)]
pub(super) enum Art<'a> {
    Icon(Icon),
    Own(&'a [u8]),
    Section(u32),
    /// A sign on a tile, as `Mark::Tile`.
    Tile(Sign, u32, u32),
    Logo,
}

pub(super) struct Row<'a> {
    pub mark: Mark<'a>,
    pub title: String,
    pub sub: String,
    pub ends: Vec<End<'a>>,
    /// All of the row is a button.
    pub hit: Hit,
}

pub(super) fn item<'a>(title: &str, ends: Vec<End<'a>>) -> Row<'a> {
    Row {
        mark: Mark::None,
        title: title.into(),
        sub: String::new(),
        ends,
        hit: Hit::Nothing,
    }
}

pub(super) fn value<'a>(title: &str, text: impl Into<String>) -> Row<'a> {
    item(title, alloc::vec![End::Text(text.into())])
}

impl<'a> Row<'a> {
    pub fn sub(mut self, text: &str) -> Self {
        self.sub = text.into();
        self
    }
    pub fn mark(mut self, mark: Mark<'a>) -> Self {
        self.mark = mark;
        self
    }
    pub fn opens(mut self, hit: Hit) -> Self {
        self.hit = hit;
        self
    }
    fn tall(&self) -> i32 {
        if !self.sub.is_empty() && gui::line_height(Style::Body) > 24 {
            return gui::line_height(Style::Body) + gui::line_height(Style::Small) + 12;
        }
        match (&self.mark, self.sub.is_empty()) {
            (Mark::Art(_), true) => 48,
            (Mark::Art(_), false) => 56,
            (_, false) => 54,
            (Mark::Tile(..), true) => 48,
            _ => ROW,
        }
    }
}

/// The colours of the tiles, as drawn.
pub(super) const BOX: Mark = Mark::Tile(Sign::Box, 0xb886ff, 0x7346ea);
pub(super) const DRIVE: Mark = Mark::Tile(Sign::Drive, 0x619bff, 0x175ae8);
pub(super) const SEAL: Mark = Mark::Tile(Sign::Seal, 0x34d4b9, 0x00a484);
pub(super) const OPENS: Mark = Mark::Tile(Sign::Doc, 0xc18bff, 0x8342f2);
pub(super) const NAME: Mark = Mark::Tile(Sign::Info, 0xa9b4c4, 0x6b788c);

pub(super) fn art(s: &mut Canvas, a: Art, x: i32, y: i32, size: i32) {
    match a {
        Art::Icon(i) => icon(s, i, x, y, size, false),
        Art::Own(p) => crate::userapps::draw_icon(s, p, x, y, size),
        Art::Section(n) => {
            let start = n as usize * 1936;
            let p = &include_bytes!("sections.rgba")[start..start + 1936];
            crate::userapps::draw_rgba(s, p, 22, x, y, size);
        }
        Art::Tile(sign, a, b) => tile(s, Rect::new(x, y, size, size), sign, a, b),
        Art::Logo => crate::logo::icon(s, x, y, size),
    }
}

/// A tile in two colours, and a white sign on it.
fn tile(s: &mut Canvas, r: Rect, sign: Sign, top: u32, bottom: u32) {
    let saved = s.clip;
    for y in 0..r.h {
        s.clip = Rect::new(r.x, r.y + y, r.w, 1).intersect(&saved);
        if !s.clip.is_empty() {
            let c = gui::blend(top, bottom, (y * 255 / r.h) as u32);
            s.round_rect(r, r.w * 4 / 15, c, 255);
        }
    }
    s.clip = saved;
    s.round_outline(r, r.w * 4 / 15, WHITE, 50);
    s.sign(sign, r.grow(-r.w / 5), WHITE, 255);
}

pub(super) struct Flow<'a, 'b> {
    pub s: &'a mut Canvas,
    pub hits: &'a mut Hits,
    pub p: Page,
    pub y: i32,
    pub v: &'a Shown<'b>,
}

impl Flow<'_, '_> {
    pub fn t(&self, en: &'static str, ar: &'static str) -> &'static str {
        tr(self.v.l, en, ar)
    }
    pub fn hit(&self, code: u32) -> Hit {
        Hit::App(self.v.window, code)
    }

    /// An empty card `h` high.
    pub fn card(&mut self, h: i32) -> Page {
        let r = self.p.at(0, self.y, self.p.c.w, h);
        if is_light() {
            self.s.round_rect(r, 13, 0xeff1f5, 255);
        } else {
            page::card(self.s, r);
        }
        self.y += h + GAP;
        self.p.part(r)
    }

    /// A card with a name (or none) and its rows. Gives its inside.
    pub fn rows(&mut self, name: &str, rows: Vec<Row>) -> Page {
        let top = if name.is_empty() { 5 } else { FIRST };
        self.rows_from(name, top, rows)
    }

    /// The same, with `top` pixels free over the rows.
    pub fn rows_from(&mut self, name: &str, top: i32, rows: Vec<Row>) -> Page {
        let all: i32 = rows.iter().map(|r| r.tall() + 1).sum();
        let from = self.y;
        let h = top + all + if name.is_empty() { 4 } else { 8 };
        let q = if name.is_empty() {
            self.card(h)
        } else {
            self.y += h + GAP;
            panel(self.s, &self.p, from, h, name)
        };
        let mut y = top;
        for (n, r) in rows.iter().enumerate() {
            self.row(&q, y, n > 0, r);
            y += r.tall() + 1;
        }
        q
    }

    fn row(&mut self, q: &Page, y: i32, line: bool, r: &Row) {
        let h = r.tall();
        let all = q.at(18, y, q.c.w - 36, h);
        let i = q.part(all);
        if r.hit != Hit::Nothing {
            let wide = q.at(8, y, q.c.w - 16, h);
            if self.v.hover == r.hit {
                panes::glow(self.s, wide, 10);
            }
            self.hits.push((wide, r.hit));
        }
        let mut x = 0;
        match &r.mark {
            Mark::None => {}
            Mark::Tile(sign, a, b) => {
                tile(self.s, i.at(0, (h - 30) / 2, 30, 30), *sign, *a, *b);
                x = 43;
            }
            Mark::Dot(c) => {
                self.s.round_rect(i.at(1, (h - 11) / 2, 11, 11), 3, *c, 255);
                x = 26;
            }
            Mark::Art(a) => {
                let b = i.at(0, (h - 34) / 2, 34, 34);
                art(self.s, *a, b.x, b.y, 34);
                x = 46;
            }
            Mark::Signal(dbm) => {
                let b = i.at(0, 0, 20, h);
                let ink = palette().text;
                let dim = gui::blend(ink, palette().window, 170);
                let lit = crate::wifi_menu::bars(*dbm);
                crate::wifi_menu::draw_symbol(self.s, b.x + 10, b.y + h / 2 + 7, lit, ink, dim);
                x = 34;
            }
            Mark::Key(t, on) => {
                let b = i.at(0, (h - 26) / 2, 34, 26);
                if *on {
                    panes::button(self.s, b, 7, Kind::On, false);
                } else {
                    self.s.round_rect(b, 7, palette().window, 230);
                }
                let ink = if *on { WHITE } else { palette().text };
                self.s.label_center(Style::Small, b.x, b.w, b.y + 6, t, ink);
                x = 46;
            }
        }
        if line {
            panes::hair(self.s, i.at(x, -1, all.w - x, 1));
        }
        let mut end = all.w;
        for e in &r.ends {
            end = self.end(&i, h, end, e) - 9;
        }
        let w = (end - x).max(0);
        let ink = palette().text;
        if r.sub.is_empty() {
            i.start(self.s, Style::Body, i.at(x, 0, w, h), &r.title, ink);
        } else {
            let extra = (gui::line_height(Style::Body) - 24).max(0);
            let m = (h - 40 - 2 * extra) / 2;
            i.start(
                self.s,
                Style::Body,
                i.at(x, m, w, 22 + extra),
                &r.title,
                ink,
            );
            let soft = palette().soft;
            i.start(
                self.s,
                Style::Small,
                i.at(x, m + 21 + extra, w, 18 + extra),
                &r.sub,
                soft,
            );
        }
    }

    /// Draw one thing so that it ends at `end`; gives where it starts.
    fn end(&mut self, i: &Page, h: i32, end: i32, e: &End) -> i32 {
        let (s, hover) = (&mut *self.s, self.v.hover);
        let top = (h - 34) / 2;
        match e {
            End::Text(t) | End::Ink(t, _) => {
                let ink = if let End::Ink(_, c) = e {
                    *c
                } else {
                    palette().soft
                };
                let w = (label_width(Style::Body, t) + 2).min(end * 3 / 4);
                i.end(s, Style::Body, i.at(end - w, 0, w, h), t, ink);
                end - w - 3
            }
            End::Switch(on, hit) => {
                let b = i.at(end - 52, (h - 26) / 2, 52, 26);
                i.switch(s, b, *on, hover == *hit);
                self.hits.push((b, *hit));
                end - 52
            }
            End::Press(sign, t, hit) | End::Danger(sign, t, hit) => {
                let w = (Page::button_width(sign.is_some(), t)).max(72);
                let b = i.at(end - w, top, w, 34);
                let kind = if matches!(e, End::Danger(..)) && hover == *hit {
                    Kind::Stop
                } else {
                    Kind::Ctl
                };
                i.button(s, b, kind, *sign, t, hover == *hit, false);
                self.hits.push((b, *hit));
                end - w
            }
            End::Go(t, hit) => {
                let w = label_width(Style::Body, t) + 46;
                let b = i.at(end - w, top, w, 34);
                panes::button(s, b, 10, Kind::Ctl, hover == *hit);
                let q = i.part(b);
                q.start(s, Style::Body, q.at(14, 0, w - 38, 34), t, palette().text);
                s.sign(i.forward(), q.at(w - 28, 9, 16, 16), palette().soft, 255);
                self.hits.push((b, *hit));
                end - w
            }
            End::Pick(t, hit) => {
                let w = label_width(Style::Body, t) + 48;
                let b = i.at(end - w, top, w, 34);
                panes::button(s, b, 10, Kind::Ctl, hover == *hit);
                let q = i.part(b);
                q.start(s, Style::Body, q.at(14, 0, w - 40, 34), t, palette().text);
                let a = q.at(w - 28, 9, 16, 16);
                let (x, y, c) = (a.x + 8, a.y + 9, palette().text);
                s.line(x - 4, y - 2, x, y + 2, 2, c);
                s.line(x, y + 2, x + 4, y - 2, 2, c);
                self.hits.push((b, *hit));
                end - w
            }
            End::Choose(all) => {
                let names: Vec<&str> = all.iter().map(|a| a.0).collect();
                let w = Page::segments_width(&names, 15);
                let on = all.iter().position(|a| a.1).unwrap_or(usize::MAX);
                let hot = all.iter().position(|a| a.2 == hover);
                let b = i.at(end - w, top, w, 34);
                for (b, a) in i.segments(s, b, &names, &[], on, hot).into_iter().zip(all) {
                    self.hits.push((b, if a.1 { Hit::Nothing } else { a.2 }));
                }
                end - w
            }
            End::Steps(now, n, code, low, high) => {
                let (a, b) = (
                    label_width(Style::Small, low),
                    label_width(Style::Small, high),
                );
                let w = (end / 3).clamp(110, 200);
                let soft = palette().soft;
                i.start(s, Style::Small, i.at(end - b, 0, b + 2, h), high, soft);
                let x = end - b - 14 - w;
                let t = i.at(x, (h - 26) / 2, w, 26);
                let gaps = (*n - 1).max(1);
                let part = 13 * 1000 / w as u32;
                let at = part + (1000 - 2 * part) * (*now).min(gaps) / gaps;
                page::slider(s, i, t, at, true);
                let each = (w - 26) / gaps as i32;
                for k in 0..*n as i32 {
                    let r = i.at(x + 13 - each / 2 + k * each, 0, each, h);
                    self.hits
                        .push((r, Hit::App(self.v.window, code + k as u32)));
                }
                i.start(s, Style::Small, i.at(x - 14 - a, 0, a + 2, h), low, soft);
                x - 14 - a
            }
            End::Field(t, n, w) => {
                let code = sys::FIELD + *n as u32;
                let b = i.at(end - w, top, *w, 34);
                let a = self.v.prefs;
                let wrong = a.system.wrong == Some(*n);
                i.plain_field(s, b, t, a.focus == code, wrong, None, "");
                self.hits.push((b, Hit::App(self.v.window, code)));
                end - w
            }
            End::Opens => {
                let r = i.at(end - 16, (h - 16) / 2, 16, 16);
                s.sign(i.forward(), r, palette().soft, 255);
                end - 14
            }
            End::Lock => {
                s.sign(
                    Sign::Lock,
                    i.at(end - 16, (h - 16) / 2, 16, 16),
                    palette().soft,
                    255,
                );
                end - 16
            }
        }
    }

    /// The card at the top of a page: a large picture, a title, a line.
    pub fn hero(&mut self, a: Option<Art>, title: &str, sub: &str, ends: &[End]) -> Page {
        let q = self.card(92);
        let i = q.part(q.at(18, 0, q.c.w - 36, 92));
        let mut end = i.c.w;
        for e in ends {
            end = self.end(&i, 92, end, e) - 9;
        }
        if let Some(a) = a {
            let b = i.at(0, 16, 60, 60);
            art(self.s, a, b.x, b.y, 60);
        }
        let w = end - 78;
        let (text, soft) = (palette().text, palette().soft);
        i.start(self.s, Style::Heading, i.at(78, 20, w, 28), title, text);
        i.start(self.s, Style::Body, i.at(78, 49, w, 22), sub, soft);
        i
    }

    /// Small text on the page itself.
    pub fn note(&mut self, text: &str) {
        self.y = notes(self.s, &self.p, self.y - 3, text) + 10;
    }

    /// The same, in a colour.
    pub fn say(&mut self, text: &str, ink: u32) {
        let at = self.p.at(16, self.y - 3, self.p.c.w - 32, 0);
        self.y += self.p.lines(self.s, Style::Small, at, 20, text, ink) + 7;
    }

    /// The file of the system could not be written.
    fn not_written(&mut self) {
        if self.v.prefs.system.wrong == Some(sys::FIELDS) {
            let t = self.t(
                "This could not be saved on the disk.",
                "تعذّر حفظ هذا على القرص.",
            );
            self.say(t, error_text());
        }
    }

    /// Buttons to other pages: (what, its name, the page).
    pub fn links(&mut self, all: &[(&str, u32)]) {
        let l = self.v.l;
        let rows = all
            .iter()
            .map(|(t, n)| {
                let hit = self.hit(C_TAB + n);
                item(t, alloc::vec![End::Go(settings_page(*n, l).1, hit)])
            })
            .collect();
        self.rows("", rows);
    }
}

pub(super) fn ip(v: u64) -> String {
    if v == 0 {
        "—".into()
    } else {
        format!("{}", os::net::Ipv4(v as u32))
    }
}

/// Draw page `v.tab` from `y`; gives where it ends.
pub(super) fn draw(s: &mut Canvas, hits: &mut Hits, p: &Page, y: i32, v: &Shown) -> i32 {
    let mut f = Flow {
        s,
        hits,
        p: *p,
        y,
        v,
    };
    let locked = v.users.2 && v.users.0.unlocked.is_none();
    if locked && v.prefs.system.asking.is_some() && sys::LOCKED.contains(&v.tab) {
        let g = f.p.part(f.p.at(0, y, f.p.c.w, 0));
        let h = crate::users_page::lock(f.s, f.hits, v.window, &g, v.users.0, v.users.1, v.hover);
        f.y += h + GAP;
        if v.users.0.error {
            f.y -= 6;
            f.say(&v.users.0.note, error_text());
        }
    }
    match v.tab {
        1 => language(&mut f),
        2 => about(&mut f),
        3 => assistant(&mut f),
        8 => network(&mut f),
        9 => notices(&mut f),
        10 => access(&mut f),
        11 => keyboard(&mut f),
        12 => mouse(&mut f),
        13 => power(&mut f),
        14 => time(&mut f),
        15 => apps(&mut f),
        16 => storage(&mut f),
        17 => update(&mut f),
        _ => {}
    }
    f.y
}

/// What was found for the words in the search field.
pub(super) fn found(s: &mut Canvas, hits: &mut Hits, p: &Page, y: i32, v: &Shown) -> i32 {
    let mut f = Flow {
        s,
        hits,
        p: *p,
        y,
        v,
    };
    let rows: Vec<Row> = v
        .prefs
        .found(v.l)
        .into_iter()
        .take(12)
        .map(|n| {
            let (tab, en, ar) = INDEX[n];
            item(
                tr(v.l, en, ar),
                alloc::vec![End::Text(settings_page(tab, v.l).1.into())],
            )
            .opens(f.hit(FOUND + n as u32))
        })
        .collect();
    if rows.is_empty() {
        f.y += 4;
        f.note(tr(v.l, "Nothing has this name.", "لا يوجد إعداد بهذا الاسم."));
    } else {
        f.rows("", rows);
    }
    f.y
}

fn network(f: &mut Flow) {
    let (w, n) = (f.v.wifi, os::netinfo());
    let wifi = w.connected() && w.mac == n.mac;
    let cable = n.up != 0 && !wifi;
    let (title, sub) = if cable {
        (f.t("Connected by cable", "متصل بالكابل").into(), ip(n.ip))
    } else if w.connected() {
        let how = match crate::wifi_menu::bars(w.signal) {
            3 => f.t("Wi-Fi, strong signal", "Wi-Fi، إشارة قوية"),
            2 => f.t("Wi-Fi, fair signal", "Wi-Fi، إشارة متوسطة"),
            _ => f.t("Wi-Fi, weak signal", "Wi-Fi، إشارة ضعيفة"),
        };
        (
            format!("{} {}", f.t("Connected to", "متصل بـ"), w.ssid),
            how.into(),
        )
    } else if w.joining() {
        (
            format!("{} {}…", f.t("Connecting to", "جارٍ الاتصال بـ"), w.ssid),
            "Wi-Fi".into(),
        )
    } else {
        (
            f.t("Not connected", "غير متصل").into(),
            if w.card {
                f.t("Choose a network below.", "اختر شبكة من الأسفل.").into()
            } else {
                f.t("Plug in a network cable.", "وصّل كابل الشبكة.").into()
            },
        )
    };
    let leave = Hit::Wifi(crate::wifi_menu::W_LEAVE);
    let ends = if !cable && (w.connected() || w.joining()) {
        alloc::vec![End::Press(None, f.t("Forget", "انسَ الشبكة"), leave)]
    } else {
        Vec::new()
    };
    let picture = if cable {
        Art::Tile(Sign::Net, 0x4bb4ff, 0x0b7be8)
    } else {
        Art::Section(0)
    };
    f.hero(Some(picture), &title, &sub, &ends);

    if w.card || !w.broken.is_empty() {
        let mut rows = Vec::new();
        if !w.broken.is_empty() {
            let t = f.t("The card stopped", "توقفت البطاقة");
            rows.push(item(
                t,
                alloc::vec![End::Ink(w.broken.clone(), error_text())],
            ));
        }
        for (k, net) in w.nets.iter().take(8).enumerate() {
            let on = w.connected() && w.ssid == net.ssid;
            let end = if on {
                End::Ink(f.t("Connected", "متصل").into(), success_text())
            } else if net.security == "WPA2" {
                let hit = Hit::Wifi(crate::wifi_menu::W_NET + k as u32);
                End::Press(None, f.t("Connect", "اتصل"), hit)
            } else {
                let t = f.t("not supported", "غير مدعوم");
                End::Text(format!("{} · {}", net.security, t))
            };
            rows.push(item(&net.ssid, alloc::vec![end, End::Lock]).mark(Mark::Signal(net.signal)));
        }
        let hit = Hit::Wifi(crate::wifi_menu::W_SCAN);
        let again = End::Press(Some(Sign::Find), f.t("Search", "ابحث"), hit);
        rows.push(item(
            f.t("Look for networks again", "البحث عن الشبكات من جديد"),
            alloc::vec![again],
        ));
        f.rows("Wi-Fi", rows);
    }
    address(f, &n);
    firewall(f);
}

/// The address: from the network, or typed by hand.
fn address(f: &mut Flow, n: &os::NetInfo) {
    let a = &f.v.prefs.system;
    if let Some((_, end)) = &a.trial {
        let left = end.saturating_sub(os::uptime_ms()).div_ceil(1000);
        let back = format!("{} ({left})", f.t("Go back", "ارجع"));
        let ends = alloc::vec![
            End::Press(None, f.t("Keep", "أبقِه"), f.hit(sys::KEEP)),
            End::Press(None, &back, f.hit(sys::UNDO)),
        ];
        let rows = alloc::vec![
            item(
                f.t("Does the network still work?", "هل ما زالت الشبكة تعمل؟"),
                ends
            )
            .sub(f.t(
                "With no answer the address before comes back.",
                "بلا جواب يعود العنوان السابق وحده."
            ))
        ];
        f.rows(f.t("Keep this address?", "أتبقي هذا العنوان؟"), rows);
        return;
    }
    let how = alloc::vec![
        (f.t("Automatic", "تلقائي"), !a.hand, f.hit(sys::DHCP)),
        (f.t("By hand", "يدوي"), a.hand, f.hit(sys::HAND)),
    ];
    let mut rows = alloc::vec![item(
        f.t("How it is set", "طريقة الضبط"),
        alloc::vec![End::Choose(how)]
    )];
    let names = [
        f.t("This computer", "هذا الحاسوب"),
        f.t("Router", "الراوتر"),
        f.t("Names (DNS)", "الأسماء (DNS)"),
        f.t("Mask", "القناع"),
    ];
    for (k, (name, v)) in names
        .into_iter()
        .zip([n.ip, n.gateway, n.dns, n.mask])
        .enumerate()
    {
        rows.push(if a.hand {
            item(name, alloc::vec![End::Field(&a.typed[k + 1], k + 1, 180)])
        } else {
            value(name, ip(v))
        });
    }
    let mac: Vec<String> = (0..6)
        .rev()
        .map(|i| format!("{:02X}", n.mac >> (8 * i) & 255))
        .collect();
    rows.push(value(
        f.t("Card address (MAC)", "عنوان البطاقة (MAC)"),
        if n.mac == 0 {
            "—".into()
        } else {
            mac.join(":")
        },
    ));
    if a.hand {
        let go = End::Press(
            None,
            f.t("Use this address", "استعمل هذا العنوان"),
            f.hit(sys::APPLY),
        );
        rows.push(item(
            f.t(
                "The one before comes back if it does not work.",
                "يعود العنوان السابق إن لم يعمل.",
            ),
            alloc::vec![go],
        ));
    }
    f.rows(f.t("Address", "العنوان"), rows);
    let what = match a.wrong {
        Some(1) => f.t(
            "This computer's address is not one the mask allows.",
            "عنوان هذا الحاسوب لا يناسب القناع.",
        ),
        Some(2) => f.t(
            "The router must be another address in the same network.",
            "الراوتر يجب أن يكون عنوانًا آخر في الشبكة نفسها.",
        ),
        Some(3) => f.t(
            "The address for names (DNS) is not right.",
            "عنوان الأسماء (DNS) غير صحيح.",
        ),
        Some(4) => f.t(
            "The mask is not right. At home it is mostly 255.255.255.0.",
            "القناع غير صحيح. في البيت يكون غالبًا 255.255.255.0.",
        ),
        _ => "",
    };
    if !what.is_empty() {
        f.say(what, error_text());
    }
}

/// What other computers may begin with this one.
fn firewall(f: &mut Flow) {
    let a = &f.v.prefs.system;
    let on = a.on("firewall", "off");
    let sw = |on, code| alloc::vec![End::Switch(on, Hit::App(f.v.window, code))];
    let mut rows = alloc::vec![
        item(
            f.t("Block what others start", "امنع ما يبدأه الآخرون"),
            sw(on, sys::FIREWALL)
        )
        .sub(f.t(
            "Your own browsing and downloads are never blocked.",
            "لا يمنع تصفحك ولا تنزيلاتك.",
        ))
    ];
    if on {
        rows.push(
            item(
                f.t(
                    "Answer a connection check (ping)",
                    "أجب على فحص الاتصال (ping)",
                ),
                sw(a.on("firewall.ping", "no"), sys::PING),
            )
            .sub(f.t(
                "It tells another computer that this one is on.",
                "يعرف منه حاسوب آخر أن هذا يعمل.",
            )),
        );
        for (n, p) in a.ports().into_iter().enumerate() {
            let name = match p {
                7 => f.t(" · echo test", " · فحص الصدى"),
                80 => f.t(" · web", " · ويب"),
                _ => "",
            };
            let shut = f.hit(sys::CLOSE_PORT + n as u32);
            rows.push(item(
                &format!("{} {p}{name}", f.t("Open port", "منفذ مفتوح")),
                alloc::vec![End::Press(None, f.t("Close it", "أغلقه"), shut)],
            ));
        }
        rows.push(
            item(
                f.t("Open another port", "افتح منفذًا آخر"),
                alloc::vec![
                    End::Press(None, f.t("Open", "افتح"), f.hit(sys::ADD_PORT)),
                    End::Field(&a.typed[5], 5, 90),
                ],
            )
            .sub(f.t(
                "Only for a program that others connect to.",
                "فقط لبرنامج يتصل به الآخرون.",
            )),
        );
    }
    f.rows(f.t("Firewall", "الجدار الناري"), rows);
    if a.wrong == Some(5) {
        f.say(
            f.t(
                "A port is a number from 1 to 65535.",
                "المنفذ رقم من 1 إلى 65535.",
            ),
            error_text(),
        );
    }
    f.not_written();
}

/// The letter a field takes for `c`: digits as others write them, and for a
/// `number` the point where the Arabic keyboard has another letter.
pub(super) fn typed(c: char, number: bool) -> Option<char> {
    let c = match c {
        '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
        'ز' if number => '.',
        _ => c,
    };
    let fits = if number {
        c.is_ascii_digit() || c == '.'
    } else {
        c.is_ascii_alphanumeric() || c == '-'
    };
    fits.then_some(c)
}

pub(super) fn hour(h: u32) -> String {
    format!("{h:02}:00")
}

fn notices(f: &mut Flow) {
    let a = f.v.prefs;
    let night = alloc::vec![
        End::Switch(a.night, f.hit(NIGHT)),
        End::Pick(hour(a.until), f.hit(UNTIL)),
        End::Text(f.t("to", "إلى").into()),
        End::Pick(hour(a.from), f.hit(FROM)),
        End::Text(f.t("from", "من").into()),
    ];
    let dnd = alloc::vec![End::Switch(a.dnd, f.hit(DND))];
    let rows = alloc::vec![
        item(f.t("Do not disturb", "عدم الإزعاج"), dnd)
            .sub(f.t("Nothing comes up over your work.", "لا يظهر شيء فوق عملك.")),
        item(f.t("Every night", "كل ليلة"), night),
    ];
    f.rows("", rows);
    let rows = alloc::vec![
        item(
            f.t("A USB drive was connected", "توصيل فلاشة أو قرص USB"),
            alloc::vec![End::Switch(!a.quiet, f.hit(USB))]
        ),
        item(
            f.t("What happened today", "ما حدث اليوم"),
            alloc::vec![End::Press(None, f.t("Show", "اعرضه"), Hit::Clock)]
        ),
    ];
    f.rows(f.t("The system", "النظام"), rows);
    // Only the apps that have sent one: a switch for another does nothing.
    let rows: Vec<Row> = a
        .tellers
        .iter()
        .enumerate()
        .filter_map(|(n, (id, on))| {
            let app = f.v.programs.iter().find(|p| p.id == *id)?;
            let on = End::Switch(*on, f.hit(TELLER + n as u32));
            let name = app.title(f.v.l == Lang::Ar);
            Some(item(name, alloc::vec![on]).mark(Mark::Art(icon_of(app))))
        })
        .collect();
    if !rows.is_empty() {
        f.rows(
            f.t("Apps that may send them", "التطبيقات التي ترسلها"),
            rows,
        );
    }
    f.note(f.t(
        "Permission requests and a nearly empty battery always show.",
        "طلبات الموافقة وتنبيه البطارية الضعيفة تظهر دائمًا.",
    ));
}

fn access(f: &mut Flow) {
    let (a, k) = (f.v.prefs, f.v.look);
    let on = |x, hit| alloc::vec![End::Switch(x, hit)];
    let rows = alloc::vec![
        item(
            f.t("More contrast", "تباين أعلى"),
            on(a.contrast, f.hit(CONTRAST))
        )
        .sub(f.t("Darker text and clearer lines.", "نص أغمق وخطوط أوضح.")),
        item(f.t("Less motion", "حركة أقل"), on(a.reduced, f.hit(MOTION))).sub(f.t(
            "Windows and menus appear without sliding.",
            "النوافذ والقوائم تظهر دون انزلاق.",
        )),
        item(
            f.t("No see-through glass", "بلا زجاج شفاف"),
            on(!k.glass, f.hit(C_GLASS))
        )
        .sub(f.t(
            "The side, the menus and the Dock become solid.",
            "الجانب والقوائم والـDock تصير بلون واحد.",
        )),
    ];
    f.rows(f.t("Seeing", "الرؤية"), rows);
    let sizes = ["100%", "115%", "130%", "150%"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| (label, a.reading == i, f.hit(READING + i as u32)))
        .collect();
    f.rows(
        f.t("Desktop text", "نص سطح المكتب"),
        alloc::vec![item("", alloc::vec![End::Choose(sizes)])],
    );
    f.links(&[
        (f.t("Size of everything", "حجم كل شيء"), 6),
        (f.t("Speed of the pointer", "سرعة المؤشر"), 12),
    ]);
}

fn keyboard(f: &mut Flow) {
    let (a, l, now) = (f.v.prefs, f.v.l, f.v.keyboard);
    let rows = KEYBOARDS
        .iter()
        .enumerate()
        .map(|(n, (sign, en, ar))| {
            // One Latin keyboard stays: passwords are written with it.
            let needed = n > 0 && !a.have[3 - n];
            let mut ends = if needed {
                Vec::new()
            } else {
                alloc::vec![End::Switch(a.have[n], f.hit(HAVE + n as u32))]
            };
            if n == now {
                let t = f.t("In use", "مستعمل الآن").into();
                ends.push(End::Ink(t, success_text()));
            } else if a.have[n] {
                ends.push(End::Press(
                    None,
                    f.t("Use", "استعمله"),
                    f.hit(USE + n as u32),
                ));
            }
            item(tr(l, en, ar), ends).mark(Mark::Key(sign, n == now))
        })
        .collect();
    f.rows(f.t("Layouts", "التخطيطات"), rows);
    f.note(f.t(
        "Alt+Shift goes from one to the next.",
        "المفتاحان Alt+Shift ينقلانك من تخطيط إلى التالي.",
    ));
    let q = f.card(212);
    let step = ((q.c.w - 32) / 13).min(50);
    for (line, keys) in ["`1234567890-=", "qwertyuiop[]", "asdfghjkl;'", "zxcvbnm,./"]
        .iter()
        .enumerate()
    {
        let start = q.c.x + (q.c.w - keys.len() as i32 * step) / 2;
        for (j, key) in keys.chars().enumerate() {
            let b = Rect::new(
                start + j as i32 * step + 2,
                q.c.y + 14 + line as i32 * 47,
                step - 5,
                41,
            );
            let mut buf = [0; 4];
            let arabic = crate::wayland::arabic::key(key).filter(|_| now == 0);
            let text = arabic.unwrap_or_else(|| {
                let c = if now == 2 {
                    crate::layouts::sign(key)
                } else {
                    key
                };
                c.to_ascii_uppercase().encode_utf8(&mut buf)
            });
            let paper = if is_light() { WHITE } else { palette().window };
            f.s.shadow(b, 8, 3, 1, 40);
            f.s.round_rect(b, 8, paper, 255);
            f.s.label_center(Style::Body, b.x, b.w, b.y + 10, text, palette().text);
        }
    }
    let q = f.card(58);
    let b = q.at(14, 10, q.c.w - 28, 38);
    let hint = f.t("Try it: type here", "جرّبه: اكتب هنا");
    q.plain_field(f.s, b, &a.test, a.focus == TEST, false, None, hint);
    let hit = f.hit(TEST);
    f.hits.push((b, hit));
    let steps =
        |now: usize, code, low, high| alloc::vec![End::Steps(now as u32, 5, code, low, high)];
    let rows = alloc::vec![
        item(
            f.t("Wait before it repeats", "الانتظار قبل التكرار"),
            steps(a.wait, WAIT, f.t("Short", "قصير"), f.t("Long", "طويل"))
        ),
        item(
            f.t("How fast it repeats", "سرعة التكرار"),
            steps(a.rate, RATE, f.t("Slow", "بطيء"), f.t("Fast", "سريع"))
        ),
    ];
    f.rows(f.t("Holding a key", "إبقاء المفتاح مضغوطًا"), rows);
    f.links(&[(f.t("Language of the screens", "لغة الشاشات"), 1)]);
}

fn mouse(f: &mut Flow) {
    let a = f.v.prefs;
    // Two cards, side by side: what the page does.
    let h = 118;
    let q = {
        let from = f.y;
        f.y += h + GAP;
        panel(f.s, &f.p, from, h, f.t("Scrolling", "التمرير"))
    };
    let w = (q.c.w - 36 - 12) / 2;
    for (i, (on, title, sub)) in [
        (
            !a.reverse,
            f.t("The usual way", "الطريقة المعتادة"),
            f.t("Wheel down, page down", "العجلة للأسفل، تنزل الصفحة"),
        ),
        (
            a.reverse,
            f.t("The other way", "بالعكس"),
            f.t("Wheel down, page up", "العجلة للأسفل، تصعد الصفحة"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let r = q.at(18 + i as i32 * (w + 12), 40, w, 64);
        let hit = f.hit(REVERSE);
        let paper = if is_light() { WHITE } else { palette().window };
        f.s.round_rect(r, 12, paper, 255);
        if on {
            f.s.round_rect(r, 12, accent(), 30);
            f.s.round_outline(r, 12, accent(), 255);
            f.s.round_outline(r.grow(-1), 11, accent(), 255);
        } else {
            f.s.round_outline(r, 12, edge(), if f.v.hover == hit { 90 } else { 36 });
            f.hits.push((r, hit));
        }
        let c = q.part(r);
        let (ink, soft) = (palette().text, palette().soft);
        // The wheel, and the page beside it.
        let m = c.at(14, 14, 22, 36);
        f.s.round_outline(m, 11, ink, 255);
        f.s.line(m.x + 11, m.y + 8, m.x + 11, m.y + 14, 2, accent());
        let t = c.at(42, 14, 22, 36);
        f.s.round_outline(t, 4, ink, 255);
        let d = if i == 0 { 1 } else { -1 };
        let (x, y) = (t.x + 11, t.y + 18);
        f.s.line(x, y - 8, x, y + 8, 2, accent());
        f.s.line(x - 4, y + 4 * d, x, y + 8 * d, 2, accent());
        f.s.line(x + 4, y + 4 * d, x, y + 8 * d, 2, accent());
        c.start(f.s, Style::Body, c.at(76, 11, w - 84, 22), title, ink);
        c.start(f.s, Style::Small, c.at(76, 33, w - 84, 18), sub, soft);
    }
    let speed = |now: usize, code| {
        let t = f.t("Speed of the pointer", "سرعة المؤشر");
        let (slow, fast) = (f.t("Slow", "بطيء"), f.t("Fast", "سريع"));
        let steps = End::Steps(now as u32, SPEEDS.len() as u32, code, slow, fast);
        alloc::vec![item(t, alloc::vec![steps])]
    };
    let (mouse, pad) = (speed(a.speed, SPEED), speed(a.pad_speed, PAD_SPEED));
    if a.pad {
        f.rows(f.t("Mouse", "الفأرة"), mouse);
        f.rows(f.t("Touchpad", "لوحة اللمس"), pad);
    } else {
        f.rows(f.t("Pointer", "المؤشر"), mouse);
        f.note(f.t(
            "For the mouse, and for a touchpad that works as one.",
            "للفأرة، وللوحة اللمس التي تعمل مثلها.",
        ));
    }
}

fn power(f: &mut Flow) {
    let a = f.v.prefs;
    let l = f.v.l;
    if let Some(b) = os::battery() {
        let charging = b.charging || b.ac == Some(true);
        let title = if b.charging {
            format!("{}%{}", b.percent, f.t(", charging", "، تُشحن"))
        } else {
            format!("{}%", b.percent)
        };
        let sub = match (b.charging, b.ac) {
            (true, _) => f.t("On mains power", "موصولة بالكهرباء"),
            (_, Some(true)) => f.t("On mains power, not charging", "موصولة بالكهرباء ولا تُشحن"),
            _ => f.t("On battery", "على البطارية"),
        };
        let i = f.hero(None, &title, sub, &[]);
        let r = i.at(2, 31, 54, 30);
        let ink = palette().text;
        f.s.round_outline(r, 8, ink, 255);
        f.s.round_outline(r.grow(-1), 7, ink, 255);
        f.s.round_rect(i.at(58, 40, 4, 12), 2, ink, 255);
        let c = if b.percent <= 15 && !charging {
            0xe8344f
        } else {
            0x1fae6b
        };
        let w = (46 * b.percent.min(100) as i32 / 100).max(4);
        f.s.round_rect(i.at(6, 35, w, 22), 4, c, 255);
    }
    // Without a person there is no password, and nothing to lock.
    let locks = f.v.users.2;
    let name = f.t("When you leave the computer", "عندما تترك الحاسوب");
    let off = End::Pick(delay_name(a.dark_after, l), f.hit(DARK));
    let mut rows = alloc::vec![item(
        f.t("Turn the screen off", "إطفاء الشاشة"),
        alloc::vec![off]
    )];
    if locks {
        let pick = End::Pick(delay_name(a.delay, l), f.hit(LOCK));
        rows.push(
            item(f.t("Lock by itself", "يُقفل وحده"), alloc::vec![pick]).sub(f.t(
                "Your password opens it. Programs keep running.",
                "تفتحه كلمة مرورك، وتبقى البرامج تعمل.",
            )),
        );
    }
    let q = f.rows_from(name, 104, rows);
    // The line of time: leaving, the screen, the lock.
    let (x0, x1, y) = (30, q.c.w - 60, 62);
    let at = |m: u64| x0 + (x1 - x0) * m.min(30) as i32 / 30;
    let bar = |x: i32, to: i32| q.at(x, y - 3, (to - x).max(1), 6);
    f.s.round_rect(bar(x0, x1), 3, edge(), 36);
    let lock = (locks && a.delay > 0).then_some(a.delay);
    let dark = (a.dark_after > 0).then_some(a.dark_after);
    let first = dark.into_iter().chain(lock).min();
    if let (Some(d), Some(k)) = (dark, lock) {
        f.s.round_rect(bar(at(d.min(k)), at(d.max(k))), 3, accent(), 255);
    }
    f.s.round_rect(bar(x0, first.map_or(x1, at)), 3, 0x1fae6b, 255);
    let (text, soft) = (palette().text, palette().soft);
    // Over the line or under it: two that are near do not meet.
    let mut dot = |x: i32, c: u32, t: &str, sub: &str, over: bool| {
        let b = q.at(x - 7, y - 7, 14, 14);
        f.s.disc(b.x + 7, b.y + 7, 8, WHITE, 255);
        f.s.disc(b.x + 7, b.y + 7, 6, c, 255);
        if x == x0 {
            q.start(f.s, Style::Small, q.at(18, y + 12, 130, 18), t, text);
            return;
        }
        let whole = if sub.is_empty() {
            String::from(t)
        } else {
            format!("{t} · {sub}")
        };
        let w = label_width(Style::Small, &whole) + 8;
        let r = q.at(
            (x - w / 2).clamp(16, q.c.w - w - 16),
            if over { y - 28 } else { y + 12 },
            w,
            18,
        );
        f.s.label_center(Style::Small, r.x, r.w, r.y + 1, &whole, soft);
    };
    dot(x0, accent(), tr(l, "You leave", "تتركه"), "", false);
    if let Some(m) = lock {
        let sub = delay_name(m, l);
        dot(at(m), 0xf2a033, tr(l, "Locks", "يُقفل"), &sub, false);
    }
    if let Some(m) = dark {
        let sub = delay_name(m, l);
        dot(
            at(m),
            0x2f7fff,
            tr(l, "Screen off", "تنطفئ الشاشة"),
            &sub,
            true,
        );
    }
    if os::lid_closed().is_some() {
        let pick = End::Pick(lid_name(a.lid, l).into(), f.hit(LID));
        let rows = alloc::vec![item(
            f.t("When you close it", "عندما تغلقه"),
            alloc::vec![pick]
        )];
        f.rows(f.t("Lid", "الغطاء"), rows);
    }
    f.note(f.t(
        "Off means a black picture, as dim as this screen goes. Its lamp stays on.",
        "الإطفاء صورة سوداء بأقل سطوع لهذه الشاشة، ويبقى مصباحها مضاء.",
    ));
    let rest = End::Press(None, f.t("Now", "الآن"), f.hit(REST));
    f.rows(
        "",
        alloc::vec![
            item(f.t("Screen standby", "خمول الشاشة"), alloc::vec![rest]).sub(f.t(
                "Apps stay running. Use a key or the mouse to wake.",
                "تبقى البرامج قيد التشغيل. حرّك الفأرة أو اضغط مفتاحًا للإيقاظ."
            ))
        ],
    );
    let lock = End::Press(Some(Sign::Lock), f.t("Lock", "اقفل"), Hit::Lock);
    f.rows(
        "",
        alloc::vec![item(f.t("Lock it now", "أقفله الآن"), alloc::vec![lock])],
    );
    f.links(&[(f.t("Brightness", "السطوع"), 6)]);
}

fn language(f: &mut Flow) {
    let ar = f.v.l == Lang::Ar;
    let both = alloc::vec![("English", !ar, Hit::Lang), ("العربية", ar, Hit::Lang),];
    let rows = alloc::vec![item(
        f.t("Language", "اللغة"),
        alloc::vec![End::Choose(both)]
    )];
    f.rows(f.t("Language of the screens", "لغة الشاشات"), rows);
    f.note(f.t(
        "Arabic text is joined and laid out right to left.",
        "النص العربي يُوصل ويُكتب من اليمين إلى اليسار.",
    ));
    f.links(&[
        (f.t("What you type with", "ما تكتب به"), 11),
        (f.t("Clock", "الساعة"), 14),
    ]);
}

/// From Sunday, as `weekday` counts.
const DAYS: [(&str, &str); 7] = [
    ("Sunday", "الأحد"),
    ("Monday", "الاثنين"),
    ("Tuesday", "الثلاثاء"),
    ("Wednesday", "الأربعاء"),
    ("Thursday", "الخميس"),
    ("Friday", "الجمعة"),
    ("Saturday", "السبت"),
];
const MONTHS: [(&str, &str); 12] = [
    ("January", "يناير"),
    ("February", "فبراير"),
    ("March", "مارس"),
    ("April", "أبريل"),
    ("May", "مايو"),
    ("June", "يونيو"),
    ("July", "يوليو"),
    ("August", "أغسطس"),
    ("September", "سبتمبر"),
    ("October", "أكتوبر"),
    ("November", "نوفمبر"),
    ("December", "ديسمبر"),
];

/// The large digits of the lock screen at half their size, `x` from the
/// start of the line.
fn large(s: &mut Canvas, q: &Page, x: i32, y: i32, text: &str) {
    let w = label_width(Style::Clock, text) + 4;
    let h = gui::line_height(Style::Clock) + 8;
    let r = q.at(x, y, w / 2, h / 2);
    if r.intersect(&s.clip).is_empty() {
        return;
    }
    let Some(mut c) = Canvas::new(w, h) else {
        return;
    };
    c.fill(Rect::new(0, 0, w, h), 0);
    c.label(Style::Clock, 2, 2, text, 0xffffff);
    let ink = palette().text;
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            let at = |i: i32, j: i32| c.px[((2 * y + j) * w + 2 * x + i) as usize] & 255;
            let a = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4;
            if a > 0 {
                s.mix(r.x + x, r.y + y, ink, a);
            }
        }
    }
}

fn time(f: &mut Flow) {
    let a = f.v.prefs;
    let l = f.v.l;
    let (y, m, d, h, min, sec) = os::local_time();
    let z = os::clock().2;
    let q = f.card(96);
    let all = a.time(h, min, sec);
    let (digits, half) = all.split_once(' ').unwrap_or((&all, ""));
    large(f.s, &q, 18, 20, digits);
    let x = 18 + label_width(Style::Clock, digits) / 2 + 12;
    q.start(
        f.s,
        Style::Heading,
        q.at(x, 44, 60, 28),
        half,
        palette().soft,
    );
    let day = DAYS[crate::weekday(y, m, d) % 7];
    let month = MONTHS[(m as usize).clamp(1, 12) - 1];
    let date = format!(
        "{}{} {} {} {}",
        tr(l, day.0, day.1),
        tr(l, ",", ""),
        d,
        tr(l, month.0, month.1),
        y
    );
    let w = q.c.w / 2;
    let r = q.at(q.c.w - 18 - w, 20, w, 28);
    q.end(f.s, Style::Strong, r, &date, palette().text);
    let sign = if z < 0 { "-" } else { "+" };
    let mut utc = format!("UTC{}{:02}:{:02}", sign, z.abs() / 3600, z.abs() / 60 % 60);
    let city = a.system.city().map(|n| tr(l, CITIES[n].en, CITIES[n].ar));
    if let Some(city) = city.filter(|c| *c != "UTC") {
        utc = format!("{city} · {utc}");
    }
    let r = q.at(q.c.w - 18 - w, 48, w, 22);
    q.end(f.s, Style::Body, r, &utc, palette().soft);

    let zone = city.unwrap_or(f.t("Choose…", "اختر…"));
    let rows = alloc::vec![
        item(
            f.t("City", "المدينة"),
            alloc::vec![End::Pick(zone.into(), f.hit(sys::ZONE))]
        )
        .sub(f.t(
            "The clock changes at once, and with summer time where there is one.",
            "تتغير الساعة فورًا، وتتبع التوقيت الصيفي حيث يوجد.",
        )),
        item(
            f.t("Set it from the internet", "اضبط الوقت من الإنترنت"),
            alloc::vec![End::Switch(
                a.system.on("time.sync", "no"),
                f.hit(sys::SYNC)
            )]
        )
        .sub(f.t(
            "It asks several time servers, and takes what they agree on.",
            "يسأل عدة خوادم وقت، ويأخذ ما تتفق عليه.",
        )),
    ];
    f.rows(f.t("Where you are", "أين أنت"), rows);
    f.not_written();

    let hours = alloc::vec![
        (f.t("24 hours", "24 ساعة"), !a.twelve, f.hit(CLOCK)),
        (f.t("12 hours", "12 ساعة"), a.twelve, f.hit(CLOCK)),
    ];
    let rows = alloc::vec![
        item(f.t("Hours", "الساعات"), alloc::vec![End::Choose(hours)]),
        item(
            f.t("Show seconds", "إظهار الثواني"),
            alloc::vec![End::Switch(a.seconds, f.hit(SECONDS))]
        ),
    ];
    f.rows(f.t("How the clock looks", "شكل الساعة"), rows);
}

/// The system's own programs that are windows of the desktop.
pub(super) const OWN: [(usize, Icon, &str, &str); 5] = [
    (crate::A_FILES, Icon::Files, "Files", "الملفات"),
    (crate::A_TERMINAL, Icon::Terminal, "Terminal", "الطرفية"),
    (
        crate::A_MONITOR,
        Icon::Monitor,
        "System Monitor",
        "مراقب النظام",
    ),
    (crate::A_ACTIVITY, Icon::Activity, "Activity", "النشاط"),
    (crate::A_SHOT, Icon::Screenshot, "Screenshot", "لقطة الشاشة"),
];

fn added(app: &crate::userapps::UserApp) -> bool {
    app.program.starts_with("/disk/apps/")
}

/// How large an app is: all of its folder, or its program where it is one of
/// the system's.
pub(super) fn app_size(app: &crate::userapps::UserApp) -> u64 {
    let size = |path: &str| os::stat(path).map_or(0, |st| st.size);
    let Some(dir) = app.program.strip_suffix("/program") else {
        return size(&app.program);
    };
    let all = os::readdir(dir).unwrap_or_default();
    all.iter().map(|(_, n)| size(&format!("{dir}/{n}"))).sum()
}

/// Its own icon, or the plain one of a program.
fn icon_of(app: &crate::userapps::UserApp) -> Art<'_> {
    app.icon.as_deref().map_or(Art::Icon(Icon::App), Art::Own)
}

fn apps(f: &mut Flow) {
    let v = f.v;
    let ar = f.p.rtl;
    if let Some(one) = &v.prefs.app {
        return app(f, one);
    }
    let row = |app, name: &str, size: String, n: u32| {
        item(name, alloc::vec![End::Opens, End::Text(size)])
            .mark(Mark::Art(app))
            .opens(Hit::App(v.window, APP + n))
    };
    let mut rows: Vec<Row> = Vec::new();
    for (i, a) in v.programs.iter().enumerate().filter(|a| !added(a.1)) {
        rows.push(row(
            icon_of(a),
            a.title(ar),
            crate::files::size_text(app_size(a)),
            i as u32,
        ));
    }
    for (k, (_, icon, en, arabic)) in OWN.into_iter().enumerate() {
        let n = OWN_APP + k as u32;
        rows.push(row(Art::Icon(icon), tr(v.l, en, arabic), String::new(), n));
    }
    f.rows(f.t("Part of Sefar OS", "من النظام"), rows);
    let mut rows: Vec<Row> = Vec::new();
    for (i, a) in v.programs.iter().enumerate().filter(|a| added(a.1)) {
        rows.push(row(
            icon_of(a),
            a.title(ar),
            crate::files::size_text(app_size(a)),
            i as u32,
        ));
    }
    let files = End::Press(
        Some(Sign::Folder),
        f.t("Files", "الملفات"),
        f.hit(OPEN + crate::A_FILES as u32),
    );
    rows.push(
        item(f.t("Add an app", "إضافة تطبيق"), alloc::vec![files]).sub(f.t(
            "Open its .sr file in Files.",
            "افتح ملفه الذي ينتهي بـ ‎.sr‎ من الملفات.",
        )),
    );
    f.rows(f.t("Added by you", "أضفتها أنت"), rows);
}

/// One app: what it is, how big it is, who signed it.
fn app(f: &mut Flow, one: &One) {
    let v = f.v;
    let l = v.l;
    let part = f.t("Part of Sefar OS", "من النظام");
    let sys = || value(tr(l, "Signed by", "موقّع من"), "Sefar OS").mark(SEAL);
    let fresh = || {
        value(
            tr(l, "Updated", "التحديث"),
            tr(l, "with the system", "مع النظام"),
        )
        .mark(NAME)
    };
    let Some((i, a)) = v.programs.iter().enumerate().find(|(_, a)| a.id == one.id) else {
        // A window of the desktop itself.
        let Some((k, icon, ..)) = OWN.into_iter().find(|o| o.2 == one.id) else {
            f.note(f.t("This app is not here any more.", "لم يعد هذا التطبيق هنا."));
            return;
        };
        let open = End::Press(None, f.t("Open", "افتح"), f.hit(OPEN + k as u32));
        f.hero(Some(Art::Icon(icon)), &one.name, part, &[open]);
        f.rows(f.t("Information", "معلومات"), alloc::vec![sys(), fresh()]);
        return;
    };
    let mine = added(a);
    let sub = if one.version.is_empty() {
        String::from(part)
    } else {
        format!(
            "{} {} · {}",
            f.t("Version", "الإصدار"),
            one.version,
            crate::files::size_text(one.size)
        )
    };
    let open = End::Press(None, f.t("Open", "افتح"), Hit::UserApp(i));
    f.hero(Some(icon_of(a)), &one.name, &sub, &[open]);

    let total = (one.size + one.data.unwrap_or(0)).max(1);
    let mut rows =
        alloc::vec![value(f.t("The app", "التطبيق"), crate::files::size_text(one.size)).mark(BOX)];
    if let Some(data) = one.data {
        let t = f.t("What it saved for you", "ما حفظه لك");
        rows.push(value(t, crate::files::size_text(data)).mark(DRIVE));
    }
    let q = f.rows_from(f.t("Storage", "التخزين"), FIRST + 26, rows);
    let share = (one.size * 1000 / total) as u32;
    stack(
        f.s,
        &q,
        q.at(18, FIRST + 6, q.c.w - 36, 12),
        &[(share, 0x7346ea), (1000 - share, 0x619bff)],
    );

    let mut rows = Vec::new();
    if mine {
        rows.push(value(f.t("Signed by", "موقّع من"), one.key.as_str()).mark(SEAL));
        let by = f.t("Developer, as they wrote it", "المطوّر، كما كتب اسمه");
        rows.push(value(by, one.developer.as_str()).mark(NAME));
    } else {
        rows.push(sys());
        rows.push(fresh());
    }
    if let Some((en, ar)) = opens(&a.id) {
        rows.push(value(f.t("Opens", "يفتح"), tr(l, en, ar)).mark(OPENS));
    }
    f.rows(f.t("Information", "معلومات"), rows);
    if mine && !one.grant.is_empty() {
        let net = one.rights & os::cap::NET != 0;
        let mut ends = alloc::vec![End::Switch(net, f.hit(ALLOW_NET))];
        if !net {
            ends.push(End::Press(
                None,
                f.t("Open once", "افتح مرة"),
                f.hit(ONCE_NET),
            ));
        }
        f.rows(
            f.t("Next desktop launch", "التشغيل التالي من سطح المكتب"),
            alloc::vec![
                item(f.t("Network", "الشبكة"), ends),
                item(
                    f.t("Start other programs", "تشغيل برامج أخرى"),
                    alloc::vec![End::Switch(
                        one.rights & os::cap::SPAWN != 0,
                        f.hit(ALLOW_SPAWN)
                    )]
                )
            ],
        );
        f.note(f.t(
            "Close the app and reopen it for changes to apply.",
            "أغلق التطبيق وأعد فتحه لتطبيق التغييرات.",
        ));
    }
    let teller = v.prefs.tellers.iter().position(|t| t.0 == a.id);
    if let Some(n) = teller {
        let on = End::Switch(v.prefs.tellers[n].1, f.hit(TELLER + n as u32));
        let t = f.t("Notifications", "الإشعارات");
        let row = item(t, alloc::vec![on]).mark(Mark::Art(Art::Section(1)));
        f.rows(f.t("What it may do", "ما يُسمح له به"), alloc::vec![row]);
    }
    if mine {
        let bin = End::Danger(
            Some(Sign::Bin),
            f.t("Remove…", "أزِله…"),
            f.hit(REMOVE + i as u32),
        );
        let t = f.t("Remove this app", "إزالة هذا التطبيق");
        f.rows(
            "",
            alloc::vec![
                item(t, alloc::vec![bin]).sub(f.t("Your documents stay.", "تبقى مستنداتك."))
            ],
        );
    }
}

/// What the system opens with it.
fn opens(id: &str) -> Option<(&'static str, &'static str)> {
    use crate::documents::{EDITOR_ID, IMAGES_ID};
    Some(match id {
        crate::userapps::BROWSER_ID => ("Pages and links", "الصفحات والروابط"),
        EDITOR_ID => ("Text files", "الملفات النصية"),
        IMAGES_ID => ("Pictures", "الصور"),
        _ => return None,
    })
}

/// A bar in parts of a thousand, each in its colour; the rest stays empty.
fn stack(s: &mut Canvas, p: &Page, r: Rect, parts: &[(u32, u32)]) {
    let saved = s.clip;
    s.round_rect(r, r.h / 2, edge(), 36);
    let q = p.part(r);
    let (mut x, mut sum) = (0, 0);
    for &(part, c) in parts {
        sum += part;
        let to = r.w * sum.min(1000) as i32 / 1000;
        // What is there is seen, however small.
        let w = (to - x).max(if part > 0 { 2 } else { 0 });
        s.clip = q.at(x, 0, w, r.h).intersect(&saved);
        if !s.clip.is_empty() {
            s.round_rect(r, r.h / 2, c, 255);
        }
        x += w;
    }
    s.clip = saved;
}

/// The kinds `Storage` counts: (colour, English, Arabic, folder of the home).
pub(super) const KINDS: [(u32, &str, &str, &str); 7] = [
    (0x2f7bf0, "Videos", "الفيديو", "Videos"),
    (0xf2701d, "Pictures", "الصور", "Pictures"),
    (0x12a594, "Sound", "الصوت", "Music"),
    (0x3cb46e, "Documents", "المستندات", "Documents"),
    (0x8a93a6, "Other files of yours", "ملفات أخرى لك", ""),
    (0xe0457b, "Trash", "المهملات", ""),
    (0x8b7cf6, "Apps you added", "التطبيقات التي أضفتها", ""),
];

fn storage(f: &mut Flow) {
    let c = &f.v.prefs.storage;
    let l = f.v.l;
    let text = crate::files::size_text;
    let space = os::disk_space(&crate::files::home()).ok();
    let (total, free) = space.unwrap_or((0, 0));
    let used = total.saturating_sub(free);
    let sum: u64 = c.sizes.iter().sum();
    let mut rows = Vec::new();
    let mut parts = Vec::new();
    let share = |n: u64| (n.saturating_mul(1000) / total.max(1)) as u32;
    for (i, (color, en, ar, dir)) in KINDS.into_iter().enumerate() {
        let n = c.sizes[i];
        parts.push((share(n), color));
        let mut ends = Vec::new();
        if i == 5 {
            if n > 0 {
                ends.push(End::Press(
                    Some(Sign::Bin),
                    f.t("Empty…", "أفرغها…"),
                    f.hit(TRASH),
                ));
            }
        } else if i == 6 {
            ends.push(End::Press(None, f.t("Show", "اعرضها"), f.hit(C_TAB + 15)));
        } else if !dir.is_empty() {
            ends.push(End::Press(
                None,
                f.t("Open", "افتح"),
                f.hit(SHOW + i as u32),
            ));
        }
        ends.push(End::Text(text(n)));
        rows.push(item(tr(l, en, ar), ends).mark(Mark::Dot(color)));
    }
    let rest = used.saturating_sub(sum);
    if c.pending.is_empty() {
        parts.push((share(rest), 0xd39a00));
        rows.push(
            value(
                f.t("The system and the rest", "النظام وما تبقى"),
                text(rest),
            )
            .mark(Mark::Dot(0xd39a00)),
        );
    }
    let q = f.rows_from(f.t("This computer", "هذا الحاسوب"), FIRST + 98, rows);
    let i = q.part(q.at(18, FIRST + 4, q.c.w - 36, 52));
    let b = i.at(0, 1, 46, 46);
    art(f.s, Art::Section(8), b.x, b.y, 46);
    let (big, small) = if space.is_none() {
        (String::from(f.t("Unavailable", "غير متاح")), String::new())
    } else if l == Lang::Ar {
        (
            format!("متاح {}", text(free)),
            format!("المستعمل {} من {}", text(used), text(total)),
        )
    } else {
        (
            format!("{} free", text(free)),
            format!("{} of {} used", text(used), text(total)),
        )
    };
    let small = if !c.pending.is_empty() {
        format!("{}  ·  {}", small, f.t("counting…", "جارٍ العد…"))
    } else if c.partial {
        format!(
            "{}  ·  {}",
            small,
            f.t("some files were not counted", "لم تُعد بعض الملفات")
        )
    } else {
        small
    };
    let ink = palette().text;
    i.start(f.s, Style::Title, i.at(62, 0, i.c.w - 220, 30), &big, ink);
    let soft = palette().soft;
    i.start(
        f.s,
        Style::Small,
        i.at(62, 30, i.c.w - 220, 18),
        &small,
        soft,
    );
    let files = f.hit(OPEN + crate::A_FILES as u32);
    let e = End::Press(Some(Sign::Folder), f.t("Open Files", "افتح الملفات"), files);
    f.end(&i, 48, i.c.w, &e);
    stack(f.s, &q, q.at(18, FIRST + 66, q.c.w - 36, 18), &parts);

    let media = crate::files::mounted_media();
    let rows: Vec<Row> = media
        .iter()
        .enumerate()
        .take(8)
        .map(|(n, name)| {
            let (all, free) = os::disk_space(&format!("/media/{name}")).unwrap_or((0, 0));
            let sub = if l == Lang::Ar {
                format!("متاح {} من {}", text(free), text(all))
            } else {
                format!("{} free of {}", text(free), text(all))
            };
            let open = End::Press(
                None,
                tr(l, "Open", "افتح"),
                Hit::App(f.v.window, MEDIA + n as u32),
            );
            let out = End::Press(
                Some(Sign::Eject),
                tr(l, "Eject", "أخرجها"),
                Hit::App(f.v.window, sys::EJECT + n as u32),
            );
            item(&format!("USB · {name}"), alloc::vec![out, open])
                .sub(&sub)
                .mark(Mark::Tile(Sign::Usb, 0x8d99ab, 0x5d6980))
        })
        .collect();
    let name = f.t("Connected drives", "الوحدات المتصلة");
    if rows.is_empty() {
        let t = f.t("No USB drive is connected.", "لا توجد فلاشة موصولة.");
        f.rows(name, alloc::vec![item(t, Vec::new())]);
    } else {
        f.rows(name, rows);
    }
    match &f.v.prefs.system.ejected {
        Some((name, Ok(()))) => {
            let t = f.t("can be pulled out now.", "يمكن سحبها الآن.");
            f.say(&format!("{name}: {t}"), success_text());
        }
        Some((name, Err(e))) => {
            let t = if *e == 16 {
                f.t(
                    "a file on it is open. Close it, then try again.",
                    "ملف منها مفتوح. أغلقه ثم حاول من جديد.",
                )
            } else {
                f.t(
                    "it did not save everything. Do not pull it out yet.",
                    "لم تحفظ كل شيء بعد. لا تسحبها الآن.",
                )
            };
            f.say(&format!("{name}: {t}"), error_text());
        }
        None => {}
    }
}

fn update(f: &mut Flow) {
    let v = format!("Sefar OS {}", crate::version());
    let sub = if f.v.users.2 {
        f.t("On this computer's disk", "على قرص هذا الحاسوب")
    } else {
        f.t("Started from a USB drive or CD", "يعمل من فلاشة أو قرص CD")
    };
    f.hero(Some(Art::Logo), &v, sub, &[]);
    let pick = End::Press(
        Some(Sign::Doc),
        f.t("Choose the file…", "اختر الملف…"),
        f.hit(PHOTO + 20),
    );
    let rows = alloc::vec![
        item(
            f.t("From a file ending in .update", "من ملف ينتهي بـ ‎.update‎"),
            alloc::vec![pick]
        )
        .sub(f.t(
            "On this computer or on a USB drive.",
            "على هذا الحاسوب أو على فلاشة.",
        ))
    ];
    f.rows(f.t("Install a new version", "تثبيت نسخة جديدة"), rows);
    if f.v.prefs.error {
        f.note(f.t(
            "That was not a file ending in .update.",
            "ذلك ليس ملفًا ينتهي بـ ‎.update‎.",
        ));
    }
    f.note(f.t(
        "The file is shown first: its version, and who signed it. Your files and accounts stay.",
        "يُعرض الملف أولًا: نسخته ومن وقّعه. تبقى ملفاتك وحساباتك.",
    ));
}

/// The processor's own name for itself.
fn processor() -> String {
    use core::arch::x86_64::__cpuid;
    // Every x86-64 processor has these leaves or says that it does not.
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return "x86-64".into();
    }
    let mut b = Vec::new();
    for leaf in 0x8000_0002..=0x8000_0004u32 {
        let r = __cpuid(leaf);
        for w in [r.eax, r.ebx, r.ecx, r.edx] {
            b.extend_from_slice(&w.to_le_bytes());
        }
    }
    let t: String = b
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as char)
        .collect();
    let t = t.replace("(R)", "").replace("(TM)", "").replace("CPU ", "");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn graphics(d: &os::DisplayInfo) -> String {
    d.card.map_or("—".into(), |(a, b)| {
        let who = match a {
            0x8086 => "Intel",
            0x10de => "NVIDIA",
            0x1002 => "AMD",
            0x1234 => "QEMU",
            0x1af4 => "virtio",
            _ => "PCI",
        };
        format!("{who} {a:04X}:{b:04X}")
    })
}

/// What About shows of the computer, and what its Copy button copies.
pub(super) fn computer(d: &os::DisplayInfo, l: Lang) -> Vec<(&'static str, String)> {
    let info = os::sysinfo();
    let disk = os::disk_space("/disk").map_or("—".into(), |(t, _)| crate::files::size_text(t));
    alloc::vec![
        (
            tr(l, "Processor", "المعالج"),
            format!("{} · {}", processor(), info.cpus)
        ),
        (
            tr(l, "Memory", "الذاكرة"),
            crate::files::size_text(info.mem_total_kib * 1024)
        ),
        (tr(l, "Graphics card", "بطاقة الرسوم"), graphics(d)),
        (tr(l, "Disk", "القرص"), disk),
        (
            tr(l, "Screen", "الشاشة"),
            d.picture
                .or(d.firmware)
                .map_or("—".into(), |(w, h)| format!("{w} × {h}"))
        ),
        (
            tr(l, "Kernel", "النواة"),
            format!("Sefar Kernel {}", crate::version())
        ),
    ]
}

fn about(f: &mut Flow) {
    let l = f.v.l;
    let v = format!("{} {}", f.t("Version", "الإصدار"), crate::version());
    let go = End::Go(f.t("Update", "التحديث"), f.hit(C_TAB + 17));
    f.hero(Some(Art::Logo), "Sefar OS", &v, &[go]);
    let a = &f.v.prefs.system;
    let ends = alloc::vec![
        End::Press(None, f.t("Save", "حفظ"), f.hit(sys::SAVE_NAME)),
        End::Field(&a.typed[0], 0, 200),
    ];
    let t = f.t("How other computers see it", "كما تراه الحواسيب الأخرى");
    f.rows(
        f.t("Computer name", "اسم الحاسوب"),
        alloc::vec![item(t, ends)],
    );
    if a.wrong == Some(0) {
        f.say(
            f.t(
                "Latin letters, digits and hyphens only, 32 at most.",
                "حروف لاتينية وأرقام وشرطات فقط، 32 على الأكثر.",
            ),
            error_text(),
        );
    }
    f.not_written();
    let mut rows: Vec<Row> = computer(f.v.display, l)
        .into_iter()
        .map(|(t, x)| value(t, x))
        .collect();
    let copy = End::Press(Some(Sign::Copy), f.t("Copy", "انسخها"), f.hit(COPY));
    rows.push(
        item(
            f.t("To report a problem", "للتبليغ عن مشكلة"),
            alloc::vec![copy],
        )
        .sub(f.t(
            "No name, password or address is in it.",
            "ليس فيها اسم ولا كلمة مرور ولا عنوان.",
        )),
    );
    f.rows(f.t("This computer", "هذا الحاسوب"), rows);
    for (name, body) in [
        (
            f.t("The system", "النظام"),
            f.t(
                "An independent operating system, written from scratch in Rust.",
                "نظام تشغيل مستقل بلغة Rust، مكتوب من الصفر.",
            ),
        ),
        (
            f.t("Agents", "الوكلاء"),
            f.t(
                "A window whose icon stands in a saffron ring belongs to an agent, which runs in a sandbox of the kernel. No other window can have that ring.",
                "النافذة التي تحيط بأيقونتها حلقة زعفرانية لوكيل يعمل داخل عزل تفرضه النواة، ولا تظهر هذه الحلقة على أي نافذة أخرى.",
            ),
        ),
    ] {
        let lines = gui::breaks(Style::Body, body, f.p.c.w - 36).len() as i32 + 1;
        let h = FIRST + 6 + lines * 22 + 12;
        let q = panel(f.s, &f.p, f.y, h, name);
        let at = q.at(18, FIRST + 6, q.c.w - 36, 0);
        q.lines(f.s, Style::Body, at, 22, body, palette().soft);
        f.y += h + GAP;
    }
    f.note("Font: Readex Pro (SIL Open Font License)");
}

fn assistant(f: &mut Flow) {
    let v = f.v;
    let l = v.l;
    let on = os::stat(NOAI).is_err();
    let (title, sub) = if on {
        (
            f.t("Ready", "جاهز"),
            f.t(
                "It asks before it changes anything.",
                "يسألك قبل أن يغيّر أي شيء.",
            ),
        )
    } else {
        (
            f.t("Off", "متوقف"),
            f.t("It is out of the system.", "أُخرج من النظام."),
        )
    };
    let turn = End::Switch(on, f.hit(C_AI));
    f.hero(Some(Art::Icon(Icon::Agent)), title, sub, &[turn]);
    f.y = super::assistant(f.s, f.hits, &f.p, f.y, v) + GAP - 6;
    f.links(&[(tr(l, "What it may do", "ما يُسمح له بفعله"), 0)]);
}
