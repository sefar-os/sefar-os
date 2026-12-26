// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Wi-Fi in the top bar: an icon showing the signal, and a menu with the
//! networks in range, joining one (its password asked in a small dialog,
//! shown or hidden), scanning again, and leaving.
//!
//! Joining runs `/bin/wifi connect NAME` with the password on its input,
//! so the key is derived (a few seconds) without freezing the desktop and
//! remembered exactly as the terminal command does it; the password itself
//! is never stored, and not kept here once sent.

use crate::page::{Page, focus_ring};
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::{Hit, Panel, TOP_H, Ui};
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use gui::{Canvas, Rect, Sign, Style, blend, look};
use libsefar as os;

/// What the kernel says about Wi-Fi (read once a second).
#[derive(Default, Clone)]
pub struct Info {
    /// A Wi-Fi card is there and running.
    pub card: bool,
    /// The card stopped, or failed to start: why.
    pub broken: String,
    pub state: String,
    pub ssid: String,
    pub signal: i32,
    /// The card's address, to tell whether Wi-Fi is the network in use.
    pub mac: u64,
    pub nets: Vec<Net>,
}

#[derive(Clone)]
pub struct Net {
    pub ssid: String,
    pub signal: i32,
    pub security: String,
}

impl Info {
    pub fn read() -> Info {
        let status = os::wifi_status().unwrap_or_default();
        let field = |k: &str| {
            status
                .lines()
                .find_map(|l| l.strip_prefix(k))
                .unwrap_or("")
                .trim()
        };
        let card = field("card: ");
        if card.is_empty() || card == "none" {
            return Info::default();
        }
        let mac = field("mac: ")
            .split(':')
            .try_fold(0u64, |a, h| {
                u8::from_str_radix(h, 16).map(|b| a << 8 | b as u64)
            })
            .unwrap_or(0);
        let signal = field("access point: ")
            .split_once("signal ")
            .and_then(|(_, s)| s.trim_end_matches(" dBm").parse().ok())
            .unwrap_or(-100);
        let mut nets: Vec<Net> = Vec::new();
        for l in os::wifi_networks().unwrap_or_default().lines() {
            let f: Vec<&str> = l.split('\t').collect();
            if let [ssid, _, _, rssi, sec] = f[..] {
                // One row per name: the strongest access point.
                if ssid.is_empty() || nets.iter().any(|n| n.ssid == ssid) {
                    continue;
                }
                nets.push(Net {
                    ssid: ssid.into(),
                    signal: rssi.parse().unwrap_or(-100),
                    security: sec.into(),
                });
            }
        }
        Info {
            card: !card.starts_with("stopped"),
            broken: if card.starts_with("stopped") || card.starts_with("failed") {
                card.into()
            } else {
                String::new()
            },
            state: field("state: ").into(),
            ssid: field("network: ").into(),
            signal,
            mac,
            nets,
        }
    }

    pub fn connected(&self) -> bool {
        self.state == "connected"
    }

    /// Joining is under way (not idle, not connected).
    pub fn joining(&self) -> bool {
        !self.ssid.is_empty() && !self.connected() && self.state != "idle"
    }
}

/// 1 to 3 arcs for a signal in dBm.
pub fn bars(dbm: i32) -> i32 {
    match dbm {
        d if d >= -60 => 3,
        d if d >= -72 => 2,
        _ => 1,
    }
}

/// The Wi-Fi symbol: a dot and three arcs, `lit` of them bright.
pub fn draw_symbol(s: &mut Canvas, cx: i32, by: i32, lit: i32, on: u32, off: u32) {
    s.disc(cx, by, 2, if lit > 0 { on } else { off }, 255);
    for k in 1..=3 {
        let col = if k <= lit { on } else { off };
        // The upper quarter of a ring centred on the dot.
        s.ring(cx, by, 2 + k * 4, 2, col, 255, |dx, dy| {
            dy > -1 || dx.abs() > -dy
        });
    }
}

/// The password dialog.
pub struct Prompt {
    pub ssid: String,
    pub pw: gui::Field,
    pub show: bool,
    pub note: String,
}

/// `/bin/wifi` joining or leaving: its pid and output.
pub struct Job {
    pub pid: u64,
    pub out: u64,
    pub ssid: String,
}

// Codes for Hit::Wifi.
pub const W_ICON: u32 = 0;
pub const W_SCAN: u32 = 1;
pub const W_LEAVE: u32 = 2;
pub const W_SHOW: u32 = 3;
pub const W_JOIN: u32 = 4;
pub const W_CANCEL: u32 = 5;
pub const W_FIELD: u32 = 6;
pub const W_NET: u32 = 100;

const MENU_W: i32 = 340;

impl Ui {
    /// Called once a second.
    pub fn wifi_refresh(&mut self) {
        self.wifi = Info::read();
        if let Some(j) = &self.wifi_job {
            // Drain its output (nothing reads it otherwise).
            let mut buf = [0u8; 256];
            while os::fd_ready(j.out) {
                match os::read(j.out, &mut buf) {
                    Ok(n) if n > 0 => {}
                    _ => break,
                }
            }
            if !matches!(os::try_wait(j.pid), Ok(None)) {
                let _ = os::close(j.out);
                self.wifi_job = None;
            }
        }
    }

    /// Wi-Fi is the network in use.
    pub fn wifi_in_use(&self) -> bool {
        self.wifi.connected() && self.wifi.mac != 0 && os::netinfo().mac == self.wifi.mac
    }

    /// The top bar icon; returns its width (0: no card).
    pub fn draw_wifi_icon(&mut self, right: i32, mid: i32) -> i32 {
        if !self.wifi.card && self.wifi.broken.is_empty() {
            return 0;
        }
        let r = Rect::new(right - 30, mid - 13, 30, 26);
        if self.hover == Hit::Wifi(W_ICON) || self.panel == Panel::Wifi {
            self.scene.round_rect(r, 8, edge(), 30);
        }
        let dim = blend(palette().bar, edge(), 70);
        let lit = if self.wifi.connected() {
            bars(self.wifi.signal)
        } else {
            0
        };
        let on = if self.wifi.joining() {
            SAFFRON
        } else {
            palette().text
        };
        draw_symbol(&mut self.scene, r.x + 15, r.y + 19, lit, on, dim);
        if !self.wifi.broken.is_empty() {
            self.scene
                .line(r.x + 5, r.y + 4, r.x + 25, r.y + 22, 2, CARMINE);
        }
        self.hit(r, Hit::Wifi(W_ICON));
        34
    }

    /// The menu under the icon.
    pub fn draw_wifi_menu(&mut self) {
        let l = self.lang;
        let nets = self.wifi.nets.clone();
        let rows = nets.len().clamp(1, 8) as i32;
        let h = 150 + rows * 46;
        let r = Rect::new(
            self.scene.w - MENU_W - 12,
            TOP_H + 10 - self.slide(),
            MENU_W,
            h,
        );
        self.glass_panel(r);
        let in_use = self.wifi_in_use();
        let p = Page::new(r, l);
        let (text, soft) = (palette().text, palette().soft);
        let s = &mut self.scene;
        p.start(s, Style::Heading, p.at(22, 16, 150, 28), "Wi-Fi", text);
        // Scan again.
        let t = tr(l, "Search", "بحث");
        let bw = Page::button_width(false, t);
        let sc = p.at(MENU_W - 18 - bw, 14, bw, 32);
        let hov = self.hover == Hit::Wifi(W_SCAN);
        p.button(s, sc, Kind::Ctl, None, t, hov, false);
        let mut hits = vec![(sc, Hit::Wifi(W_SCAN))];
        // The state.
        let w = &self.wifi;
        let state = if !w.broken.is_empty() {
            format!(
                "{}: {}",
                tr(l, "The card stopped", "توقفت البطاقة"),
                w.broken
            )
        } else if w.connected() {
            format!("{} {}", tr(l, "Connected to", "متصل بـ"), w.ssid)
        } else if w.joining() || self.wifi_job.is_some() {
            let name = self
                .wifi_job
                .as_ref()
                .map_or(w.ssid.as_str(), |j| j.ssid.as_str());
            format!("{} {}…", tr(l, "Connecting to", "جارٍ الاتصال بـ"), name)
        } else {
            tr(l, "Not connected", "غير متصل").into()
        };
        let col = if w.connected() {
            success_text()
        } else if w.broken.is_empty() {
            soft
        } else {
            error_text()
        };
        let wide = MENU_W - 44;
        p.start(s, Style::Small, p.at(22, 52, wide, 18), &state, col);
        if w.connected() && !in_use {
            let t = tr(
                l,
                "The cable is in use while plugged in.",
                "الكابل مستخدم ما دام موصولاً.",
            );
            p.start(s, Style::Small, p.at(22, 72, wide, 18), t, palette().muted);
        }
        // The networks.
        panes::hair(s, p.at(18, 94, MENU_W - 36, 1));
        let mut y = 100;
        if nets.is_empty() {
            let t = tr(l, "No networks heard yet.", "لم تُسمع أي شبكة بعد.");
            p.start(s, Style::Body, p.at(22, y, wide, 42), t, soft);
        }
        for (n, net) in nets.iter().take(8).enumerate() {
            let row = p.at(10, y, MENU_W - 20, 42);
            let code = Hit::Wifi(W_NET + n as u32);
            let current = self.wifi.ssid == net.ssid && self.wifi.connected();
            let ink = p.side_row(s, row, 17, current, self.hover == code);
            let q = p.part(row);
            let at = q.at(12, 0, 20, 42);
            let dim = blend(ink, palette().window, 170);
            draw_symbol(s, at.x + 10, at.y + 28, bars(net.signal), ink, dim);
            let inside = row.w - 60;
            q.start(s, Style::Body, q.at(44, 3, inside, 20), &net.ssid, ink);
            let ok = net.security == "WPA2";
            let sub = if current {
                String::from(tr(l, "Connected", "متصل"))
            } else if ok {
                format!("WPA2 · {} dBm", net.signal)
            } else {
                format!("{} · {}", net.security, tr(l, "not supported", "غير مدعوم"))
            };
            let c = match (current, ok) {
                (true, _) => WHITE,
                (_, true) => soft,
                _ => error_text(),
            };
            q.start(s, Style::Small, q.at(44, 22, inside, 17), &sub, c);
            if ok || current {
                hits.push((row, code));
            }
            y += 46;
        }
        // Leave the network.
        if self.wifi.connected() || self.wifi.joining() {
            let b = p.at(16, h - 50, MENU_W - 32, 36);
            let hov = self.hover == Hit::Wifi(W_LEAVE);
            let t = tr(l, "Disconnect and forget", "قطع الاتصال ونسيان الشبكة");
            p.button(s, b, Kind::Stop, None, t, hov, false);
            hits.push((b, Hit::Wifi(W_LEAVE)));
        }
        for (r, h) in hits {
            self.hit(r, h);
        }
    }

    /// The password dialog, over everything.
    pub fn draw_wifi_prompt(&mut self) {
        if self.wifi_prompt.is_none() {
            return;
        }
        let l = self.lang;
        let (w, h) = (self.scene.w, self.scene.h);
        self.scene.shade(Rect::new(0, 0, w, h), INK, 90);
        self.hit(Rect::new(0, 0, w, h), Hit::Nothing);
        let Some(p) = &self.wifi_prompt else { return };
        let card = Rect::new(w / 2 - 220, h / 2 - 142, 440, 284);
        let hover = self.hover;
        let s = &mut self.scene;
        panes::shadow(s, card, 34, look::SHADOW_PANEL);
        panes::draw(s, card, 34, Kind::Menu);
        let q = Page::new(card, l);
        let (text, soft) = (palette().text, palette().soft);
        let at = q.at(30, 26, 28, 28);
        draw_symbol(s, at.x + 14, at.y + 22, 3, text, text);
        let t = tr(l, "Wi-Fi password", "كلمة مرور الويفي");
        q.start(s, Style::Heading, q.at(72, 22, 330, 26), t, text);
        q.start(s, Style::Body, q.at(72, 50, 330, 22), &p.ssid, soft);
        // The field.
        let f = q.at(28, 96, 384, 48);
        panes::draw(s, f, 24, Kind::Pass);
        focus_ring(s, f, 24);
        let i = q.part(f);
        s.sign(Sign::Lock, i.at(17, 14, 20, 20), soft, 255);
        let t = i.at(46, 13, 384 - 46 - 50, 22);
        if p.pw.is_empty() {
            let hint = tr(l, "Password", "كلمة المرور");
            i.start(s, Style::Body, i.at(54, 0, 260, 48), hint, soft);
        }
        s.field(Style::Body, t, &p.pw, p.show, crate::edit::ink(true));
        // Show / hide: an eye, crossed out while shown.
        let eye = i.at(384 - 46, 7, 34, 34);
        if hover == Hit::Wifi(W_SHOW) {
            panes::glow(s, eye, 17);
        }
        s.sign(Sign::Eye, eye.grow(-7), soft, 255);
        if p.show {
            s.line(eye.x + 9, eye.y + 9, eye.x + 25, eye.y + 25, 2, soft);
        }
        let mut hits = vec![
            (f, Hit::Wifi(W_FIELD)),
            (t, Hit::Field(crate::edit::Place::Wifi)),
            (eye, Hit::Wifi(W_SHOW)),
        ];
        let (hint, hc) = if p.note.is_empty() {
            let t = tr(
                l,
                "8 to 63 characters. Only a key made from it is kept.",
                "من 8 إلى 63 حرفاً. يُحفظ مفتاح مشتق منها فقط.",
            );
            (t, soft)
        } else {
            (p.note.as_str(), error_text())
        };
        q.start(s, Style::Small, q.at(36, 154, 368, 20), hint, hc);
        // Buttons.
        let ready = (8..=63).contains(&p.pw.text().chars().count());
        let kind = if ready { Kind::On } else { Kind::Press };
        for (x, code, kind, t, off) in [
            (28, W_CANCEL, Kind::Press, tr(l, "Cancel", "إلغاء"), false),
            (225, W_JOIN, kind, tr(l, "Connect", "اتصال"), !ready),
        ] {
            let b = q.at(x, 212, 187, 46);
            let hit = Hit::Wifi(code);
            q.button(s, b, kind, None, t, hover == hit, off);
            hits.push((b, hit));
        }
        for (r, h) in hits {
            self.hit(r, h);
        }
    }

    /// A click on something Wi-Fi.
    pub fn wifi_click(&mut self, code: u32) -> bool {
        match code {
            W_ICON => self.set_panel(Panel::Wifi),
            W_SCAN => {
                let _ = os::wifi_scan();
            }
            W_LEAVE => {
                self.run_wifi(&["wifi", "disconnect"], None, String::new());
                self.panel = Panel::None;
            }
            W_SHOW => {
                if let Some(p) = &mut self.wifi_prompt {
                    p.show = !p.show;
                }
            }
            W_CANCEL => self.close_prompt(),
            W_JOIN => self.join(),
            W_FIELD => {}
            n if n >= W_NET => {
                let Some(net) = self.wifi.nets.get((n - W_NET) as usize) else {
                    return false;
                };
                if self.wifi.ssid == net.ssid && self.wifi.connected() {
                    return false;
                }
                self.wifi_prompt = Some(Prompt {
                    ssid: net.ssid.clone(),
                    pw: gui::Field::password(),
                    show: false,
                    note: String::new(),
                });
                self.panel = Panel::None;
            }
            _ => return false,
        }
        true
    }

    /// A key while the password dialog is open.
    pub fn wifi_key(&mut self, e: &os::Event, ch: Option<char>) -> bool {
        match e.b {
            os::key::ENTER => self.join(),
            os::key::ESCAPE => self.close_prompt(),
            _ => return self.field_key(crate::edit::Place::Wifi, e, ch),
        }
        true
    }

    fn close_prompt(&mut self) {
        if let Some(mut p) = self.wifi_prompt.take() {
            wipe(&mut p.pw.take());
        }
    }

    fn join(&mut self) {
        let l = self.lang;
        let Some(p) = &mut self.wifi_prompt else {
            return;
        };
        let n = p.pw.text().chars().count();
        if !(8..=63).contains(&n) || p.pw.text().len() > 63 {
            p.note = tr(
                l,
                "A WPA2 password has 8 to 63 characters.",
                "كلمة مرور WPA2 من 8 إلى 63 حرفاً.",
            )
            .into();
            return;
        }
        let mut p = self.wifi_prompt.take().unwrap();
        let ssid = p.ssid.clone();
        let mut line = p.pw.take();
        line.push('\n');
        self.run_wifi(&["wifi", "connect", &ssid], Some(&line), ssid.clone());
        wipe(&mut line);
        self.panel = Panel::Wifi;
        self.panel_at = os::sysinfo().uptime_ms;
    }

    /// Run `/bin/wifi` with `args`, writing `input` to it.
    fn run_wifi(&mut self, args: &[&str], input: Option<&str>, ssid: String) {
        let Ok((in_r, in_w)) = os::pipe() else { return };
        let Ok((out_r, out_w)) = os::pipe() else {
            let _ = os::close(in_r);
            let _ = os::close(in_w);
            return;
        };
        let pid = os::spawn("/bin/wifi", args, in_r, out_w);
        let _ = os::close(in_r);
        let _ = os::close(out_w);
        if let (Ok(_), Some(t)) = (&pid, input) {
            let _ = os::write(in_w, t.as_bytes());
        }
        let _ = os::close(in_w);
        match pid {
            Ok(pid) => {
                if let Some(old) = self.wifi_job.replace(Job {
                    pid,
                    out: out_r,
                    ssid,
                }) {
                    let _ = os::close(old.out);
                }
                os::audit(&format!("wifi: {}", args[1..].join(" ")));
            }
            Err(e) => {
                let _ = os::close(out_r);
                os::eprintln!("desktop: /bin/wifi: {}", e);
            }
        }
    }
}

/// Overwrite a password's bytes before it is dropped.
fn wipe(s: &mut String) {
    // SAFETY: zero bytes are valid UTF-8.
    unsafe { s.as_bytes_mut().fill(0) };
    s.clear();
}
