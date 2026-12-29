// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The line icons of buttons and menus (Open, Undo, Copy...), drawn in any
//! size and colour from the strokes of the approved design.

use super::{Canvas, Rect, isqrt};
use alloc::vec;

mod data {
    include!("signs_data.rs");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Bin,
    X,
    Minus,
    Plus,
    Back2,
    Grow,
    Screen,
    Window,
    Area,
    Clock,
    Pointer,
    Prev,
    Next,
    Fit,
    Turn,
    Info,
    Open,
    Save,
    Undo,
    Redo,
    Find,
    More,
    Back,
    Cut,
    Copy,
    Paste,
    All,
    Ok,
    // The glass desktop's.
    Close,
    Min,
    Unmax,
    LogOut,
    Console,
    Warn,
    Chevron,
    Max,
    Left,
    Right,
    Restart,
    Home,
    Desk,
    Doc,
    Down,
    Music,
    Picture,
    Film,
    Drive,
    Usb,
    Sort,
    Grid,
    List,
    Power,
    Lock,
    Eye,
    Go,
    Sun,
    Wifi,
    Volume,
    Net,
    Folder,
    Bell,
    Box,
    Seal,
    Eject,
    Globe,
    // The spreadsheet's: where text sits, joined cells, lines round them.
    Start,
    Middle,
    End,
    Merge,
    Wrap,
    Borders,
    Fill,
    Sum,
    Chart,
    Filter,
    ToDown,
    ToUp,
}

/// Parts of a pixel the shapes are worked out in.
const SUB: i32 = 16;

impl Canvas {
    /// Draw `s` as large as fits in the middle of `r`, at `alpha`.
    pub fn sign(&mut self, s: Sign, r: Rect, color: u32, alpha: u32) {
        let _icons = crate::timing::within(crate::timing::Part::Icons);
        let size = r.w.min(r.h).clamp(0, 128);
        if size == 0 {
            return;
        }
        let (left, top) = (r.x + (r.w - size) / 2, r.y + (r.h - size) / 2);
        let (width, lines) = data::strokes(s);
        let scale = |v: i32| v * size * SUB / 240;
        let half = (scale(width) / 2).max(SUB / 2);
        // How much of each pixel is covered: strokes that cross count once.
        let mut cover = vec![0u8; (size * size) as usize];
        for line in lines {
            for seg in line.windows(2) {
                let p = |i: usize| (scale(seg[i].0.into()), scale(seg[i].1.into()));
                let ((x0, y0), (x1, y1)) = (p(0), p(1));
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len2 = (dx * dx + dy * dy).max(1);
                let reach = half + SUB;
                let from = |a: i32, b: i32| ((a.min(b) - reach) / SUB).clamp(0, size);
                let to = |a: i32, b: i32| ((a.max(b) + reach) / SUB + 1).clamp(0, size);
                for y in from(y0, y1)..to(y0, y1) {
                    for x in from(x0, x1)..to(x0, x1) {
                        let (px, py) = (x * SUB + SUB / 2 - x0, y * SUB + SUB / 2 - y0);
                        let t = (px * dx + py * dy).clamp(0, len2);
                        let off = |p: i32, d: i32| {
                            // In 1/4 of a part, so the edge is smooth.
                            p * 4 - (i64::from(d) * 4 * i64::from(t) / i64::from(len2)) as i32
                        };
                        let (qx, qy) = (off(px, dx), off(py, dy));
                        let d = isqrt((qx * qx + qy * qy) as u32) as i32;
                        let a = ((half * 4 + SUB * 2 - d) * 255 / (SUB * 4)).clamp(0, 255) as u8;
                        let c = &mut cover[(y * size + x) as usize];
                        *c = a.max(*c);
                    }
                }
            }
        }
        for y in 0..size {
            for x in 0..size {
                let a = cover[(y * size + x) as usize] as u32 * alpha / 255;
                self.mix(left + x, top + y, color, a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_stays_in_its_place() {
        let mut c = Canvas::new(40, 40).unwrap();
        for size in [0, 1, 12, 20, 30] {
            c.fill(Rect::new(0, 0, 40, 40), 0);
            let r = Rect::new(5, 6, size, size);
            for s in [Sign::Turn, Sign::More, Sign::Info, Sign::Copy] {
                c.sign(s, r, 0xff_ffff, 255);
            }
            for (i, p) in c.px.iter().enumerate() {
                assert!(*p == 0 || r.contains(i as i32 % 40, i as i32 / 40));
            }
            assert_eq!(size > 0, c.px.iter().any(|&p| p != 0));
        }
    }
}
