//! @TITLE@: an app for Sefar OS, built with `ssdk build`.
#![no_std]
#![no_main]

extern crate alloc;

use sefar_sdk::{Align, App, Rect, Style, Ui};

struct Main {
    clicks: u32,
}

impl App for Main {
    /// Draw the inside of the window. Called again after every click, key
    /// and change of size; `ui.button` is true when its button was clicked.
    fn draw(&mut self, ui: &mut Ui) {
        ui.clear();
        let w = ui.width() - 40;
        let text = if ui.arabic() {
            alloc::format!("النقرات: {}", self.clicks)
        } else {
            alloc::format!("Clicks: {}", self.clicks)
        };
        ui.text(Rect::new(20, 16, w, 36), &text, Style::Title, Align::Start);
        let label = ui.tr("Click me", "انقر هنا");
        if ui.accent_button(Rect::new(20, 70, 140, 44), label) {
            self.clicks += 1;
        }
    }
}

// The size of the inside of the window; its id and title come from sefar.toml.
sefar_sdk::main!((360, 134), Main { clicks: 0 });
