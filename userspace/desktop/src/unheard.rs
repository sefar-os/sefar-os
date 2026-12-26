// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A computer whose keyboard and pointer do not reach the system: without a
//! PS/2 controller (Apple's have none) everything hangs on USB, and there is
//! no way to ask what went wrong. When nothing was typed or moved for a
//! while after the start, what was found on USB is shown by itself, to be
//! photographed; the first key or movement takes it away for good.

use crate::Ui;
use crate::panes::{self, Kind};
use crate::theme::*;
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Rect, Style, look};
use libsefar::{self as os, EV_KEY, EV_MOUSE, Event};

/// So long nothing at all is heard.
const AFTER_MS: u64 = 25_000;
/// The last lines are kept: a port that fails says so again.
const LINES: usize = 18;
const LINE_H: i32 = 18;

#[derive(Default)]
pub enum Unheard {
    #[default]
    Waiting,
    Shown(Vec<String>),
    /// It is heard, or has a PS/2 controller.
    Over,
}

/// What the kernel's log says about USB, if there is nothing but USB.
fn usb_lines(log: &str) -> Option<Vec<String>> {
    log.contains("[ps2] no controller").then(|| {
        let all: Vec<&str> = log.lines().filter(|l| l.contains("[usb]")).collect();
        let last = &all[all.len().saturating_sub(LINES)..];
        last.iter().map(|l| l.chars().take(96).collect()).collect()
    })
}

impl Ui {
    /// Look at the events that came. True: the note goes away.
    pub fn heard(&mut self, events: &[Event]) -> bool {
        let by_hand = |e: &Event| e.kind == EV_KEY || e.kind == EV_MOUSE;
        if matches!(self.unheard, Unheard::Over) || !events.iter().any(by_hand) {
            return false;
        }
        matches!(
            core::mem::replace(&mut self.unheard, Unheard::Over),
            Unheard::Shown(_)
        )
    }

    /// Once a second. True: the note is new.
    pub fn unheard_tick(&mut self, since_start: u64) -> bool {
        if !matches!(self.unheard, Unheard::Waiting) || since_start < AFTER_MS {
            return false;
        }
        let log = os::users::read_file("/proc/kmsg").unwrap_or_default();
        let lines = usb_lines(&log);
        let new = lines.is_some();
        if new {
            os::println!("[desktop] nothing typed or moved: showing what is on USB");
        }
        self.unheard = lines.map_or(Unheard::Over, Unheard::Shown);
        new
    }

    pub fn draw_unheard(&mut self) {
        let Unheard::Shown(lines) = &self.unheard else {
            return;
        };
        let s = &mut self.scene;
        let (w, h) = (760.min(s.w - 16), 64 + LINE_H * lines.len() as i32);
        let b = Rect::new((s.w - w) / 2, (s.h - h - 16).max(8), w, h);
        panes::shadow(s, b, 18, look::SHADOW_MENU);
        panes::draw(s, b, 18, Kind::Menu);
        let title = tr(
            self.lang,
            "No keyboard or mouse heard yet. Found on USB:",
            "لم تصل أي حركة من لوحة المفاتيح أو الفأرة. الموجود على USB:",
        );
        s.label(Style::Strong, b.x + 20, b.y + 16, title, palette().text);
        for (i, l) in lines.iter().enumerate() {
            let y = b.y + 46 + LINE_H * i as i32;
            s.label(Style::Small, b.x + 20, y, l, palette().text);
        }
    }
}
