// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! One button, and a notice at the corner of the screen when it is pressed.
#![no_std]
#![no_main]

use sefar_sdk::{App, Rect, Ui};

struct Tell;

impl App for Tell {
    fn draw(&mut self, ui: &mut Ui) {
        ui.clear();
        let (w, h) = (ui.width(), ui.height());
        let label = ui.tr("Tell me", "أخبرني");
        if ui.accent_button(Rect::new(w / 2 - 80, h / 2 - 22, 160, 44), label) {
            let text = ui.tr("Your tea is ready.", "الشاي جاهز.");
            ui.notify(text);
        }
    }
}

sefar_sdk::main!((320, 180), Tell);
