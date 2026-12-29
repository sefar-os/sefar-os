// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! gui: software 2D drawing for Sefar OS user programs.
//!
//! Colours are 0x00RRGGBB. A [`Canvas`] is an off-screen pixel buffer; a
//! [`Screen`] is the mapped framebuffer, updated with [`Screen::present`].
#![no_std]

extern crate alloc;

use libsefar::FbInfo;

mod digits;
pub mod field;
pub mod glass;
pub mod look;
mod shapes;
mod signs;
mod text;
pub mod timing;
pub use digits::{digits_height, digits_width};
pub use field::{Field, FieldInk};
pub use shapes::{blend, isqrt, rr_cover};
pub use signs::Sign;
pub use text::{
    Style, breaks, caret_at, caret_x, fit, is_rtl, line_height, reading_font, spans,
    width as label_width,
};

// The kernel's console font (Spleen 8x16, third_party/spleen), copied so
// that this crate stands alone in the SDK folder; `make lint` checks the
// two copies are the same.
static FONT: &[u8; 256 * 16] = include_bytes!("../fonts/font8x16.bin");
pub const CHAR_W: i32 = 8;
pub const CHAR_H: i32 = 16;

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    /// The smallest rectangle holding both.
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        let r = (self.x + self.w).max(o.x + o.w);
        let b = (self.y + self.h).max(o.y + o.h);
        Rect::new(x, y, r - x, b - y)
    }
    /// Grown by `m` pixels on every side.
    pub fn grow(&self, m: i32) -> Rect {
        Rect::new(self.x - m, self.y - m, self.w + 2 * m, self.h + 2 * m)
    }
}

/// An off-screen image.
pub struct Canvas {
    pub px: &'static mut [u32],
    pub w: i32,
    pub h: i32,
    /// Drawing is limited to this rectangle.
    pub clip: Rect,
}

impl Canvas {
    /// Allocate a `w` x `h` canvas with `mmap_anon`.
    pub fn new(w: i32, h: i32) -> Option<Self> {
        let n = (w * h) as usize;
        let p = libsefar::mmap_anon(n * 4).ok()? as *mut u32;
        // SAFETY: fresh, zeroed, private mapping of exactly n u32s that
        // lives until the process exits.
        let px = unsafe { core::slice::from_raw_parts_mut(p, n) };
        Some(Self {
            px,
            w,
            h,
            clip: Rect::new(0, 0, w, h),
        })
    }

    pub fn reset_clip(&mut self) {
        self.clip = Rect::new(0, 0, self.w, self.h);
    }

    pub fn fill(&mut self, r: Rect, c: u32) {
        let _shape = timing::shape();
        let r = r.intersect(&self.clip);
        for y in r.y..r.y + r.h {
            let row = (y * self.w) as usize;
            self.px[row + r.x as usize..row + (r.x + r.w) as usize].fill(c);
        }
    }

    pub fn pixel(&mut self, x: i32, y: i32, c: u32) {
        if self.clip.contains(x, y) {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    /// Blend a translucent colour over `r` (`alpha` 0..=255).
    pub fn shade(&mut self, r: Rect, c: u32, alpha: u32) {
        let _shape = timing::shape();
        let r = r.intersect(&self.clip);
        for y in r.y..r.y + r.h {
            self.run(y, r.x, r.x + r.w, c, alpha);
        }
    }

    pub fn outline(&mut self, r: Rect, c: u32) {
        self.fill(Rect::new(r.x, r.y, r.w, 1), c);
        self.fill(Rect::new(r.x, r.y + r.h - 1, r.w, 1), c);
        self.fill(Rect::new(r.x, r.y, 1, r.h), c);
        self.fill(Rect::new(r.x + r.w - 1, r.y, 1, r.h), c);
    }

    /// Draw one character cell; `bg = None` keeps the background.
    pub fn glyph(&mut self, x: i32, y: i32, ch: u8, fg: u32, bg: Option<u32>) {
        let g = &FONT[ch as usize * 16..][..16];
        for (dy, bits) in g.iter().enumerate() {
            for dx in 0..8 {
                if bits & (0x80 >> dx) != 0 {
                    self.pixel(x + dx, y + dy as i32, fg);
                } else if let Some(b) = bg {
                    self.pixel(x + dx, y + dy as i32, b);
                }
            }
        }
    }

    /// Draw a line of text; returns the x after the last character.
    pub fn text(&mut self, mut x: i32, y: i32, s: &str, fg: u32) -> i32 {
        for b in s.bytes() {
            let ch = if (0x20..0x7f).contains(&b) { b } else { b'?' };
            self.glyph(x, y, ch, fg, None);
            x += CHAR_W;
        }
        x
    }

    /// Copy `src` (same size) into self.
    pub fn copy_from(&mut self, src: &Canvas) {
        self.px.copy_from_slice(src.px);
    }

    /// Copy region `r` of `src` (same size) into self.
    pub fn copy_rect(&mut self, src: &Canvas, r: Rect) {
        let r = r.intersect(&Rect::new(0, 0, self.w, self.h));
        for y in r.y..r.y + r.h {
            let a = (y * self.w + r.x) as usize;
            let b = a + r.w as usize;
            self.px[a..b].copy_from_slice(&src.px[a..b]);
        }
    }
}

pub fn text_width(s: &str) -> i32 {
    s.len() as i32 * CHAR_W
}

/// The mapped framebuffer.
pub struct Screen {
    base: *mut u8,
    /// The size to draw for: the screen's own, or half of it each way.
    pub w: i32,
    pub h: i32,
    /// Its own size, in its own pixels.
    pub size: (u32, u32),
    /// Its pixels to one of a canvas, each way: 1 or 2.
    pub scale: i32,
    /// One line, each pixel twice.
    line: alloc::vec::Vec<u32>,
    pitch: usize,
    /// Pixel format is 0x00RRGGBB already (no conversion needed).
    native: bool,
    shifts: (u32, u32, u32),
}

impl Screen {
    pub fn native_xrgb(&self) -> bool {
        self.native
    }
    /// `scale`: the one the person chose, if any (`look::scale_for`).
    pub fn open(scale: Option<u8>) -> libsefar::Result<Self> {
        let i: FbInfo = libsefar::fb_acquire()?;
        let size = (i.width as u32, i.height as u32);
        let scale = look::scale_for(size, scale) as i32;
        Ok(Self {
            base: i.addr as *mut u8,
            w: size.0 as i32 / scale,
            h: size.1 as i32 / scale,
            size,
            scale,
            line: alloc::vec::Vec::new(),
            pitch: i.pitch as usize,
            native: (i.red_shift, i.green_shift, i.blue_shift) == (16, 8, 0),
            shifts: (
                i.red_shift as u32,
                i.green_shift as u32,
                i.blue_shift as u32,
            ),
        })
    }

    fn convert(&self, c: u32) -> u32 {
        if self.native {
            return c;
        }
        let (r, g, b) = (c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF);
        r << self.shifts.0 | g << self.shifts.1 | b << self.shifts.2
    }

    /// Copy region `r` of `src` to the screen.
    pub fn present(&mut self, src: &Canvas, r: Rect) {
        let r = r.intersect(&Rect::new(0, 0, self.w.min(src.w), self.h.min(src.h)));
        if self.scale == 2 {
            return self.present_twice(src, r);
        }
        for y in r.y..r.y + r.h {
            let from = &src.px[(y * src.w + r.x) as usize..(y * src.w + r.x + r.w) as usize];
            // SAFETY: the row lies inside the mapped framebuffer
            // (y < h, x + w <= width, pitch from the kernel).
            let to = unsafe {
                core::slice::from_raw_parts_mut(
                    self.base.add(y as usize * self.pitch + r.x as usize * 4) as *mut u32,
                    r.w as usize,
                )
            };
            if self.native {
                to.copy_from_slice(from);
            } else {
                for (d, &s) in to.iter_mut().zip(from) {
                    *d = self.convert(s);
                }
            }
        }
    }

    /// `present`, each pixel of `src` as a square of four. `r` is inside.
    fn present_twice(&mut self, src: &Canvas, r: Rect) {
        let mut line = core::mem::take(&mut self.line);
        for y in r.y..r.y + r.h {
            let from = &src.px[(y * src.w + r.x) as usize..(y * src.w + r.x + r.w) as usize];
            line.clear();
            line.extend(from.iter().flat_map(|&s| [self.convert(s); 2]));
            for own in [2 * y, 2 * y + 1] {
                // SAFETY: the row lies inside the mapped framebuffer:
                // 2 * h <= height, 2 * (x + w) <= width.
                let to = unsafe {
                    core::slice::from_raw_parts_mut(
                        self.base
                            .add(own as usize * self.pitch + 2 * r.x as usize * 4)
                            as *mut u32,
                        line.len(),
                    )
                };
                to.copy_from_slice(&line);
            }
        }
        self.line = line;
    }

    /// Draw a pixel straight onto the screen (for the mouse cursor).
    pub fn put(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let v = self.convert(c);
            for own in 0..self.scale * self.scale {
                let x = (x * self.scale + own % self.scale) as usize;
                let y = (y * self.scale + own / self.scale) as usize;
                // SAFETY: bounds checked above.
                unsafe { (self.base.add(y * self.pitch + x * 4) as *mut u32).write_volatile(v) };
            }
        }
    }

    pub fn get(&self, x: i32, y: i32) -> Option<u32> {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            // SAFETY: bounds checked above.
            Some(unsafe {
                (self
                    .base
                    .add((y * self.scale) as usize * self.pitch + (x * self.scale) as usize * 4)
                    as *const u32)
                    .read_volatile()
            })
        } else {
            None
        }
    }
}
