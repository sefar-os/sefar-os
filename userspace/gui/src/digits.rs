// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Numbers and the signs of sums, at any size: digits, `.`, `,`, `%`, `C`,
//! `±`, `+`, `−`, `×`, `÷`, `=`, `-`, `e` and the space. They are kept once, large
//! (`fonts/digits.font`, made by `scripts/make-digits-font.py`), and
//! averaged down as they are drawn. The text styles have fixed sizes; this
//! is for numbers that grow with their window. A program that does not call
//! it does not carry the file.

use super::{Canvas, Rect};

static DATA: &[u8] = include_bytes!("../fonts/digits.font");

#[derive(Clone, Copy)]
struct Glyph {
    adv4: i32,
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    off: usize,
}

/// The size the file was drawn at, and the height of its digits.
fn px() -> i32 {
    DATA[4] as i32
}

fn find(c: char) -> Option<Glyph> {
    DATA[8..]
        .as_chunks::<14>()
        .0
        .iter()
        .take(DATA[6] as usize)
        .find(|e| e[..4] == (c as u32).to_le_bytes())
        .map(|e| Glyph {
            adv4: u16::from_le_bytes([e[4], e[5]]) as i32,
            left: e[6] as i8 as i32,
            top: e[7] as i8 as i32,
            w: e[8] as i32,
            h: e[9] as i32,
            off: u32::from_le_bytes([e[10], e[11], e[12], e[13]]) as usize,
        })
}

/// How far a glyph moves the pen at `size`, in 1/256 pixel.
fn advance(g: &Glyph, size: i32) -> i32 {
    g.adv4 * 64 * size / px()
}

/// The height of a digit at `size` (the font size in pixels).
pub fn digits_height(size: i32) -> i32 {
    (DATA[5] as i32 * size + px() / 2) / px()
}

/// The width of `s` at `size`; other characters are left out.
pub fn digits_width(size: i32, s: &str) -> i32 {
    let w: i32 = s.chars().filter_map(find).map(|g| advance(&g, size)).sum();
    (w + 255) / 256
}

impl Canvas {
    /// Draw `s` at `size`, its digits' feet on `base`, from `x`. Returns
    /// the x after it.
    pub fn digits(&mut self, size: i32, x: i32, base: i32, s: &str, color: u32) -> i32 {
        let mut pen = x * 256;
        for g in s.chars().filter_map(find) {
            self.scaled(&g, size, pen, base, color);
            pen += advance(&g, size);
        }
        (pen + 255) / 256
    }

    /// Draw `s` at `size` in the middle of `r`, by its digits' height.
    pub fn digits_center(&mut self, size: i32, r: Rect, s: &str, color: u32) {
        let x = r.x + (r.w - digits_width(size, s)) / 2;
        let base = r.y + (r.h + digits_height(size)) / 2;
        self.digits(size, x, base, s, color);
    }

    /// One glyph, `pen` in 1/256 pixel: each pixel is the average of the
    /// part of the large glyph that it covers.
    fn scaled(&mut self, g: &Glyph, size: i32, pen: i32, base: i32, color: u32) {
        if g.w == 0 || size <= 0 {
            return;
        }
        let k = |v: i32| v * 256 * size / px();
        // The glyph's box on the canvas, in 1/256 pixel.
        let (x0, y0) = (pen + k(g.left), base * 256 - k(g.top));
        let (x1, y1) = (x0 + k(g.w), y0 + k(g.h));
        // One pixel's side in the large glyph, in 1/256 of its pixels.
        let step = 256 * px() / size;
        let area = step as i64 * step as i64;
        for y in y0.div_euclid(256)..=y1.div_euclid(256) {
            for x in x0.div_euclid(256)..=x1.div_euclid(256) {
                if !self.clip.contains(x, y) {
                    continue;
                }
                let sx = (x * 256 - x0) * px() / size;
                let sy = (y * 256 - y0) * px() / size;
                let mut sum = 0i64;
                for v in (sy >> 8).max(0)..=((sy + step) >> 8).min(g.h - 1) {
                    let ch = (sy + step).min((v + 1) * 256) - sy.max(v * 256);
                    for u in (sx >> 8).max(0)..=((sx + step) >> 8).min(g.w - 1) {
                        let cw = (sx + step).min((u + 1) * 256) - sx.max(u * 256);
                        let a = DATA[g.off + (v * g.w + u) as usize] as i64;
                        sum += a * cw as i64 * ch as i64;
                    }
                }
                self.mix(x, y, color, (sum / area).min(255) as u32);
            }
        }
    }
}
