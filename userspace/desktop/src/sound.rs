// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sound on the desktop (docs/audio-plan.md, audio 2): the speaker icon in
//! the top bar, its panel (the master volume, mute, and each program
//! playing with its own volume), and Settings > Sound.
//!
//! Everything here talks to the sound service, audio.sr, through its
//! control connection (libsefar::audio::Control); the service does the
//! mixing. Sliders take a click at the place wanted (no dragging yet).

use crate::page::{self, Page};
use crate::panes::{self, Kind};
use crate::settings::{GAP, label, panel, row, tall};
use crate::theme::*;
use crate::{Hit, Panel, TOP_H, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Sign, Style, blend, fit};
use libsefar as os;
use libsefar::audio::Control;

pub const S_ICON: u32 = 1;
pub const S_MASTER: u32 = 2;
pub const S_MUTE: u32 = 3;
pub const S_SETTINGS: u32 = 4;
pub const S_TEST: u32 = 5;
/// The master slider in Settings > Sound.
pub const S_MASTER2: u32 = 6;
const S_AUTO: u32 = 7;
const S_HDMI: u32 = 9;
/// A program's slider: S_STREAM + its place in the list.
pub const S_STREAM: u32 = 100;

const MENU_W: i32 = 340;

/// What the sound service says (read once a second).
#[derive(Default)]
pub struct Sound {
    ctl: Option<Control>,
    routing: u64,
    route_error: bool,
    /// The service answers.
    pub up: bool,
    pub master: u8,
    pub muted: bool,
    /// (id, volume, name) of each program playing.
    pub streams: Vec<(u32, u8, String)>,
    /// /proc/sefar-audio: the card, the codec, the stream.
    pub card: Vec<String>,
    /// The program the microphone is on for, as the kernel tells it.
    pub recording: Option<String>,
    /// Where each slider was drawn, for the next click on it, and whether
    /// it fills from the right.
    tracks: Vec<(u32, Rect)>,
    rtl: bool,
}

impl Sound {
    fn route(&mut self, mode: u64) {
        match os::audio_output(mode) {
            Ok(state) => {
                self.routing = state;
                self.route_error = false;
            }
            Err(_) => self.route_error = true,
        }
    }
    pub fn refresh(&mut self) {
        self.card = os::users::read_file("/proc/sefar-audio")
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect();
        self.recording = self.card.iter().find_map(|l| {
            let who = l.strip_prefix("microphone: recording for ")?;
            Some(String::from(who.split(" (pid").next()?))
        });
        if self.ctl.is_none() {
            self.ctl = Control::open().ok();
        }
        match self.ctl.as_mut().map(|c| c.list()) {
            Some(Ok(m)) => {
                self.up = true;
                self.master = m.master;
                self.muted = m.muted;
                self.streams = m.streams;
            }
            _ => {
                self.ctl = None;
                self.up = false;
                self.streams.clear();
            }
        }
    }

    /// Send a command, then read the state again.
    fn ask(&mut self, cmd: &str) {
        if let Some(c) = self.ctl.as_mut()
            && c.ask(cmd).is_err()
        {
            self.ctl = None;
        }
        self.refresh();
    }

    /// A sound card the kernel drives (with or without the service).
    pub fn card_found(&self) -> bool {
        self.card.iter().any(|l| l.contains("output: codec"))
    }
}

/// The value a click at x on slider `r` asks for.
fn value_at(r: Rect, x: i32, rtl: bool) -> u8 {
    let from = if rtl { r.x + r.w - x } else { x - r.x };
    (from.clamp(0, r.w) * 100 / r.w.max(1)) as u8
}

/// A speaker, 20 pixels wide; crossed out when nothing is to be heard.
pub(crate) fn speaker(s: &mut Canvas, x: i32, y: i32, level: u8, muted: bool, col: u32) {
    s.sign(Sign::Volume, Rect::new(x + 1, y + 2, 20, 20), col, 255);
    if muted || level == 0 {
        s.line(x + 3, y + 4, x + 19, y + 20, 2, CARMINE);
    }
}

/// The speaker, a slider beside it and its value, `h` high in `q`. Gives
/// where the slider is.
fn volume(s: &mut Canvas, q: &Page, code: u32, snd: &mut Sound, l: Lang) -> Rect {
    let c = q.c;
    let at = q.at(0, (c.h - 24) / 2, 22, 24);
    speaker(s, at.x, at.y, snd.master, snd.muted, palette().text);
    let t = q.at(38, (c.h - 26) / 2, c.w - 38 - 72, 26);
    let on = !snd.muted && snd.up;
    page::slider(s, q, t, snd.master as u32 * 10, on);
    let pct = if snd.muted {
        String::from(tr(l, "Muted", "مكتوم"))
    } else {
        format!("{}%", snd.master)
    };
    q.end(
        s,
        Style::Body,
        q.at(c.w - 66, 0, 66, c.h),
        &pct,
        palette().soft,
    );
    snd.rtl = q.rtl;
    snd.tracks.retain(|(c, _)| *c != code);
    snd.tracks.push((code, t));
    t
}

/// Where a click counts for the slider at `t`.
fn around(t: Rect) -> Rect {
    Rect::new(t.x - 8, t.y - 4, t.w + 16, t.h + 8)
}

impl Ui {
    /// Once a second.
    pub fn sound_refresh(&mut self) {
        self.sound.route(6);
        self.sound.refresh();
    }

    /// The top bar icon; returns its width (0: no sound card).
    pub fn draw_sound_icon(&mut self, right: i32, mid: i32) -> i32 {
        if !self.sound.card_found() {
            return 0;
        }
        let r = Rect::new(right - 30, mid - 13, 30, 26);
        if self.hover == Hit::Sound(S_ICON) || self.panel == Panel::Sound {
            self.scene.round_rect(r, 8, edge(), 30);
        }
        let col = if self.sound.up {
            palette().text
        } else {
            blend(palette().bar, edge(), 70)
        };
        let (m, muted) = (self.sound.master, self.sound.muted);
        speaker(&mut self.scene, r.x + 4, r.y + 1, m, muted, col);
        self.hit(r, Hit::Sound(S_ICON));
        34
    }

    /// The sign that a program listens to the microphone: a red lozenge with
    /// a microphone and the program's name, from the kernel's own account.
    /// Returns its width (0: the microphone is off).
    pub fn draw_mic_sign(&mut self, right: i32, mid: i32) -> i32 {
        let Some(who) = &self.sound.recording else {
            return 0;
        };
        let who = if who == "sefar-browser" {
            String::from("Sefar Browser")
        } else {
            who.clone()
        };
        let text = fit(Style::Small, &who, 150);
        let w = gui::label_width(Style::Small, &text) + 36;
        let r = Rect::new(right - w, mid - 12, w, 24);
        let s = &mut self.scene;
        s.round_rect(r, 12, CARMINE, 255);
        s.round_rect(Rect::new(r.x + 12, mid - 8, 6, 10), 3, WHITE, 255);
        s.line(r.x + 9, mid - 1, r.x + 11, mid + 3, 1, WHITE);
        s.line(r.x + 11, mid + 3, r.x + 19, mid + 3, 1, WHITE);
        s.line(r.x + 21, mid - 1, r.x + 19, mid + 3, 1, WHITE);
        s.line(r.x + 15, mid + 3, r.x + 15, mid + 7, 1, WHITE);
        s.label(Style::Small, r.x + 26, mid - 8, &text, WHITE);
        w + 8
    }

    /// The panel under the icon.
    pub fn draw_sound_menu(&mut self) {
        let l = self.lang;
        let rows = self.sound.streams.len().clamp(1, 6) as i32;
        let h = 188 + rows * 44;
        let r = Rect::new(
            self.scene.w - MENU_W - 12,
            TOP_H + 10 - self.slide(),
            MENU_W,
            h,
        );
        self.glass_panel(r);
        let hover = self.hover;
        let snd = &mut self.sound;
        snd.tracks.clear();
        let s = &mut self.scene;
        let p = Page::new(r, l);
        let (text, soft) = (palette().text, palette().soft);
        let wide = r.w - 44;
        let mut hits = Vec::new();
        let t = tr(l, "Sound", "الصوت");
        p.start(s, Style::Heading, p.at(22, 16, wide, 28), t, text);
        if !snd.up {
            let t = tr(l, "The sound service is not running.", "خدمة الصوت لا تعمل.");
            p.start(s, Style::Small, p.at(22, 44, wide, 18), t, error_text());
        }
        // The master volume.
        let t = volume(s, &p.part(p.at(22, 62, wide, 40)), S_MASTER, snd, l);
        hits.push((around(t), Hit::Sound(S_MASTER)));
        // Mute, and Settings > Sound.
        let mute = if snd.muted {
            tr(l, "Unmute", "إلغاء الكتم")
        } else {
            tr(l, "Mute", "كتم")
        };
        let half = (r.w - 32 - 10) / 2;
        for (code, name, x) in [
            (S_MUTE, mute, 16),
            (
                S_SETTINGS,
                tr(l, "Sound settings", "إعدادات الصوت"),
                26 + half,
            ),
        ] {
            let b = p.at(x, 112, half, 36);
            let hit = Hit::Sound(code);
            p.button(s, b, Kind::Press, None, name, hover == hit, false);
            hits.push((b, hit));
        }
        // Each program playing, with its own volume.
        panes::hair(s, p.at(18, 160, r.w - 36, 1));
        let t = tr(l, "Playing now", "يُشغَّل الآن");
        p.start(s, Style::Small, p.at(22, 164, wide, 18), t, soft);
        let mut y = 180;
        if snd.streams.is_empty() {
            let t = tr(l, "Nothing is playing.", "لا شيء يُشغَّل.");
            p.start(s, Style::Body, p.at(22, y, wide, 40), t, soft);
        }
        for (n, (_, vol, name)) in snd.streams.iter().take(6).enumerate() {
            p.start(s, Style::Body, p.at(22, y, 100, 44), name, text);
            let t = p.at(136, y + 9, r.w - 136 - 72, 26);
            page::slider(s, &p, t, *vol as u32 * 10, true);
            let at = p.at(r.w - 66, y, 44, 44);
            p.end(s, Style::Small, at, &format!("{vol}%"), soft);
            let code = S_STREAM + n as u32;
            snd.tracks.push((code, t));
            hits.push((around(t), Hit::Sound(code)));
            y += 44;
        }
        for (r, h) in hits {
            self.hit(r, h);
        }
    }

    /// A click on something about sound (the panel or Settings > Sound).
    pub fn sound_click(&mut self, code: u32) -> bool {
        let x = self.mx;
        let at = |snd: &crate::sound::Sound, c: u32| {
            snd.tracks
                .iter()
                .find(|(k, _)| *k == c)
                .map(|(_, r)| value_at(*r, x, snd.rtl))
        };
        match code {
            S_ICON => {
                self.sound.refresh();
                self.set_panel(Panel::Sound);
            }
            S_MASTER | S_MASTER2 => {
                if let Some(v) = at(&self.sound, code) {
                    self.sound.ask(&format!("master {v}"));
                    if self.sound.muted {
                        self.sound.ask("mute 0");
                    }
                }
            }
            S_MUTE => {
                let cmd = if self.sound.muted { "mute 0" } else { "mute 1" };
                self.sound.ask(cmd);
            }
            S_SETTINGS => {
                self.set_panel(Panel::None);
                if let Some(i) = self.open(crate::A_SETTINGS)
                    && let crate::apps::App::Settings { tab, .. } = &mut self.wins[i].app
                {
                    *tab = crate::apps::TAB_SOUND;
                }
            }
            S_AUTO..=S_HDMI => {
                self.sound.route((code - S_AUTO + 3) as u64);
                self.sound.refresh();
            }
            S_TEST => {
                if let Ok(pid) = os::spawn(
                    "/bin/play",
                    &["play", "--tone", "440", "600", "Test sound"],
                    os::INHERIT,
                    os::INHERIT,
                ) {
                    self.zombies.push(pid);
                }
            }
            n if n >= S_STREAM => {
                let Some(&(id, _, _)) = self.sound.streams.get((n - S_STREAM) as usize) else {
                    return false;
                };
                if let Some(v) = at(&self.sound, code) {
                    self.sound.ask(&format!("volume {id} {v}"));
                }
            }
            _ => return false,
        }
        true
    }
}

/// How tall `draw_settings` is.
pub const TALL: i32 = tall(2) + GAP + 30 + tall(2) + GAP + tall(1);

/// Settings > Sound, from `y` in the page.
pub fn draw_settings(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    p: &Page,
    y: i32,
    snd: &mut Sound,
    hover: Hit,
) {
    let (l, mut y) = (p.l, y);
    let (text, soft) = (palette().text, palette().soft);
    let output = p.tr("Audio output", "مخرج الصوت");
    if !snd.card_found() {
        let q = panel(s, p, y, tall(1), output);
        let r = row(s, &q, 0);
        let t = p.tr(
            "No supported audio device detected.",
            "لم يُعثر على كرت صوت يستطيع النظام تشغيله.",
        );
        label(s, &r, t);
        return;
    }
    let q = panel(s, p, y, tall(2), p.tr("Volume", "مستوى الصوت"));
    let r = row(s, &q, 0);
    let t = volume(s, &r, S_MASTER2, snd, l);
    hits.push((around(t), Hit::Sound(S_MASTER2)));
    let r = row(s, &q, 1);
    let mute = if snd.muted {
        p.tr("Unmute", "إلغاء الكتم")
    } else {
        p.tr("Mute", "كتم")
    };
    for (x, code, name) in [
        (0, S_MUTE, mute),
        (150, S_TEST, p.tr("Test sound", "جرّب الصوت")),
    ] {
        let b = r.at(x, 4, 140, 34);
        let hit = Hit::Sound(code);
        r.button(s, b, Kind::Ctl, None, name, hover == hit, false);
        hits.push((b, hit));
    }
    y += tall(2) + GAP;
    if !snd.up {
        let t = p.tr(
            "The sound service is not running: init starts it again by itself.",
            "خدمة الصوت لا تعمل: يعيد init تشغيلها وحده.",
        );
        p.start(
            s,
            Style::Small,
            p.at(16, y, p.c.w - 32, 18),
            t,
            error_text(),
        );
        y += 30;
    }
    let active = snd.routing & 8 != 0;
    let mode = snd.routing & 7;
    let status = if snd.route_error {
        p.tr("Switch failed", "تعذّر التبديل")
    } else if active && mode == 7 {
        p.tr("Speakers + HDMI", "السماعات وHDMI")
    } else if active {
        "HDMI"
    } else if mode == 5 {
        p.tr("HDMI unavailable · Speakers", "HDMI غير متاح · السماعات")
    } else {
        p.tr("Speakers", "السماعات")
    };
    let q = panel(s, p, y, tall(2), output);
    let r = row(s, &q, 0);
    label(s, &r, p.tr("Now", "الآن"));
    let at = r.at(120, 0, r.c.w - 120, r.c.h);
    r.end(s, Style::Body, at, status, text);
    let r = row(s, &q, 1);
    let width = (r.c.w - 20) / 3;
    for (i, name) in [p.tr("Auto", "تلقائي"), p.tr("Speakers", "السماعات"), "HDMI"]
        .into_iter()
        .enumerate()
    {
        let code = S_AUTO + i as u32;
        let b = r.at(i as i32 * (width + 10), 4, width, 34);
        let disabled = code == S_HDMI && snd.routing & 16 == 0;
        let selected = mode == 3 + i as u64 || (mode == 7 && code == S_HDMI);
        let kind = if selected { Kind::On } else { Kind::Ctl };
        let hit = Hit::Sound(code);
        r.button(s, b, kind, None, name, hover == hit, disabled);
        if !disabled {
            hits.push((b, hit));
        }
    }
    y += tall(2) + GAP;
    // Keep detailed codec and DMA diagnostics in /proc/sefar-audio.
    let device = snd
        .card
        .first()
        .and_then(|v| v.strip_prefix("controller "))
        .and_then(|v| v.split(',').next())
        .unwrap_or("HDA");
    let detail = if snd.routing & 16 != 0 {
        p.tr("HDMI supported", "يدعم HDMI")
    } else {
        p.tr("Local audio only", "الصوت المحلي فقط")
    };
    let q = panel(s, p, y, tall(1), p.tr("Sound card", "بطاقة الصوت"));
    let r = row(s, &q, 0);
    r.start(s, Style::Body, r.at(0, 0, r.c.w / 2, r.c.h), device, soft);
    r.end(
        s,
        Style::Body,
        r.at(r.c.w / 2, 0, r.c.w - r.c.w / 2, r.c.h),
        detail,
        text,
    );
}
