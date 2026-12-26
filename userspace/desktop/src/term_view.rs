// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Drawing a Terminal's cells: the 8x16 console font for ASCII, the
//! desktop's font for other characters, ANSI colours, bold and reverse.
//!
//! A row holding Arabic is drawn as one string in the desktop's font, so its
//! letters join and read right to left (right-aligned when the row starts
//! with Arabic). Such a row is not on the 8-pixel grid: full-screen programs
//! that place the cursor by column are only exact on rows without Arabic.

use crate::term::{Cell, Spot, Term};
use crate::theme::*;
use alloc::string::String;
use gui::{Canvas, Rect, Style};

/// The 16 ANSI colours, tuned to the desktop's dark glass.
const PALETTE: [u32; 16] = [
    gui::rgb(0x20, 0x26, 0x2e), // black
    gui::rgb(0xe2, 0x55, 0x5f), // red
    gui::rgb(0x3c, 0xcf, 0x9f), // green
    gui::rgb(0xf2, 0xa5, 0x41), // yellow
    gui::rgb(0x5b, 0x8d, 0xef), // blue
    gui::rgb(0xc0, 0x7c, 0xe6), // magenta
    gui::rgb(0x4f, 0xc9, 0xd6), // cyan
    gui::rgb(0xc7, 0xd0, 0xd8), // white
    gui::rgb(0x5a, 0x64, 0x70), // bright black
    gui::rgb(0xff, 0x7b, 0x84),
    gui::rgb(0x7d, 0xe8, 0xbf),
    gui::rgb(0xff, 0xc8, 0x6b),
    gui::rgb(0x8f, 0xb3, 0xff),
    gui::rgb(0xdd, 0xa6, 0xff),
    gui::rgb(0x8b, 0xe6, 0xef),
    gui::rgb(0xff, 0xff, 0xff),
];

fn colour(c: u8, default: u32) -> u32 {
    match c {
        0 => default,
        n => PALETTE[(n - 1) as usize & 15],
    }
}

/// Foreground and background (None: the window's own) of `cell`.
fn colours(cell: Cell) -> (u32, Option<u32>) {
    let mut fg = colour(cell.fg, palette().soft);
    if is_light() && cell.bg == 0 && cell.fg != 0 {
        fg = gui::blend(fg, palette().text, 105);
    }
    if cell.bold && cell.fg == 0 {
        fg = palette().text;
    }
    let bg = (cell.bg != 0).then(|| colour(cell.bg, palette().terminal));
    if cell.reverse {
        (bg.unwrap_or(palette().terminal), Some(fg))
    } else {
        (fg, bg)
    }
}

/// Arabic letters (and their presentation forms).
fn arabic(c: char) -> bool {
    matches!(c as u32, 0x600..=0x6FF | 0x750..=0x77F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

/// A row that is drawn as one string: its text, how many of its first
/// characters are left out, and the x of its left edge from the row's.
fn as_text(t: &Term, row: i32) -> Option<(String, usize, i32)> {
    if !(0..t.cols).any(|c| arabic(t.shown(c, row).ch)) {
        return None;
    }
    let text = t.shown_text(row);
    let text = text.trim_end();
    if !gui::is_rtl(text) {
        return Some((text.into(), 0, 0));
    }
    let cut = text.trim_start();
    let skipped = text.len() - cut.len(); // spaces: a byte each
    let x = t.cols * 8 - gui::label_width(Style::Small, cut);
    Some((cut.into(), skipped, x))
}

/// The place under the pointer, `x` and `y` from the first cell's corner.
pub fn spot(t: &Term, x: i32, y: i32) -> Spot {
    // Above the first row is its start, below the last one its end.
    let (row, x) = match y.div_euclid(16) {
        r if r < 0 => (0, 0),
        r if r >= t.rows => (t.rows - 1, t.cols * 8),
        r => (r, x),
    };
    let col = match as_text(t, row) {
        Some((text, skipped, left)) => {
            let at = gui::caret_at(Style::Small, &text, x - left);
            (skipped + text[..at].chars().count()) as i32
        }
        None => (x + 4).div_euclid(8),
    };
    (t.line_no(row), col.clamp(0, t.cols))
}

/// Mark what is selected in row `row`, drawn at (x, y).
fn draw_selected(s: &mut Canvas, t: &Term, row: i32, x: i32, y: i32) {
    let Some((a, b)) = t.selected_cols(t.line_no(row)) else {
        return;
    };
    let col = gui::blend(palette().terminal, accent(), 120);
    let Some((text, skipped, left)) = as_text(t, row) else {
        return s.fill(Rect::new(x + a * 8, y, (b - a) * 8, 16), col);
    };
    let byte = |c: i32| {
        let n = (c as usize).saturating_sub(skipped);
        text.char_indices().nth(n).map_or(text.len(), |(i, _)| i)
    };
    for (sx, w) in gui::spans(Style::Small, &text, byte(a), byte(b)) {
        s.fill(Rect::new(x + left + sx, y, w, 16), col);
    }
}

/// Draw `t` (as scrolled back) with its top-left cell at (x, y).
pub fn draw(s: &mut Canvas, t: &Term, x: i32, y: i32) {
    for row in 0..t.rows {
        let py = y + row * 16;
        let bidi = (0..t.cols).any(|c| arabic(t.shown(c, row).ch));
        draw_selected(s, t, row, x, py);
        for col in 0..t.cols {
            let cell = t.shown(col, row);
            let px = x + col * 8;
            let (fg, bg) = colours(cell);
            if let Some(b) = bg {
                s.fill(Rect::new(px, py, 8, 16), b);
            }
            if bidi || cell.ch == ' ' {
                continue;
            }
            // The font has Latin-1, by its numbers.
            if cell.ch.is_ascii() || ('\u{a1}'..='\u{ff}').contains(&cell.ch) {
                s.glyph(px, py, cell.ch as u8, fg, None);
            } else {
                let mut b = [0u8; 4];
                s.label(Style::Small, px, py + 1, cell.ch.encode_utf8(&mut b), fg);
            }
        }
        if bidi {
            // One colour for the row: that of its first visible character.
            let fg = (0..t.cols)
                .map(|c| t.shown(c, row))
                .find(|c| c.ch != ' ')
                .map_or(palette().soft, |c| colours(c).0);
            let text = t.shown_text(row);
            let text = text.trim_end();
            if gui::is_rtl(text) {
                let text = text.trim_start();
                s.label_right(Style::Small, x + t.cols * 8, py + 1, text, fg);
            } else {
                s.label(Style::Small, x, py + 1, text, fg);
            }
        }
    }
    // The cursor, so that the arrow keys visibly move it: a bar under the
    // cell, on the live screen only, unless the program hid it.
    if t.cursor_on && t.alive && t.view == 0 {
        let (cx, cy) = (t.cx.clamp(0, t.cols - 1), t.cy.clamp(0, t.rows - 1));
        s.fill(
            Rect::new(x + cx * 8, y + cy * 16 + 13, 8, 2),
            palette().text,
        );
    }
}
