// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Anti-aliased shapes: rounded rectangles, discs, rings, soft shadows and
//! lines. Edges are smoothed with 4 x 4 sub-pixel coverage.

use super::{Canvas, Rect};
use alloc::vec::Vec;

/// Mix two colours: `t` = 0..=255 amount of `b`.
/// Two channels at a time: with v up to 255 * 255, (v + 1 + v / 256) / 256 is v / 255.
#[inline]
pub fn blend(a: u32, b: u32, t: u32) -> u32 {
    let two = |a: u32, b: u32| {
        let v = a * (255 - t) + b * t;
        ((v + 0x1_0001 + ((v >> 8) & 0xff_00ff)) >> 8) & 0xff_00ff
    };
    two(a & 0xff_00ff, b & 0xff_00ff) | (two((a >> 8) & 0xff, (b >> 8) & 0xff) << 8)
}

/// Coverage (0..=16) of pixel (x, y) by a rounded rectangle.
pub fn rr_cover(r: Rect, rad: i32, x: i32, y: i32) -> u32 {
    let mut n = 0;
    for sy in 0..4 {
        for sx in 0..4 {
            // Sub-sample position in quarter pixels.
            let qx = x * 4 + sx + 1 - r.x * 4;
            let qy = y * 4 + sy + 1 - r.y * 4;
            let (w4, h4, r4) = (r.w * 4, r.h * 4, rad * 4);
            let cx = if qx < r4 {
                r4 - qx
            } else if qx > w4 - r4 {
                qx - (w4 - r4)
            } else {
                0
            };
            let cy = if qy < r4 {
                r4 - qy
            } else if qy > h4 - r4 {
                qy - (h4 - r4)
            } else {
                0
            };
            if cx * cx + cy * cy <= r4 * r4 {
                n += 1;
            }
        }
    }
    n
}

impl Canvas {
    /// Blend `c` onto pixel (x, y) with `a` = 0..=255.
    pub fn mix(&mut self, x: i32, y: i32, c: u32, a: u32) {
        if a == 0 || !self.clip.contains(x, y) {
            return;
        }
        let i = (y * self.w + x) as usize;
        self.px[i] = if a >= 255 { c } else { blend(self.px[i], c, a) };
    }

    /// `mix` for the pixels of a row from `x` to before `end`.
    pub(crate) fn run(&mut self, y: i32, x: i32, end: i32, c: u32, a: u32) {
        let (x, end) = (x.max(self.clip.x), end.min(self.clip.x + self.clip.w));
        if a == 0 || x >= end || y < self.clip.y || y >= self.clip.y + self.clip.h {
            return;
        }
        let row = (y * self.w) as usize;
        let row = &mut self.px[row + x as usize..row + end as usize];
        if a >= 255 {
            row.fill(c);
            return;
        }
        for p in row {
            *p = blend(*p, c, a);
        }
    }

    /// A filled rectangle with rounded corners of radius `rad`, blended at
    /// `alpha` (255 = opaque).
    pub fn round_rect(&mut self, r: Rect, rad: i32, c: u32, alpha: u32) {
        let _shape = crate::timing::shape();
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        let v = r.intersect(&self.clip);
        let end = v.x + v.w;
        for y in v.y..v.y + v.h {
            if y >= r.y + rad && y < r.y + r.h - rad {
                self.run(y, v.x, end, c, alpha);
                continue;
            }
            let left = (r.x + rad).clamp(v.x, end.max(v.x));
            let right = (r.x + r.w - rad).clamp(left, end.max(left));
            for x in (v.x..left).chain(right..end) {
                let a = alpha * rr_cover(r, rad, x, y) / 16;
                if a > 0 {
                    let i = (y * self.w + x) as usize;
                    self.px[i] = if a >= 255 { c } else { blend(self.px[i], c, a) };
                }
            }
            self.run(y, left, right, c, alpha);
        }
    }

    /// A rounded outline of width 1.
    pub fn round_outline(&mut self, r: Rect, rad: i32, c: u32, alpha: u32) {
        let _shape = crate::timing::shape();
        let inner = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
        let v = r.intersect(&self.clip);
        let end = v.x + v.w;
        for y in v.y..v.y + v.h {
            let corner = y < r.y + rad || y >= r.y + r.h - rad;
            let edge = y == r.y || y == r.y + r.h - 1;
            // Between the corners a row is all line, or none of it.
            let wide = if corner || edge { rad.max(1) } else { 1 };
            let left = (r.x + wide).clamp(v.x, end.max(v.x));
            let right = (r.x + r.w - wide).clamp(left, end.max(left));
            let cover =
                |x| rr_cover(r, rad, x, y).saturating_sub(rr_cover(inner, (rad - 1).max(0), x, y));
            for x in (v.x..left).chain(right..end) {
                self.mix(x, y, c, alpha * cover(x) / 16);
            }
            if edge && left < right {
                self.run(y, left, right, c, alpha * cover(left) / 16);
            }
        }
    }

    /// A soft shadow around `r` (drawn before the shape itself). Only the
    /// band outside `r` is touched.
    pub fn shadow(&mut self, r: Rect, rad: i32, spread: i32, dy: i32, strength: u32) {
        let _shadow = crate::timing::within(crate::timing::Part::Shadow);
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
        let (sx, sy, end) = (r.x, r.y + dy, v.x + v.w);
        // How dark it is at each distance from the shape.
        let dark: Vec<u32> = (0..=spread)
            .map(|d| {
                let t = (spread - d) as u32;
                strength * t * t / (spread * spread) as u32
            })
            .collect();
        let at = |d: i32| dark.get(d.max(0) as usize).copied().unwrap_or(0);
        for y in v.y..v.y + v.h {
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
            // Straight above, below: the whole run is as far.
            let from = (sx + rad).clamp(v.x, end);
            let to = (sx + r.w - rad).clamp(from, end);
            let (left, right) = if left < right {
                (left, right)
            } else {
                (from, from)
            };
            let a = at(dyy - rad);
            self.run(y, from, to.min(left), 0, a);
            self.run(y, from.max(right), to, 0, a);
            // The root goes along with x: no division.
            let mut root = dyy;
            for x in (v.x..from.min(left)).chain(to.max(right)..end) {
                let dx = if x < sx + rad {
                    sx + rad - x
                } else {
                    x - (sx + r.w - rad - 1)
                };
                let q = dx * dx + dyy * dyy;
                while root * root > q {
                    root -= 1;
                }
                while (root + 1) * (root + 1) <= q {
                    root += 1;
                }
                let a = at(root - rad);
                if a > 0 {
                    let i = (y * self.w + x) as usize;
                    self.px[i] = if a >= 255 { 0 } else { blend(self.px[i], 0, a) };
                }
            }
        }
    }

    /// A filled circle.
    pub fn disc(&mut self, cx: i32, cy: i32, rad: i32, c: u32, alpha: u32) {
        let _shape = crate::timing::shape();
        self.round_rect(
            Rect::new(cx - rad, cy - rad, rad * 2, rad * 2),
            rad,
            c,
            alpha,
        );
    }

    /// A ring of the given thickness, blended at `alpha`. Pixels for which
    /// `gap(dx, dy)` is true are left out (for open rings).
    #[allow(clippy::too_many_arguments)]
    pub fn ring(
        &mut self,
        cx: i32,
        cy: i32,
        rad: i32,
        thick: i32,
        c: u32,
        alpha: u32,
        gap: impl Fn(i32, i32) -> bool,
    ) {
        let (o2, i2) = (rad * 4, (rad - thick) * 4);
        let (near, far) = ((rad - thick - 1).max(0).pow(2), (rad + 1).pow(2));
        let v =
            Rect::new(cx - rad - 1, cy - rad - 1, rad * 2 + 3, rad * 2 + 3).intersect(&self.clip);
        for y in v.y..v.y + v.h {
            for x in v.x..v.x + v.w {
                let d0 = (x - cx).pow(2) + (y - cy).pow(2);
                if d0 < near || d0 > far || gap(x - cx, y - cy) {
                    continue;
                }
                let mut n = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let qx = (x - cx) * 4 + sx - 2 + 1;
                        let qy = (y - cy) * 4 + sy - 2 + 1;
                        let d = qx * qx + qy * qy;
                        if d <= o2 * o2 && d >= i2 * i2 {
                            n += 1;
                        }
                    }
                }
                self.mix(x, y, c, alpha * n / 16);
            }
        }
    }

    /// A straight line of width `w` (anti-aliased by sub-sampling).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, w: i32, c: u32) {
        let _shape = crate::timing::shape();
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1);
        let half = w * 4 / 2;
        let bx = x0.min(x1) - w;
        let by = y0.min(y1) - w;
        for y in by..=y0.max(y1) + w {
            for x in bx..=x0.max(x1) + w {
                let mut n = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = (x - x0) * 4 + sx - 1;
                        let py = (y - y0) * 4 + sy - 1;
                        // Projection onto the segment, clamped.
                        let t = ((px * dx + py * dy) * 1024 / (len2 * 4)).clamp(0, 1024);
                        let qx = px - dx * 4 * t / 1024;
                        let qy = py - dy * 4 * t / 1024;
                        if qx * qx + qy * qy <= half * half {
                            n += 1;
                        }
                    }
                }
                self.mix(x, y, c, 255 * n / 16);
            }
        }
    }

    /// A measured line through `pts` (in 1/16 pixel, x rising), 2.2 pixels
    /// wide inside a faint wider one; with `floor`, a tint down to that row.
    /// The cost follows its length, not the area it crosses.
    pub fn curve(&mut self, pts: &[(i32, i32)], c: u32, halo: bool, floor: Option<i32>) {
        let _shape = crate::timing::shape();
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
            return;
        };
        const HALF: i32 = 18;
        const HALO: i32 = 56;
        let reach = if halo { HALO } else { HALF } + 8;
        let clip = self.clip;
        let from = ((first.0 - reach) >> 4).max(clip.x);
        let to = ((last.0 + reach) >> 4).min(clip.x + clip.w - 1);
        for x in from..=to {
            let cx = x * 16 + 8;
            let near = pts
                .windows(2)
                .filter(|p| p[1].0 >= cx - reach && p[0].0 <= cx + reach);
            // The rows the line has near this column.
            let on = |p: &[(i32, i32)], at: i32| {
                let at = at.clamp(p[0].0, p[1].0);
                p[0].1 + (p[1].1 - p[0].1) * (at - p[0].0) / (p[1].0 - p[0].0).max(1)
            };
            let (mut top, mut bottom) = (i32::MAX, i32::MIN);
            for p in near.clone() {
                for y in [on(p, cx - reach), on(p, cx + reach)] {
                    top = top.min(y);
                    bottom = bottom.max(y);
                }
                if let Some(floor) = floor
                    && (p[0].0..p[1].0).contains(&cx)
                {
                    let y = on(p, cx) >> 4;
                    self.shade(Rect::new(x, y, 1, floor - y), c, 33);
                }
            }
            if top > bottom {
                continue;
            }
            let y0 = ((top - reach) >> 4).max(clip.y);
            let y1 = ((bottom + reach) >> 4).min(clip.y + clip.h - 1);
            for y in y0..=y1 {
                let cy = y * 16 + 8;
                let away = |p: &[(i32, i32)]| {
                    let (dx, dy) = ((p[1].0 - p[0].0) as i64, (p[1].1 - p[0].1) as i64);
                    let (qx, qy) = ((cx - p[0].0) as i64, (cy - p[0].1) as i64);
                    let len = (dx * dx + dy * dy).max(1);
                    let t = (qx * dx + qy * dy).clamp(0, len);
                    let (ex, ey) = (qx - dx * t / len, qy - dy * t / len);
                    ex * ex + ey * ey
                };
                let d = near.clone().map(away).min().unwrap_or(i64::MAX);
                if d > (reach as i64).pow(2) {
                    continue;
                }
                let d = isqrt(d as u32) as i32;
                let cover = |half: i32| ((half + 8 - d) * 255 / 16).clamp(0, 255) as u32;
                let soft = if halo { cover(HALO) * 16 / 100 } else { 0 };
                self.mix(x, y, c, cover(HALF).max(soft));
            }
        }
    }

    /// A filled polygon (even-odd rule), smoothed with 4 x 4 sub-samples
    /// like the other shapes. `pts` are in 1/16 pixel, so a shape keeps its
    /// proportions at any size; `paint(x, y)` gives each pixel's colour.
    pub fn polygon(&mut self, pts: &[(i32, i32)], paint: impl Fn(i32, i32) -> u32) {
        let _shape = crate::timing::shape();
        if pts.len() < 3 {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for &(x, y) in pts {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let (px, py) = (x0.div_euclid(16), y0.div_euclid(16));
        let area = Rect::new(
            px,
            py,
            (x1 + 15).div_euclid(16) - px + 1,
            (y1 + 15).div_euclid(16) - py + 1,
        )
        .intersect(&self.clip);
        if area.is_empty() {
            return;
        }
        let mut cover = alloc::vec![0u8; area.w as usize];
        let mut xs = alloc::vec::Vec::new();
        for row in area.y..area.y + area.h {
            cover.fill(0);
            for sy in 0..4 {
                // Where the edges cross this sub-row's centre (1/16 pixel).
                let yy = row * 16 + sy * 4 + 2;
                xs.clear();
                for (i, &(ax, ay)) in pts.iter().enumerate() {
                    let (bx, by) = pts[(i + 1) % pts.len()];
                    if (ay <= yy && yy < by) || (by <= yy && yy < ay) {
                        xs.push(ax + (yy - ay) * (bx - ax) / (by - ay));
                    }
                }
                xs.sort_unstable();
                for &[a, b] in xs.as_chunks::<2>().0 {
                    // Sub-columns whose centre (s * 4 + 2) is inside.
                    for s in (a + 1).div_euclid(4)..(b + 1).div_euclid(4) {
                        let i = s.div_euclid(4) - area.x;
                        if (0..area.w).contains(&i) {
                            cover[i as usize] += 1;
                        }
                    }
                }
            }
            for (i, &n) in cover.iter().enumerate() {
                if n > 0 {
                    let x = area.x + i as i32;
                    self.mix(x, row, paint(x, row), 255 * u32::from(n.min(16)) / 16);
                }
            }
        }
    }
}

impl Canvas {
    /// Frosted glass: inside the rounded rectangle `r`, show `src` (a
    /// blurred copy of what is behind, same size as self) tinted with `tint`
    /// at `alpha`.
    pub fn glass(&mut self, r: Rect, rad: i32, src: &Canvas, tint: u32, alpha: u32) {
        let _glass = crate::timing::within(crate::timing::Part::Glass);
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        let v = r.intersect(&self.clip);
        for y in v.y..v.y + v.h {
            let corner_row = y < r.y + rad || y >= r.y + r.h - rad;
            for x in v.x..v.x + v.w {
                let i = (y * self.w + x) as usize;
                let c = blend(src.px[i], tint, alpha);
                let edge = corner_row && (x < r.x + rad || x >= r.x + r.w - rad);
                if edge {
                    let cov = rr_cover(r, rad, x, y);
                    if cov > 0 {
                        self.px[i] = blend(self.px[i], c, 255 * cov / 16);
                    }
                } else {
                    self.px[i] = c;
                }
            }
        }
    }

    /// Box-blur the whole canvas (`passes` x `radius`), using `tmp` (same
    /// size) as scratch space. Three passes look close to a Gaussian.
    pub fn blur(&mut self, tmp: &mut Canvas, radius: i32, passes: u32) {
        let _glass = crate::timing::within(crate::timing::Part::Glass);
        for _ in 0..passes {
            blur_rows(self.px, tmp.px, self.w, self.h, radius);
            blur_columns(tmp.px, self.px, self.w, self.h, radius);
        }
    }
}

/// One box-blur pass over the rows of `src`, into `dst`.
fn blur_rows(src: &[u32], dst: &mut [u32], w: i32, h: i32, r: i32) {
    let n = (2 * r + 1) as u32;
    for y in 0..h {
        let line = (y * w) as usize..((y + 1) * w) as usize;
        let (from, to) = (&src[line.clone()], &mut dst[line]);
        let at = |k: i32| from[k.clamp(0, w - 1) as usize];
        let mut sum = [0u32; 3];
        for k in -r..=r {
            slide(&mut sum, at(k), 0);
        }
        for k in 0..w {
            to[k as usize] = mean(&sum, n);
            slide(&mut sum, at(k + r + 1), at(k - r));
        }
    }
}

/// The same over the columns, all of them at once and a row at a time: down
/// one column after another, every point is in another page of memory.
fn blur_columns(src: &[u32], dst: &mut [u32], w: i32, h: i32, r: i32) {
    let n = (2 * r + 1) as u32;
    let row = |y: i32| {
        let at = (y.clamp(0, h - 1) * w) as usize;
        &src[at..at + w as usize]
    };
    let mut sums = alloc::vec![[0u32; 3]; w as usize];
    for k in -r..=r {
        for (sum, &c) in sums.iter_mut().zip(row(k)) {
            slide(sum, c, 0);
        }
    }
    for y in 0..h {
        let to = &mut dst[(y * w) as usize..((y + 1) * w) as usize];
        let ends = row(y + r + 1).iter().zip(row(y - r));
        for ((d, sum), (&inn, &out)) in to.iter_mut().zip(&mut sums).zip(ends) {
            *d = mean(sum, n);
            slide(sum, inn, out);
        }
    }
}

/// The sums of red, green and blue, with `inn` and without `out`.
#[inline]
fn slide(sum: &mut [u32; 3], inn: u32, out: u32) {
    for (s, shift) in sum.iter_mut().zip([16, 8, 0]) {
        *s = *s + (inn >> shift & 0xFF) - (out >> shift & 0xFF);
    }
}

#[inline]
fn mean(sum: &[u32; 3], n: u32) -> u32 {
    (sum[0] / n) << 16 | (sum[1] / n) << 8 | (sum[2] / n)
}

/// Integer square root.
pub fn isqrt(v: u32) -> u32 {
    if v < 2 {
        return v;
    }
    let mut x = v;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}
