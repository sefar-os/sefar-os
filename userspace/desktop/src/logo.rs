// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The system's icon, drawn from its shapes (`crates/sefar-icon`, after the
//! user's `docs/design/sefar/sefar-icon.svg`), so it is sharp at any size.
//! The boot screen draws the same icon, moving.

use gui::Canvas;
use sefar_icon::{Pose, Surface};

/// The icon: the figure on its light tile, in the square at (x, y), `size`
/// pixels a side.
pub fn icon(s: &mut Canvas, x: i32, y: i32, size: i32) {
    paint(s, (x, y, size), true);
}

/// The figure alone, `h` pixels high, its box's top-left corner at (x, y).
/// It is `figure_width(h)` wide.
pub fn figure(s: &mut Canvas, x: i32, y: i32, h: i32) {
    paint(s, sefar_icon::figure_square(x, y, h), false);
}

pub fn figure_width(h: i32) -> i32 {
    sefar_icon::figure_width(h)
}

fn paint(s: &mut Canvas, (x, y, size): (i32, i32, i32), tile: bool) {
    let c = s.clip;
    let mut to = Surface {
        px: &mut *s.px,
        stride: s.w.max(0) as usize,
        clip: (c.x, c.y, c.x + c.w, c.y + c.h),
    };
    sefar_icon::draw(&mut to, x, y, size, &Pose::STILL, tile);
}
