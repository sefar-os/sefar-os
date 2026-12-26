// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Liquid glass (docs/liquid-glass-plan.md): a pane that bends the picture
//! behind it at its rounded edge, tints it in the middle, and carries a thin
//! line of light on the side that faces the sun.
//!
//! Whole numbers only: the target has no hardware floats. Core only, so the
//! host tests it (scripts/test-glass.sh).

use super::Rect;

/// Mix two colours, `t` from 0 (all `a`) to 256 (all `b`).
#[inline(always)]
pub fn mix(a: u32, b: u32, t: u32) -> u32 {
    let s = 256 - t;
    let rb = ((a & 0xFF00FF) * s + (b & 0xFF00FF) * t) >> 8 & 0xFF00FF;
    let g = ((a & 0xFF00) * s + (b & 0xFF00) * t) >> 8 & 0xFF00;
    rb | g
}

/// Move a colour away from its grey: `k` in 1/256 (256 leaves it).
pub fn saturate(c: u32, k: i32) -> u32 {
    let (r, g, b) = (
        (c >> 16 & 255) as i32,
        (c >> 8 & 255) as i32,
        (c & 255) as i32,
    );
    let grey = (r * 77 + g * 151 + b * 28) >> 8;
    let ch = |v: i32| (grey + (((v - grey) * k) >> 8)).clamp(0, 255) as u32;
    ch(r) << 16 | ch(g) << 8 | ch(b)
}

/// The light on the rims: where it stands (Q14, y down) and its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sun {
    pub x: i32,
    pub y: i32,
    pub color: u32,
}

/// sin(pi * f) in Q14, f in Q14 from 0 to 1 (Bhaskara's formula).
fn sin_pi(f: i32) -> i32 {
    let p = (f as i64 * (16384 - f as i64)) >> 14;
    (((16 * p) << 14) / (5 * 16384 - 4 * p)) as i32
}

impl Sun {
    /// The sun at a minute of the day; the moon from 19:00 to 6:00.
    pub fn at(minute: i32) -> Sun {
        let m = minute.rem_euclid(1440);
        let day = (360..1140).contains(&m);
        let f = if day {
            (m - 360) * 16384 / 780
        } else {
            (m - 1140).rem_euclid(1440) * 16384 / 660
        };
        let up = sin_pi(f);
        let side = if f <= 8192 {
            sin_pi(8192 - f)
        } else {
            -sin_pi(f - 8192)
        };
        let (x, y) = (side * 95 / 100, -(up * 9 / 10 + 4915));
        let len = isqrt64((x as i64 * x as i64 + y as i64 * y as i64) as u64).max(1) as i32;
        let color = if day {
            mix(0xFFA65C, 0xFFFAF0, ((up as u32 * 294) >> 14).min(256))
        } else {
            0xBED4FF
        };
        Sun {
            x: (x << 14) / len,
            y: (y << 14) / len,
            color,
        }
    }

    /// A lamp of the given colour straight above.
    pub const fn above(color: u32) -> Sun {
        Sun {
            x: 0,
            y: -16384,
            color,
        }
    }
}

/// Steps of the rim's table per pixel of depth.
const FINE: i32 = 8;
pub const MAX_BAND: i32 = 36;

/// What a pixel at one depth of the rim does.
#[derive(Clone, Copy, Default)]
struct Step {
    /// How far the light is pushed, in 1/256 pixel.
    push: i32,
    /// How much of the clear picture shows instead of the misty one.
    near: u32,
    /// The thin line, the glow behind it, the shade of the far side.
    line: u32,
    glow: u32,
    shade: u32,
}

/// The rim of one kind of pane: a rounded edge of glass (refraction 1.5),
/// `band` pixels wide and `thick` pixels deep.
pub struct Rim {
    pub band: i32,
    steps: [Step; (MAX_BAND * FINE + 1) as usize],
}

fn isqrt64(v: u64) -> u64 {
    v.isqrt()
}

/// The square root of a Q20 number, in Q20.
fn root(v: i64) -> i64 {
    isqrt64((v.max(0) as u64) << 20) as i64
}

/// How far light entering at `u` (Q20: 0 where the rim ends, 1 at the edge)
/// is pushed, in 1/256 pixel.
fn push(u: i64, band: i64, thick: i64) -> i32 {
    const ONE: i64 = 1 << 20;
    let mul = |a: i64, b: i64| (a * b) >> 20;
    let u = u.min(ONE - ONE / 50);
    let u3 = mul(mul(u, u), u);
    let q4 = root(root(ONE - mul(u3, u)));
    // The slope of the surface, and the angle light leaves it at.
    let s = (u3 << 20) / mul(mul(q4, q4), q4).max(1) * thick / band;
    let sin = (s << 20) / root(ONE + mul(s, s)).max(1);
    let sin = sin * 2 / 3;
    let tan = (sin << 20) / root(ONE - mul(sin, sin)).max(1);
    let bend = ((s - tan) << 20) / (ONE + mul(s, tan));
    ((mul(bend, q4) * thick) >> 12) as i32
}

impl Rim {
    pub fn new(band: i32, thick: i32) -> Rim {
        let band = band.clamp(1, MAX_BAND);
        let mut steps = [Step::default(); (MAX_BAND * FINE + 1) as usize];
        for (i, s) in steps.iter_mut().enumerate() {
            let i = i as i32;
            // How near the edge, in 1/256.
            let edge = (256 - i * 256 / (band * FINE)).max(0) as u32;
            if edge > 0 && thick > 0 {
                let u = (1i64 << 20) - (i as i64 * (1 << 20)) / (band * FINE) as i64;
                s.push = push(u, band as i64, thick as i64);
            }
            s.near = (edge * edge * (768 - 2 * edge)) >> 16;
            // 1 - |depth - 0.55| / 0.95, up to a depth of 1.35.
            let d = i * 100 / FINE;
            if d < 135 {
                s.line = (256 - (d - 55).abs() * 256 / 95).max(0) as u32;
            }
            s.glow = (edge * edge * edge) >> 16;
            s.shade = (edge * (256 - edge)) >> 8;
        }
        Rim { band, steps }
    }
}

/// The picture behind the glass, three times: sharp (`soft`) for the bent
/// rim, blurred for the middle. All `w` by `h`.
#[derive(Clone, Copy)]
pub struct Behind<'a> {
    pub soft: &'a [u32],
    pub body: &'a [u32],
    pub w: i32,
    pub h: i32,
}

/// One pane.
#[derive(Clone, Copy)]
pub struct Pane<'a> {
    pub r: Rect,
    pub radius: i32,
    pub rim: &'a Rim,
    /// The tint, and how much of it covers the picture (0 to 256) in the
    /// middle and at the very edge.
    pub tint: u32,
    pub cover: u32,
    pub edge_cover: u32,
    pub sun: Sun,
    /// The strength of the line and the glow: 256, less behind.
    pub calm: u32,
    pub light: bool,
}

/// One colour (`shift` 16, 8 or 0) of `src` at (u, v), in 1/256 pixel.
#[inline(always)]
fn sample(src: &[u32], w: i32, h: i32, u: i32, v: i32, shift: u32) -> u32 {
    let u = u.clamp(0, (w - 1) * 256 - 1);
    let v = v.clamp(0, (h - 1) * 256 - 1);
    let (i, j, f, g) = (u >> 8, v >> 8, (u & 255) as u32, (v & 255) as u32);
    let k = (j * w + i) as usize;
    let at = |k: usize| src[k] >> shift & 255;
    let top = at(k) * (256 - f) + at(k + 1) * f;
    if g == 0 {
        return top >> 8;
    }
    let k = k + w as usize;
    let low = at(k) * (256 - f) + at(k + 1) * f;
    (top * (256 - g) + low * g) >> 16
}

/// A side of the pane as the light finds it: which way it faces (Q14), and
/// how much it is lit from the front and from behind (0 to 256).
#[derive(Clone, Copy)]
struct Side {
    x: i32,
    y: i32,
    face: u32,
    back: u32,
}

impl Side {
    fn new(x: i32, y: i32, sun: &Sun) -> Side {
        let dot = ((x * sun.x + y * sun.y) >> 14).clamp(-16384, 16384);
        let sq = ((dot * dot) >> 20) as u32;
        Side {
            x,
            y,
            face: if dot > 0 { sq } else { 0 },
            back: if dot < 0 { sq } else { 0 },
        }
    }
}

impl Pane<'_> {
    /// A pixel of the rim, at `dep` (in 1/8 pixel) from the edge.
    #[inline]
    fn rim_pixel(&self, b: &Behind, x: i32, y: i32, dep: i32, n: &Side) -> u32 {
        let s = &self.rim.steps[dep.clamp(0, MAX_BAND * FINE) as usize];
        let cover = (self.cover * (256 - s.near) + self.edge_cover * s.near) >> 8;
        let own = b.body[(y * b.w + x) as usize];
        let white = (s.line * if self.light { 154 } else { 67 } * self.calm) >> 16;
        let lit =
            (s.line * (218 * n.face + 128 * n.back) + s.glow * (67 * n.face + 26 * n.back)) >> 16;
        let lit = (lit.min(256) * self.calm) >> 8;
        let shade = if self.light { 56 } else { 128 };
        let dim = 256 - ((s.shade * shade * (90 + ((166 * (256 - n.face)) >> 8))) >> 16);
        let mut out = 0;
        // Red bends a little less than blue.
        for (shift, split) in [(16, 243), (8, 256), (0, 269)] {
            let p = (s.push * split) >> 8;
            let (u, v) = (x * 256 - ((n.x * p) >> 14), y * 256 - ((n.y * p) >> 14));
            let near = sample(b.soft, b.w, b.h, u, v, shift);
            let q = near * s.near + (own >> shift & 255) * (256 - s.near);
            let q = ((q * (256 - cover)) >> 8) + (self.tint >> shift & 255) * cover;
            let q = (q * dim) >> 16;
            let q = q + (((255 - q.min(255)) * white) >> 8);
            let sun = self.sun.color >> shift & 255;
            out |= ((q * (256 - lit) + sun * lit) >> 8).min(255) << shift;
        }
        out
    }

    /// Draw the part of the pane inside `clip` with `put(x, y, colour,
    /// cover)`, cover from 0 to 256, and hand whole runs of the plain middle
    /// to `run(y, from, to)`.
    pub fn draw(
        &self,
        b: &Behind,
        clip: Rect,
        mut put: impl FnMut(i32, i32, u32, u32),
        mut run: impl FnMut(i32, i32, i32),
    ) {
        let r = self.r;
        let v = r.intersect(&clip).intersect(&Rect::new(0, 0, b.w, b.h));
        if v.is_empty() {
            return;
        }
        let rad = self.radius.min(r.w / 2).min(r.h / 2).max(0);
        let band = self.rim.band;
        let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .map(|(x, y)| Side::new(x * 16384, y * 16384, &self.sun));
        let far = rad.max(band);
        for y in v.y..v.y + v.h {
            // The distance to the nearer of the top and the bottom.
            let (dy, top) = nearer(y - r.y, r.h);
            let corner = dy < rad;
            // The middle of a row: everything `far` from the left and right,
            // unless the row is itself in the band.
            let (from, to) = if dy >= band {
                (
                    (r.x + far).clamp(v.x, v.x + v.w),
                    (r.x + r.w - far).clamp(v.x, v.x + v.w),
                )
            } else {
                (v.x + v.w, v.x + v.w)
            };
            let to = to.max(from);
            if from < to {
                run(y, from, to);
            }
            for x in (v.x..from).chain(to..v.x + v.w) {
                let (dx, left) = nearer(x - r.x, r.w);
                if corner && dx < rad {
                    // Rounded: the distance to the corner's circle.
                    let (qx, qy) = ((rad - dx) * 64 - 32, (rad - dy) * 64 - 32);
                    let m = ((qx * qx + qy * qy) as u32).isqrt() as i32;
                    let dep = rad * 64 - m;
                    let cover = (dep * 4 + 128).clamp(0, 256) as u32;
                    if cover == 0 {
                        continue;
                    }
                    if dep >= band * 64 {
                        put(x, y, self.plain(b, x, y), cover);
                        continue;
                    }
                    let m = m.max(1);
                    let nx = (qx << 14) / m * if left { -1 } else { 1 };
                    let ny = (qy << 14) / m * if top { -1 } else { 1 };
                    let n = Side::new(nx, ny, &self.sun);
                    put(x, y, self.rim_pixel(b, x, y, dep / 8, &n), cover);
                    continue;
                }
                let (d, n) = if dx < dy {
                    (dx, &sides[usize::from(!left)])
                } else {
                    (dy, &sides[2 + usize::from(!top)])
                };
                let c = if d >= band {
                    self.plain(b, x, y)
                } else {
                    self.rim_pixel(b, x, y, d * FINE + FINE / 2, n)
                };
                put(x, y, c, 256);
            }
        }
    }

    /// The middle: the misty picture under the tint.
    #[inline(always)]
    pub fn plain(&self, b: &Behind, x: i32, y: i32) -> u32 {
        mix(b.body[(y * b.w + x) as usize], self.tint, self.cover)
    }
}

/// How many whole pixels lie before the nearer end, and whether that end is
/// the first one.
#[inline(always)]
fn nearer(at: i32, len: i32) -> (i32, bool) {
    let back = len - 1 - at;
    if at <= back {
        (at, true)
    } else {
        (back, false)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn mixing() {
        assert_eq!(mix(0x123456, 0xABCDEF, 0), 0x123456);
        assert_eq!(mix(0x123456, 0xABCDEF, 256), 0xABCDEF);
        assert_eq!(mix(0, 0xFFFFFF, 128), 0x7F7F7F);
        assert_eq!(saturate(0x808080, 333), 0x808080);
        assert_eq!(saturate(0x40C020, 256), 0x40C020);
    }

    #[test]
    fn the_bend_is_that_of_the_page() {
        // From `table` in docs/design/liquid-glass/src/glass.js, in floats.
        for (band, thick) in [(5, 16), (11, 34), (18, 56), (26, 90), (36, 112)] {
            for i in 0..=100 {
                let u = 1.0 - (i as f64 / 100.0).max(0.02);
                let q = 1.0 - u.powi(4);
                let slope = u.powi(3) * q.powf(-0.75) * thick as f64 / band as f64;
                let a = slope.atan();
                let want = (a - (a.sin() / 1.5).asin()).tan() * thick as f64 * q.powf(0.25);
                let got = push(((1.0 - i as f64 / 100.0) * 1048576.0) as i64, band, thick);
                assert!((want * 256.0 - got as f64).abs() < 3.0, "{band} {i} {want}");
            }
        }
    }

    #[test]
    fn the_sun_goes_round() {
        let (m, n, e) = (Sun::at(400), Sun::at(750), Sun::at(1100));
        assert!(m.x > 10000 && n.x.abs() < 200 && e.x < -10000);
        for t in 0..1440 {
            let s = Sun::at(t);
            assert!(s.y < 0);
            let len = ((s.x * s.x + s.y * s.y) as f64).sqrt();
            assert!((len - 16384.0).abs() < 40.0, "{t} {len}");
        }
        assert_eq!(Sun::at(0).color, 0xBED4FF);
    }

    fn picture(w: i32, h: i32) -> Vec<u32> {
        (0..w * h)
            .map(|i| ((i % w * 255 / w) as u32) << 16 | ((i / w * 255 / h) as u32) << 8 | 90)
            .collect()
    }

    #[test]
    fn every_pixel_once_and_none_outside() {
        let (w, h) = (90, 70);
        let px = picture(w, h);
        let b = Behind {
            soft: &px,
            body: &px,
            w,
            h,
        };
        for (r, radius, band) in [
            (Rect::new(10, 8, 60, 50), 17, 11),
            (Rect::new(-20, -20, 130, 60), 0, 18),
            (Rect::new(5, 5, 22, 22), 7, 5),
            (Rect::new(40, 30, 200, 200), 26, 36),
            (Rect::new(12, 12, 40, 8), 30, 13),
            (Rect::new(3, 3, 1, 1), 4, 4),
        ] {
            let rim = Rim::new(band, band * 3);
            let p = Pane {
                r,
                radius,
                rim: &rim,
                tint: 0x111924,
                cover: 160,
                edge_cover: 40,
                sun: Sun::at(600),
                calm: 256,
                light: false,
            };
            for clip in [Rect::new(0, 0, w, h), Rect::new(17, 11, 30, 9)] {
                let seen = std::cell::RefCell::new(std::vec![0; (w * h) as usize]);
                let mark = |x: i32, y: i32| {
                    assert!(clip.contains(x, y) && r.contains(x, y), "{x} {y}");
                    seen.borrow_mut()[(y * w + x) as usize] += 1;
                };
                p.draw(
                    &b,
                    clip,
                    |x, y, c, a| {
                        assert!(c <= 0xFFFFFF && (1..=256).contains(&a));
                        mark(x, y);
                    },
                    |y, from, to| (from..to).for_each(|x| mark(x, y)),
                );
                assert!(seen.borrow().iter().all(|&n| n <= 1));
                let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
                if clip.contains(x, y) {
                    assert_eq!(seen.borrow()[(y * w + x) as usize], 1);
                }
            }
        }
    }
}
