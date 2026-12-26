// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The shapes of the desktop on the host (scripts/test-shapes.sh): shadows,
// rounded rectangles and their outlines are drawn by whole rows, and must be
// the pixels of the plain formulas below, one pixel after the other.
extern crate alloc;
#[path = "../userspace/gui/src/shapes.rs"]
mod shapes;
#[path = "../userspace/gui/src/timing.rs"]
mod timing;
use shapes::{isqrt, rr_cover};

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
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

pub struct Canvas {
    pub px: &'static mut [u32],
    pub w: i32,
    pub h: i32,
    pub clip: Rect,
}

fn slow_blend(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| {
        let x = (a >> s) & 0xFF;
        let y = (b >> s) & 0xFF;
        ((x * (255 - t) + y * t) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}

impl Canvas {
    fn new(w: i32, h: i32) -> Self {
        let px = Box::leak(vec![0; (w * h) as usize].into_boxed_slice());
        Canvas {
            px,
            w,
            h,
            clip: Rect::default(),
        }
    }
    pub fn shade(&mut self, r: Rect, c: u32, alpha: u32) {
        for y in r.y..r.y + r.h {
            self.run(y, r.x, r.x + r.w, c, alpha);
        }
    }
    fn slow_mix(&mut self, x: i32, y: i32, c: u32, a: u32) {
        if a == 0 || !self.clip.contains(x, y) {
            return;
        }
        let i = (y * self.w + x) as usize;
        self.px[i] = if a >= 255 {
            c
        } else {
            slow_blend(self.px[i], c, a)
        };
    }

    fn slow_round_rect(&mut self, r: Rect, rad: i32, c: u32, alpha: u32) {
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        let v = r.intersect(&self.clip);
        for y in v.y..v.y + v.h {
            let corner_row = y < r.y + rad || y >= r.y + r.h - rad;
            if !corner_row && alpha == 255 {
                // Fast path: whole middle rows.
                let row = (y * self.w) as usize;
                self.px[row + v.x as usize..row + (v.x + v.w) as usize].fill(c);
                continue;
            }
            for x in v.x..v.x + v.w {
                let edge = corner_row && (x < r.x + rad || x >= r.x + r.w - rad);
                let cov = if edge { rr_cover(r, rad, x, y) } else { 16 };
                self.slow_mix(x, y, c, alpha * cov / 16);
            }
        }
    }

    fn slow_round_outline(&mut self, r: Rect, rad: i32, c: u32, alpha: u32) {
        let inner = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
        let v = r.intersect(&self.clip);
        for y in v.y..v.y + v.h {
            let corner_row = y < r.y + rad || y >= r.y + r.h - rad;
            for x in v.x..v.x + v.w {
                let border_col = x == r.x || x == r.x + r.w - 1;
                let border_row = y == r.y || y == r.y + r.h - 1;
                if !corner_row && !border_col && !border_row {
                    continue;
                }
                let outer = rr_cover(r, rad, x, y);
                let inn = rr_cover(inner, (rad - 1).max(0), x, y);
                let cov = outer.saturating_sub(inn);
                self.slow_mix(x, y, c, alpha * cov / 16);
            }
        }
    }

    fn slow_shadow(&mut self, r: Rect, rad: i32, spread: i32, dy: i32, strength: u32) {
        let outer = Rect::new(
            r.x - spread,
            r.y - spread + dy,
            r.w + spread * 2,
            r.h + spread * 2,
        );
        let v = outer.intersect(&self.clip);
        if v.w <= 0 {
            return;
        }
        let sx = r.x;
        let sy = r.y + dy;
        let end = v.x + v.w;
        for y in v.y..v.y + v.h {
            // Exclude the covered interior once per scanline, even on partial damage.
            let (left, right) = if y >= r.y && y < r.y + r.h && rad >= 0 {
                let left = (r.x + rad + 1).clamp(v.x, end);
                (left, (r.x + r.w - rad).clamp(left, end))
            } else {
                (end, end)
            };
            let dyy = if y < sy + rad {
                sy + rad - y
            } else if y >= sy + r.h - rad {
                y - (sy + r.h - rad - 1)
            } else {
                0
            };
            for x in (v.x..left).chain(right..end) {
                let dx = if x < sx + rad {
                    sx + rad - x
                } else if x >= sx + r.w - rad {
                    x - (sx + r.w - rad - 1)
                } else {
                    0
                };
                let d = isqrt((dx * dx + dyy * dyy) as u32) as i32 - rad;
                if d < spread {
                    let t = (spread - d.max(0)) as u32;
                    let a = strength * t * t / (spread * spread) as u32;
                    self.slow_mix(x, y, 0, a);
                }
            }
        }
    }
}

/// Whole numbers below `m`, always the same ones.
struct Dice(u32);
impl Dice {
    fn below(&mut self, m: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 % m as u32) as i32
    }
}

#[test]
fn mixing_is_exact() {
    for a in 0..256 {
        for t in 0..256 {
            for b in 0..256 {
                let (a, b) = (a << 16 | b << 8 | (255 - a), b << 16 | a << 8 | (a ^ b));
                assert_eq!(shapes::blend(a, b, t), slow_blend(a, b, t));
            }
        }
    }
}

#[test]
fn rows_are_the_same_as_pixels() {
    let mut d = Dice(77);
    let base: Vec<u32> = (0..400 * 300u32)
        .map(|i| i.wrapping_mul(2654435761) & 0xff_ffff)
        .collect();
    let (mut one, mut two) = (Canvas::new(400, 300), Canvas::new(400, 300));
    for _ in 0..6000 {
        let (x, y) = (d.below(400), d.below(300));
        let clip = Rect::new(x, y, d.below(401 - x), d.below(301 - y));
        let r = Rect::new(
            d.below(440) - 40,
            d.below(340) - 40,
            d.below(300),
            d.below(200),
        );
        let (rad, c) = (d.below(40), d.below(1 << 24) as u32);
        let a = if d.below(3) == 0 {
            255
        } else {
            d.below(256) as u32
        };
        let (spread, down) = (1 + d.below(50), d.below(24));
        for c in [&mut one, &mut two] {
            c.px.copy_from_slice(&base);
            c.clip = clip;
        }
        let what = format!("{r:?} {rad} {c:06x} {a} {spread} {down} in {clip:?}");
        one.slow_round_rect(r, rad, c, a);
        two.round_rect(r, rad, c, a);
        assert!(one.px == two.px, "rectangle {what}");
        one.slow_shadow(r, rad, spread, down, a);
        two.shadow(r, rad, spread, down, a);
        assert!(one.px == two.px, "shadow {what}");
        let rad = rad.min(r.w / 2).min(r.h / 2);
        if r.w > 2 && r.h > 2 {
            one.slow_round_outline(r, rad, c, a);
            two.round_outline(r, rad, c, a);
            assert!(one.px == two.px, "outline {what}");
        }
    }
}

/// Each point the mean of those within `r` along one line, the edge again
/// past the edge.
fn plain_blur(px: &[u32], w: i32, h: i32, r: i32, across: bool) -> Vec<u32> {
    let at = |x: i32, y: i32| px[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let point = |x: i32, y: i32| {
        [16, 8, 0].iter().fold(0, |all, shift| {
            let one = |k| if across { at(x + k, y) } else { at(x, y + k) };
            let sum: u32 = (-r..=r).map(|k| one(k) >> shift & 0xFF).sum();
            all | (sum / (2 * r + 1) as u32) << shift
        })
    };
    (0..w * h).map(|i| point(i % w, i / w)).collect()
}

#[test]
fn blur_is_the_plain_mean() {
    let mut seed = 7u32;
    for (w, h) in [(1, 1), (1, 40), (40, 1), (5, 9), (97, 61)] {
        for (radius, passes) in [(1, 3), (10, 2), (16, 3)] {
            let px: Vec<u32> = (0..w * h)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed >> 8
                })
                .collect();
            let mut want = px.clone();
            for _ in 0..passes {
                want = plain_blur(&want, w, h, radius, true);
                want = plain_blur(&want, w, h, radius, false);
            }
            let (px, tmp) = (px.leak(), vec![0; (w * h) as usize].leak());
            let mut c = Canvas { px, w, h, clip: Rect::new(0, 0, w, h) };
            let mut t = Canvas { px: tmp, w, h, clip: Rect::new(0, 0, w, h) };
            c.blur(&mut t, radius, passes);
            assert!(c.px == &want[..], "{w} x {h}, {radius}, {passes}");
        }
    }
}
