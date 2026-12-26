// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The desktop's look, so programs fit in: the colours of the one look
//! file the desktop draws with too (`gui::look`), the accent colour and the
//! language the person chose in Settings.

use gui::look::{self, Settings};
use libsefar as os;

/// Colours (0x00RRGGBB) and settings for drawing a window.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// The window's background.
    pub bg: u32,
    /// Buttons and fields.
    pub raised: u32,
    /// A side bar.
    pub side: u32,
    /// Cards, and keys that stand on the window.
    pub card: u32,
    /// The selected row, or the one under the mouse.
    pub selected: u32,
    /// Text fields.
    pub field: u32,
    /// Behind a picture.
    pub deep: u32,
    /// Thin lines and edges: drawn over what is there at `edge_alpha`.
    pub edge: u32,
    pub edge_alpha: u32,
    /// Text.
    pub text: u32,
    /// Secondary text.
    pub soft: u32,
    /// Hints and disabled things.
    pub muted: u32,
    /// The main action (a "=" or "Save" button).
    pub accent: u32,
    /// Text on `accent`.
    pub on_accent: u32,
    /// Something going wrong.
    pub danger: u32,
    /// Corner radius of buttons.
    pub radius: i32,
    /// The person chose Arabic for the desktop.
    pub arabic: bool,
}

impl Theme {
    pub(crate) fn set_appearance(&mut self, light: bool, accent: u32) {
        let p = if light { &look::LIGHT } else { &look::DARK };
        self.surfaces(p, light);
        self.text = p.text;
        self.soft = p.soft;
        self.muted = p.muted;
        self.accent = accent;
        self.danger = if light { 0xac3045 } else { look::DANGER };
    }

    fn surfaces(&mut self, p: &look::Palette, light: bool) {
        self.bg = p.window;
        self.raised = p.raised;
        self.side = p.sidebar;
        self.card = p.card;
        self.selected = p.selected;
        self.field = p.field;
        self.deep = p.deep;
        (self.edge, self.edge_alpha) = if light { (p.text, 30) } else { (0xff_ffff, 24) };
    }

    /// Initial colours and language before the first display event.
    pub fn desktop() -> Theme {
        let cfg = Settings::parse(&os::users::read_file(look::FILE).unwrap_or_default());
        let p = cfg.look.palette();
        let mut t = Theme {
            bg: p.window,
            raised: p.raised,
            side: p.sidebar,
            card: p.card,
            selected: p.selected,
            field: p.field,
            deep: p.deep,
            edge: 0,
            edge_alpha: 0,
            text: p.text,
            soft: p.soft,
            muted: p.muted,
            accent: cfg.look.accent.color(),
            on_accent: look::ON_ACCENT,
            danger: look::DANGER,
            radius: look::BUTTON_RADIUS,
            arabic: cfg.arabic,
        };
        t.surfaces(p, *p == look::LIGHT);
        t
    }
}
