// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The SDK's first program: a window with a counter, a button and the
//! text typed into it. The kernel tests click it and type in it (through
//! `wltest sdk`); what it did is printed, for them to check.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use sefar_sdk::libsefar::println;
use sefar_sdk::{Align, App, Key, Rect, Style, Ui};

/// Where the button is (the tests click its middle).
pub const BUTTON: Rect = Rect::new(20, 120, 140, 44);

struct Demo {
    clicks: u32,
    typed: String,
}

impl App for Demo {
    fn draw(&mut self, ui: &mut Ui) {
        for k in ui.keys() {
            match k {
                Key::Char(c) => self.typed.push(c),
                Key::Backspace => {
                    self.typed.pop();
                }
                Key::Enter => println!("sdkdemo: typed {}", self.typed),
                _ => {}
            }
        }
        ui.clear();
        let w = ui.width() - 40;
        let count = if ui.arabic() {
            format!("النقرات: {}", self.clicks)
        } else {
            format!("Clicks: {}", self.clicks)
        };
        ui.text(Rect::new(20, 16, w, 36), &count, Style::Title, Align::Start);
        let hint = ui.tr("Type something:", "اكتب شيئًا:");
        let muted = ui.theme().muted;
        ui.text_color(
            Rect::new(20, 56, w, 20),
            hint,
            Style::Small,
            Align::Start,
            muted,
        );
        ui.text(
            Rect::new(20, 78, w, 24),
            &self.typed,
            Style::Body,
            Align::Start,
        );
        if ui.accent_button(BUTTON, "+1") {
            self.clicks += 1;
            println!("sdkdemo: clicks {}", self.clicks);
        }
    }

    fn close(&mut self) -> bool {
        println!(
            "sdkdemo: closed after {} click(s), typed \"{}\"",
            self.clicks, self.typed
        );
        true
    }
}

sefar_sdk::main!(
    "SDK demo",
    "org.sefar.sdkdemo",
    (360, 184),
    Demo {
        clicks: 0,
        typed: String::new(),
    }
);
