// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The Sefar icon: a copper figure with its arms up on a light rounded tile
//! (`docs/design/sefar/sefar-icon.svg`), still or in its loading animation
//! (`docs/design/sefar/sefar-icon-loading.svg`): the tile pops in, the
//! figure is built (head, legs, body, arms, then the stripe across the
//! head), then it breathes and waves. Shapes, colours and timings are the
//! files' own (the user's, 2026-12-13).
//!
//! Integers only: the kernel draws the animation on the boot screen, where
//! there is no floating point, and the desktop draws the still icon through
//! the GUI library with the same code. Every shape is smoothed by the
//! distance of the pixel's centre to its edge (a one-pixel ramp), so the
//! icon stays sharp at any size. Tested on the host (`cargo test`); `cargo
//! run --example frames -- DIR` writes frames of the animation to look at.
#![no_std]

#[cfg(test)]
extern crate std;

/// Shared desktop pointer mask for software and hardware planes.
pub const CURSOR: [&[u8; 12]; 18] = [
    b"#...........",
    b"##..........",
    b"#o#.........",
    b"#oo#........",
    b"#ooo#.......",
    b"#oooo#......",
    b"#ooooo#.....",
    b"#oooooo#....",
    b"#ooooooo#...",
    b"#oooooooo#..",
    b"#ooooooooo#.",
    b"#oooooo#####",
    b"#ooo#oo#....",
    b"#oo#.#oo#...",
    b"#o#..#oo#...",
    b"##....#oo#..",
    b"......#oo#..",
    b".......##...",
];

/// The tile's colour, and the stripe's across the head.
pub const TILE: u32 = 0xF6_F8_FB;
/// The figure's copper.
pub const COPPER: u32 = 0xD9_82_4F;

/// Milliseconds of the build-up (the tile, then the figure).
pub const INTRO_MS: u64 = 2400;
/// Milliseconds of one turn of the loop that follows it.
pub const LOOP_MS: u64 = 6000;

/// The figure's box in the tile, in thousandths of a design unit (the tile
/// is 200 units across, as in the SVG files): left, top, width, height.
pub const FIGURE: (i32, i32, i32, i32) = (65_290, 52_520, 69_420, 106_470);

/// One moment of the icon. Lengths are in thousandths of a design unit,
/// opacities 0..=256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pose {
    /// The tile's size in thousandths: it pops in (0, then 1080, then 1000).
    pub scale: i32,
    pub head: i32,
    /// How far the head is moved down (up if negative).
    pub head_dy: i32,
    pub body: i32,
    pub body_dy: i32,
    pub arms: i32,
    /// The left arm's turn about its shoulder in tenths of a degree,
    /// clockwise on the screen; the right arm turns the other way.
    pub arm_turn: i32,
    /// How much of each leg, and of the stripe across the head, is drawn
    /// (each is about 40 units long).
    pub legs: i32,
    pub stripe: i32,
    /// The pulse ring and the faint halo: radius and opacity.
    pub ring: (i32, i32),
    pub halo: (i32, i32),
}

impl Pose {
    /// The still icon (`sefar-icon.svg`), which is also the loop at rest.
    pub const STILL: Pose = Pose {
        scale: 1000,
        head: 256,
        head_dy: 0,
        body: 256,
        body_dy: 0,
        arms: 256,
        arm_turn: 0,
        legs: 40_000,
        stripe: 40_000,
        ring: (40_000, 0),
        halo: (74_000, 0),
    };

    /// The tile alone, at full size: what `draw_on_tile` draws on.
    pub const TILE: Pose = Pose {
        head: 0,
        body: 0,
        arms: 0,
        legs: 0,
        stripe: 0,
        ..Pose::STILL
    };
}

/// A cubic-bezier timing curve (an SVG keySpline): its two inner control
/// points, in thousandths.
#[derive(Clone, Copy)]
struct Ease(i64, i64, i64, i64);

/// The tile overshooting as it pops in, then settling.
const POP: Ease = Ease(200, 800, 300, 1000);
const SETTLE: Ease = Ease(400, 0, 600, 1000);
/// The arms lifting.
const LIFT: Ease = Ease(300, 0, 200, 1000);
/// Every step of the loop.
const SWAY: Ease = Ease(400, 0, 200, 1000);

impl Ease {
    /// The curve's value (0..=4096) where its time is `x` (0..=4096).
    fn at(self, x: i64) -> i64 {
        if x <= 0 {
            return 0;
        }
        if x >= 4096 {
            return 4096;
        }
        // The curve's parameter where its time is `x`, by halving.
        let (mut lo, mut hi) = (0, 4096);
        for _ in 0..13 {
            let mid = (lo + hi) / 2;
            if bezier(self.0, self.2, mid) < x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        bezier(self.1, self.3, (lo + hi) / 2)
    }
}

/// One coordinate of a cubic bezier from 0 to 1 whose inner control values
/// are `a` and `b` (thousandths), at `s` (0..=4096); 0..=4096.
fn bezier(a: i64, b: i64, s: i64) -> i64 {
    let n = 4096 - s;
    let t1 = 3 * n * n / 4096 * s / 4096 * a / 1000;
    let t2 = 3 * n * s / 4096 * s / 4096 * b / 1000;
    let t3 = s * s / 4096 * s / 4096;
    t1 + t2 + t3
}

/// An SVG animation's value `t` ms in: from `begin`, lasting `dur`, through
/// `keys` (when, in ten-thousandths of `dur`; value), each step along its
/// curve in `eases` (one for all, one per step, or none: straight). Before
/// it the first value, after it the last (`fill="freeze"`).
fn keyed(t: i64, begin: i64, dur: i64, keys: &[(i64, i64)], eases: &[Ease]) -> i64 {
    let f = if t <= begin {
        0
    } else if t >= begin + dur {
        10_000
    } else {
        (t - begin) * 10_000 / dur
    };
    let (first, last) = (keys[0], keys[keys.len() - 1]);
    if f <= first.0 {
        return first.1;
    }
    if f >= last.0 {
        return last.1;
    }
    let mut i = 0;
    while i + 2 < keys.len() && keys[i + 1].0 <= f {
        i += 1;
    }
    let ((t0, v0), (t1, v1)) = (keys[i], keys[i + 1]);
    let x = if t1 > t0 {
        ((f - t0) * 4096 / (t1 - t0)).clamp(0, 4096)
    } else {
        4096
    };
    let y = match eases {
        [] => x,
        [e] => e.at(x),
        es => es[i].at(x),
    };
    v0 + (v1 - v0) * y / 4096
}

/// The loading animation `ms` after it starts: `INTRO_MS` of build-up, then
/// a loop of `LOOP_MS` for as long as it is shown.
pub fn loading(ms: u64) -> Pose {
    if ms >= INTRO_MS {
        return looping(((ms - INTRO_MS) % LOOP_MS) as i64);
    }
    let t = ms as i64;
    let k =
        |begin, dur, keys: &[(i64, i64)], eases: &[Ease]| keyed(t, begin, dur, keys, eases) as i32;
    Pose {
        scale: k(
            0,
            600,
            &[(0, 0), (7000, 1080), (10_000, 1000)],
            &[POP, SETTLE],
        ),
        // The head drops in with a small bounce.
        head: k(350, 200, &[(0, 0), (10_000, 256)], &[]),
        head_dy: k(
            350,
            550,
            &[(0, -70_000), (6000, 5000), (8200, -2000), (10_000, 0)],
            &[],
        ),
        // The legs are drawn from the hips, then the body rises.
        legs: 40_000 - k(550, 350, &[(0, 40_000), (10_000, 0)], &[]),
        body: k(700, 300, &[(0, 0), (10_000, 256)], &[]),
        body_dy: k(700, 300, &[(0, 10_000), (10_000, 0)], &[]),
        // The arms hang down, then lift past the top and settle.
        arms: if t >= 900 { 256 } else { 0 },
        arm_turn: k(
            1000,
            700,
            &[(0, -960), (7500, 80), (10_000, 0)],
            &[LIFT, SETTLE],
        ),
        // The ring pulses out once; the stripe is drawn last.
        ring: (
            k(1500, 900, &[(0, 40_000), (10_000, 95_000)], &[]),
            k(1500, 900, &[(0, 0), (5000, 154), (10_000, 0)], &[]),
        ),
        stripe: 40_000 - k(1750, 350, &[(0, 40_000), (10_000, 0)], &[]),
        halo: (74_000, 0),
    }
}

/// One turn of the loop, `t` ms into it: the halo breathes, the arms sway,
/// go out to the sides and come back up, the head hops, and the ring pulses.
fn looping(t: i64) -> Pose {
    let k = |keys: &[(i64, i64)]| keyed(t, 0, LOOP_MS as i64, keys, &[SWAY]) as i32;
    Pose {
        arm_turn: k(&[
            (0, 0),
            (1667, -70),
            (3333, 0),
            (5000, -620),
            (5833, -620),
            (6750, 80),
            (7083, 0),
            (10_000, 0),
        ]),
        head_dy: k(&[
            (0, 0),
            (1667, -2000),
            (3333, 0),
            (6583, 0),
            (6867, -7000),
            (7250, 1000),
            (7500, 0),
            (10_000, 0),
        ]),
        ring: (
            k(&[
                (0, 40_000),
                (6667, 40_000),
                (8167, 95_000),
                (10_000, 95_000),
            ]),
            k(&[(0, 0), (6667, 0), (7333, 154), (8167, 0), (10_000, 0)]),
        ),
        halo: (
            k(&[
                (0, 74_000),
                (1667, 84_000),
                (3333, 74_000),
                (10_000, 74_000),
            ]),
            k(&[(0, 0), (1667, 46), (3333, 0), (10_000, 0)]),
        ),
        ..Pose::STILL
    }
}

/// Where the icon is drawn: pixels 0xRRGGBB, `stride` of them to a row, and
/// only inside `clip` (left, top, right, bottom; right and bottom excluded).
pub struct Surface<'a> {
    pub px: &'a mut [u32],
    pub stride: usize,
    pub clip: (i32, i32, i32, i32),
}

/// A rectangle of pixels drawn: left, top, right, bottom (right and bottom
/// excluded); all zero if none.
pub type Painted = (i32, i32, i32, i32);

/// Draw the icon in the square at (x, y), `size` pixels a side: the tile
/// with the figure on it, or (`tile` false) the figure alone, on what is
/// there already. Returns where it drew.
pub fn draw(s: &mut Surface, x: i32, y: i32, size: i32, pose: &Pose, tile: bool) -> Painted {
    if size <= 0 || s.stride == 0 {
        return (0, 0, 0, 0);
    }
    let g = Shapes::new(x, y, size, pose);
    let area = if tile { g.tile_box } else { Area::EMPTY };
    paint(s, &g, area.union(g.figure_box()), tile, tile)
}

/// The same as `draw` with the tile, drawn on a tile already there (drawn
/// with `Pose::TILE`): only the rings and the figure, which is much less
/// work when frame after frame only they move. `pose` must be at full size
/// (`scale` 1000). Returns where it drew.
pub fn draw_on_tile(s: &mut Surface, x: i32, y: i32, size: i32, pose: &Pose) -> Painted {
    if size <= 0 || s.stride == 0 {
        return (0, 0, 0, 0);
    }
    let g = Shapes::new(x, y, size, pose);
    let mut area = g.figure_box();
    for (ring, b) in [(&g.ring, g.ring_box), (&g.halo, g.halo_box)] {
        if ring.alpha > 0 {
            area = area.union(b);
        }
    }
    paint(s, &g, area, false, true)
}

/// Draw `area` (clipped): the tile if `fill`, the rings (on the tile) if
/// `rings`, and the figure.
fn paint(s: &mut Surface, g: &Shapes, area: Area, fill: bool, rings: bool) -> Painted {
    let rows = (s.px.len() / s.stride) as i32;
    let (x0, y0) = (area.0.max(s.clip.0).max(0), area.1.max(s.clip.1).max(0));
    let x1 = area.2.min(s.clip.2).min(s.stride as i32);
    let y1 = area.3.min(s.clip.3).min(rows);
    if x0 >= x1 || y0 >= y1 {
        return (0, 0, 0, 0);
    }
    for py in y0..y1 {
        let row = py as usize * s.stride;
        let cy = i64::from(py) * 16 + 8;
        for px in x0..x1 {
            let cx = i64::from(px) * 16 + 8;
            let at = row + px as usize;
            let mut c = s.px[at];
            if rings {
                let ring = g.ring.alpha > 0 && g.ring_box.has(px, py);
                let halo = g.halo.alpha > 0 && g.halo_box.has(px, py);
                if fill || ring || halo {
                    let inside = g.tile_cover(cx, cy);
                    if fill {
                        c = mix(c, TILE, inside);
                    }
                    for (r, here) in [(&g.ring, ring), (&g.halo, halo)] {
                        if here {
                            let a = r.cover(cx, cy) * r.alpha / 256 * inside / 256;
                            c = mix(c, COPPER, a);
                        }
                    }
                }
            }
            if g.legs > 0 && g.legs_box.has(px, py) {
                let d2 = g.leg[0].d2(cx, cy).min(g.leg[1].d2(cx, cy));
                c = mix(c, COPPER, cover(d2, g.limb));
            }
            if g.body > 0 && g.body_box.has(px, py) {
                c = mix(c, COPPER, g.body_cover(cx, cy) * g.body / 256);
            }
            if g.arms > 0 && g.arms_box.has(px, py) {
                let mut d2 = i64::MAX;
                for (k, b) in g.arm_box.iter().enumerate() {
                    if b.has(px, py) {
                        let segs = &g.arm[k * ARM_STEPS..(k + 1) * ARM_STEPS];
                        for seg in segs {
                            d2 = d2.min(seg.d2(cx, cy));
                        }
                    }
                }
                c = mix(c, COPPER, cover(d2, g.limb) * g.arms / 256);
            }
            if g.head > 0 && g.head_box.has(px, py) {
                let (dx, dy) = (cx - g.head_c.0, cy - g.head_c.1);
                c = mix(c, COPPER, cover(dx * dx + dy * dy, g.head_r) * g.head / 256);
                if g.stripe_on && g.stripe_box.has(px, py) {
                    let a = cover(g.stripe.d2(cx, cy), g.stripe_r) * g.head / 256;
                    c = mix(c, if rings { TILE } else { 0x1E_14_10 }, a);
                }
            }
            s.px[at] = c;
        }
    }
    (x0, y0, x1, y1)
}

/// Where a screen of `w` by `h` shows the icon while the computer starts:
/// (x, y, size, the first line below the name). Sefar Boot and the kernel's
/// splash both ask here, so that one follows the other without a jump. The
/// name is centred between the icon and that line.
pub fn boot_place(w: i32, h: i32) -> (i32, i32, i32, i32) {
    let size = (w / 10).clamp(80, 176);
    let y = h * 2 / 5 - size / 2;
    ((w - size) / 2, y, size, y + size + size / 3 + 24)
}

/// The square in which `draw` puts the figure alone `h` pixels high with
/// its top-left corner at (x, y): (x, y, size) to give `draw`.
pub fn figure_square(x: i32, y: i32, h: i32) -> (i32, i32, i32) {
    let size = (i64::from(h) * 200_000 / i64::from(FIGURE.3)) as i32;
    let left = (i64::from(FIGURE.0) * i64::from(size) / 200_000) as i32;
    let top = (i64::from(FIGURE.1) * i64::from(size) / 200_000) as i32;
    (x - left, y - top, size)
}

/// The figure's width when it is `h` pixels high.
pub fn figure_width(h: i32) -> i32 {
    (i64::from(h) * i64::from(FIGURE.2) / i64::from(FIGURE.3)) as i32
}

/// Pixels from `.0, .1` to `.2, .3` (excluded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area(i32, i32, i32, i32);

impl Area {
    const EMPTY: Area = Area(i32::MAX, i32::MAX, i32::MIN, i32::MIN);

    /// Around points in 1/16 pixel, `r` (1/16 pixel) and a pixel more.
    fn around(pts: &[(i64, i64)], r: i64) -> Area {
        let mut b = Area::EMPTY;
        for &(x, y) in pts {
            b = b.union(Area(
                ((x - r) >> 4) as i32 - 1,
                ((y - r) >> 4) as i32 - 1,
                ((x + r) >> 4) as i32 + 2,
                ((y + r) >> 4) as i32 + 2,
            ));
        }
        b
    }

    fn union(self, o: Area) -> Area {
        Area(
            self.0.min(o.0),
            self.1.min(o.1),
            self.2.max(o.2),
            self.3.max(o.3),
        )
    }

    fn has(self, x: i32, y: i32) -> bool {
        x >= self.0 && x < self.2 && y >= self.1 && y < self.3
    }
}

/// A straight piece of a limb, in 1/16 pixel.
#[derive(Clone, Copy, Default)]
struct Seg {
    ax: i64,
    ay: i64,
    dx: i64,
    dy: i64,
    len2: i64,
    /// 2^40 / len2, so a point's place along it needs no division.
    inv: i64,
}

impl Seg {
    fn new(a: (i64, i64), b: (i64, i64)) -> Seg {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        Seg {
            ax: a.0,
            ay: a.1,
            dx,
            dy,
            len2,
            inv: if len2 > 0 { (1 << 40) / len2 } else { 0 },
        }
    }

    /// The squared distance from (x, y) to the piece.
    fn d2(&self, x: i64, y: i64) -> i64 {
        let (vx, vy) = (x - self.ax, y - self.ay);
        let dot = vx * self.dx + vy * self.dy;
        let (cx, cy) = if dot <= 0 || self.len2 == 0 {
            (0, 0)
        } else if dot >= self.len2 {
            (self.dx, self.dy)
        } else {
            let t = (dot * self.inv) >> 20;
            ((self.dx * t) >> 20, (self.dy * t) >> 20)
        };
        let (ex, ey) = (vx - cx, vy - cy);
        ex * ex + ey * ey
    }
}

/// A ring: centre, radius and half its stroke (1/16 pixel), opacity.
#[derive(Clone, Copy)]
struct Ring {
    c: (i64, i64),
    r: i64,
    half: i64,
    alpha: i64,
}

impl Ring {
    fn cover(&self, x: i64, y: i64) -> i64 {
        let (dx, dy) = (x - self.c.0, y - self.c.1);
        let d2 = dx * dx + dy * dy;
        let w = self.half.max(8);
        let (lo, hi) = (self.r - w - 8, self.r + w + 8);
        if (lo > 0 && d2 <= lo * lo) || d2 >= hi * hi {
            return 0;
        }
        cover_at((isqrt(d2) - self.r).abs(), self.half)
    }
}

/// An edge of the body (convex), with its outward normal (2^14 long).
#[derive(Clone, Copy, Default)]
struct Edge {
    ax: i64,
    ay: i64,
    nx: i64,
    ny: i64,
}

/// Pieces of the arms' curves, and of the body's top.
const ARM_STEPS: usize = 8;
const TOP_STEPS: usize = 6;

/// Every shape of one pose, placed in pixels (1/16 pixel).
struct Shapes {
    tile_c: (i64, i64),
    tile_half: i64,
    tile_r: i64,
    tile_box: Area,
    ring: Ring,
    ring_box: Area,
    halo: Ring,
    halo_box: Area,
    /// Half the thickness of the legs and the arms.
    limb: i64,
    legs: i64,
    leg: [Seg; 2],
    legs_box: Area,
    body: i64,
    edges: [Edge; TOP_STEPS + 3],
    body_box: Area,
    arms: i64,
    arm: [Seg; 2 * ARM_STEPS],
    /// Around each arm, and around both.
    arm_box: [Area; 2],
    arms_box: Area,
    head: i64,
    head_c: (i64, i64),
    head_r: i64,
    head_box: Area,
    stripe_on: bool,
    stripe: Seg,
    stripe_r: i64,
    stripe_box: Area,
}

impl Shapes {
    fn new(x: i32, y: i32, size: i32, p: &Pose) -> Shapes {
        let scale = i64::from(p.scale.max(0));
        let unit = i64::from(size) * 16;
        let (x16, y16) = (i64::from(x) * 16, i64::from(y) * 16);
        // Design units (thousandths) to pixels: the tile's pop is about its
        // centre (100, 100).
        let pop = |v: i64| 100_000 + (v - 100_000) * scale / 1000;
        let at = |(u, v): (i64, i64)| {
            (
                x16 + (pop(u) * unit + 100_000) / 200_000,
                y16 + (pop(v) * unit + 100_000) / 200_000,
            )
        };
        let len = |l: i64| l * scale / 1000 * unit / 200_000;
        // The figure is drawn at 78% about (100, 104), as in the files.
        let fig = |(u, v): (i64, i64)| {
            at((
                100_000 + (u - 100_000) * 78 / 100,
                104_000 + (v - 100_000) * 78 / 100,
            ))
        };
        let flen = |l: i64| len(l * 78 / 100);

        let tile_c = at((100_000, 100_000));
        let tile_half = len(100_000);
        let tile_box = Area::around(&[tile_c], tile_half);
        let ring_at = |(r, a): (i32, i32), stroke: i64| {
            let ring = Ring {
                c: at((100_000, 104_000)),
                r: len(i64::from(r)),
                half: len(stroke),
                alpha: i64::from(a),
            };
            (ring, Area::around(&[ring.c], ring.r + ring.half))
        };
        let (ring, ring_box) = ring_at(p.ring, 1000);
        let (halo, halo_box) = ring_at(p.halo, 750);

        // The legs, drawn from the hips down as far as `p.legs`.
        let limb = flen(4500);
        let leg_len = 38_471;
        let shown = i64::from(p.legs).clamp(0, leg_len);
        let leg_at = |hip: (i64, i64), foot: (i64, i64)| {
            let end = (
                hip.0 + (foot.0 - hip.0) * shown / leg_len,
                hip.1 + (foot.1 - hip.1) * shown / leg_len,
            );
            (fig(hip), fig(end))
        };
        let (l0, l1) = leg_at((95_000, 128_000), (89_000, 166_000));
        let (r0, r1) = leg_at((105_000, 128_000), (111_000, 166_000));
        let leg = [Seg::new(l0, l1), Seg::new(r0, r1)];
        let legs_box = Area::around(&[l0, l1, r0, r1], limb);

        // The body: its top a gentle curve, its sides narrowing down.
        let dy = i64::from(p.body_dy);
        let mut pts = [(0, 0); TOP_STEPS + 3];
        for (i, pt) in pts.iter_mut().take(TOP_STEPS + 1).enumerate() {
            let q = quad(
                (86_000, 84_000 + dy),
                (100_000, 79_000 + dy),
                (114_000, 84_000 + dy),
                i as i64,
                TOP_STEPS as i64,
            );
            *pt = fig(q);
        }
        pts[TOP_STEPS + 1] = fig((109_000, 130_000 + dy));
        pts[TOP_STEPS + 2] = fig((91_000, 130_000 + dy));
        let edges = outward(&pts);
        let body_box = Area::around(&pts, 0);

        // The arms: curves turned about the shoulders.
        let mut arm = [Seg::default(); 2 * ARM_STEPS];
        let mut arm_pts = [(0, 0); 2 * (ARM_STEPS + 1)];
        let sides = [
            (
                (89_000, 90_000),
                (70_000, 82_000),
                (60_000, 58_000),
                i64::from(p.arm_turn),
            ),
            (
                (111_000, 90_000),
                (130_000, 82_000),
                (140_000, 58_000),
                -i64::from(p.arm_turn),
            ),
        ];
        for (k, (shoulder, bend, hand, turn)) in sides.into_iter().enumerate() {
            let (bend, hand) = (
                turn_about(bend, shoulder, turn),
                turn_about(hand, shoulder, turn),
            );
            for i in 0..=ARM_STEPS {
                let q = quad(shoulder, bend, hand, i as i64, ARM_STEPS as i64);
                arm_pts[k * (ARM_STEPS + 1) + i] = fig(q);
            }
            for i in 0..ARM_STEPS {
                let base = k * (ARM_STEPS + 1) + i;
                arm[k * ARM_STEPS + i] = Seg::new(arm_pts[base], arm_pts[base + 1]);
            }
        }
        let arm_box = [
            Area::around(&arm_pts[..=ARM_STEPS], limb),
            Area::around(&arm_pts[ARM_STEPS + 1..], limb),
        ];
        let arms_box = arm_box[0].union(arm_box[1]);

        // The head, and the stripe across it.
        let hy = i64::from(p.head_dy);
        let head_c = fig((100_000, 56_000 + hy));
        let head_r = flen(22_000);
        let head_box = Area::around(&[head_c], head_r);
        let stripe_len = i64::from(p.stripe).clamp(0, 40_000);
        let s0 = fig((80_000, 52_000 + hy));
        let s1 = fig((80_000 + stripe_len, 52_000 + hy));
        let stripe_r = flen(1500);

        Shapes {
            tile_c,
            tile_half,
            tile_r: len(44_000),
            tile_box,
            ring,
            ring_box,
            halo,
            halo_box,
            limb,
            legs: i64::from(p.legs > 0 && scale > 0),
            leg,
            legs_box,
            body: i64::from(p.body).clamp(0, 256) * i64::from(scale > 0),
            edges,
            body_box,
            arms: i64::from(p.arms).clamp(0, 256) * i64::from(scale > 0),
            arm,
            arm_box,
            arms_box,
            head: i64::from(p.head).clamp(0, 256) * i64::from(scale > 0),
            head_c,
            head_r,
            head_box,
            stripe_on: stripe_len > 0,
            stripe: Seg::new(s0, s1),
            stripe_r,
            stripe_box: Area::around(&[s0, s1], stripe_r),
        }
    }

    /// Around the parts of the figure that are shown.
    fn figure_box(&self) -> Area {
        let mut b = Area::EMPTY;
        for (on, part) in [
            (self.legs > 0, self.legs_box),
            (self.body > 0, self.body_box),
            (self.arms > 0, self.arms_box),
            (self.head > 0, self.head_box),
        ] {
            if on {
                b = b.union(part);
            }
        }
        b
    }

    /// The tile (a rounded square) over the pixel centred at (x, y).
    fn tile_cover(&self, x: i64, y: i64) -> i64 {
        let inner = self.tile_half - self.tile_r;
        let qx = (x - self.tile_c.0).abs() - inner;
        let qy = (y - self.tile_c.1).abs() - inner;
        let d = if qx > 0 && qy > 0 {
            let d2 = qx * qx + qy * qy;
            let (lo, hi) = (self.tile_r - 8, self.tile_r + 8);
            if lo > 0 && d2 <= lo * lo {
                return 256;
            }
            if d2 >= hi * hi {
                return 0;
            }
            isqrt(d2) - self.tile_r
        } else {
            qx.max(qy) - self.tile_r
        };
        (8 - d).clamp(0, 16) * 16
    }

    /// The body over the pixel centred at (x, y).
    fn body_cover(&self, x: i64, y: i64) -> i64 {
        let d = self
            .edges
            .iter()
            .map(|e| ((x - e.ax) * e.nx + (y - e.ay) * e.ny) >> 14)
            .max()
            .unwrap_or(0);
        (8 - d).clamp(0, 16) * 16
    }
}

/// The edges of a convex polygon, each with its outward normal.
fn outward(pts: &[(i64, i64); TOP_STEPS + 3]) -> [Edge; TOP_STEPS + 3] {
    let n = pts.len();
    let mut area = 0;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        area += a.0 * b.1 - b.0 * a.1;
    }
    let sign = if area >= 0 { 1 } else { -1 };
    let mut edges = [Edge::default(); TOP_STEPS + 3];
    for (i, e) in edges.iter_mut().enumerate() {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (nx, ny) = ((b.1 - a.1) * sign, -(b.0 - a.0) * sign);
        let l = isqrt(nx * nx + ny * ny).max(1);
        *e = Edge {
            ax: a.0,
            ay: a.1,
            nx: nx * 16384 / l,
            ny: ny * 16384 / l,
        };
    }
    edges
}

/// The point `i / n` along a quadratic bezier.
fn quad(p0: (i64, i64), p1: (i64, i64), p2: (i64, i64), i: i64, n: i64) -> (i64, i64) {
    let (a, b, c) = ((n - i) * (n - i), 2 * (n - i) * i, i * i);
    (
        (a * p0.0 + b * p1.0 + c * p2.0) / (n * n),
        (a * p0.1 + b * p1.1 + c * p2.1) / (n * n),
    )
}

/// `p` turned about `o` by `turn` tenths of a degree, clockwise on the
/// screen (as SVG's `rotate`).
fn turn_about(p: (i64, i64), o: (i64, i64), turn: i64) -> (i64, i64) {
    let (s, c) = (sin(turn), sin(turn + 900));
    let (dx, dy) = (p.0 - o.0, p.1 - o.1);
    (
        o.0 + ((dx * c - dy * s) >> 14),
        o.1 + ((dx * s + dy * c) >> 14),
    )
}

/// sin(d) * 2^14 for d = 0..=90 degrees.
#[rustfmt::skip]
const SIN: [i64; 91] = [
    0, 286, 572, 857, 1143, 1428, 1713, 1997, 2280, 2563,
    2845, 3126, 3406, 3686, 3964, 4240, 4516, 4790, 5063, 5334,
    5604, 5872, 6138, 6402, 6664, 6924, 7182, 7438, 7692, 7943,
    8192, 8438, 8682, 8923, 9162, 9397, 9630, 9860, 10087, 10311,
    10531, 10749, 10963, 11174, 11381, 11585, 11786, 11982, 12176, 12365,
    12551, 12733, 12911, 13085, 13255, 13421, 13583, 13741, 13894, 14044,
    14189, 14330, 14466, 14598, 14726, 14849, 14968, 15082, 15191, 15296,
    15396, 15491, 15582, 15668, 15749, 15826, 15897, 15964, 16026, 16083,
    16135, 16182, 16225, 16262, 16294, 16322, 16344, 16362, 16374, 16382,
    16384,
];

/// sin of `a` tenths of a degree, times 2^14.
fn sin(a: i64) -> i64 {
    let a = a.rem_euclid(3600);
    let (a, neg) = if a >= 1800 {
        (a - 1800, true)
    } else {
        (a, false)
    };
    let a = if a > 900 { 1800 - a } else { a };
    let (i, f) = ((a / 10) as usize, a % 10);
    let v = SIN[i] + (SIN[(i + 1).min(90)] - SIN[i]) * f / 10;
    if neg { -v } else { v }
}

/// How much (0..=256) of a pixel a shape covers whose spine is `sqrt(d2)`
/// from the pixel's centre and which is `r` thick to each side (1/16
/// pixel). The square root is taken only near the edge.
fn cover(d2: i64, r: i64) -> i64 {
    let w = r.max(8);
    let (lo, hi) = (w - 8, w + 8);
    if d2 <= lo * lo {
        return if r < 8 { 256 * r / 8 } else { 256 };
    }
    if d2 >= hi * hi {
        return 0;
    }
    cover_at(isqrt(d2), r)
}

/// The same for a pixel `d` (1/16 pixel) from the spine. A shape thinner
/// than half a pixel is drawn half a pixel thick and faded, so it keeps
/// its weight instead of breaking up.
fn cover_at(d: i64, r: i64) -> i64 {
    let w = r.max(8);
    let full = if r < 8 { 256 * r / 8 } else { 256 };
    (w + 8 - d).clamp(0, 16) * full / 16
}

/// `c` over `under`, `a` of 256.
fn mix(under: u32, c: u32, a: i64) -> u32 {
    if a <= 0 {
        return under;
    }
    if a >= 256 {
        return c;
    }
    let a = a as u32;
    let ch = |shift: u32| {
        let (f, b) = ((c >> shift) & 255, (under >> shift) & 255);
        ((f * a + b * (256 - a)) >> 8) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// The integer square root (rounded down).
fn isqrt(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let mut x = 1i64 << ((64 - n.leading_zeros()).div_ceil(2));
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const BG: u32 = 0x10_14_1C;

    fn picture(size: i32, pose: &Pose, tile: bool) -> Vec<u32> {
        let mut px = vec![BG; (size * size) as usize];
        let mut s = Surface {
            px: &mut px,
            stride: size as usize,
            clip: (0, 0, size, size),
        };
        draw(&mut s, 0, 0, size, pose, tile);
        px
    }

    fn near(a: u32, b: u32, d: i32) -> bool {
        (0..3).all(|k| {
            let (x, y) = ((a >> (k * 8)) & 255, (b >> (k * 8)) & 255);
            (x as i32 - y as i32).abs() <= d
        })
    }

    #[test]
    fn the_loop_rests_on_the_still_icon() {
        assert_eq!(loading(INTRO_MS), Pose::STILL);
        assert_eq!(loading(INTRO_MS + LOOP_MS), Pose::STILL);
        assert_eq!(loading(INTRO_MS + 7 * LOOP_MS), Pose::STILL);
        // The build-up ends where the loop starts.
        let end = loading(INTRO_MS - 1);
        assert_eq!(
            (end.scale, end.head, end.body, end.arms),
            (1000, 256, 256, 256)
        );
        assert_eq!((end.legs, end.stripe, end.arm_turn), (40_000, 40_000, 0));
        assert!(end.ring.1 <= 1);
    }

    #[test]
    fn it_starts_from_nothing() {
        assert!(picture(120, &loading(0), true).iter().all(|&c| c == BG));
        // Then the tile overshoots and settles.
        assert!(loading(420).scale > 1050);
        assert_eq!(loading(700).scale, 1000);
        // The arms hang down before they lift, past the top.
        assert_eq!(loading(950).arm_turn, -960);
        assert!(loading(1520).arm_turn > 50);
    }

    #[test]
    fn the_still_icon_has_its_colours_in_place() {
        let p = picture(200, &Pose::STILL, true);
        let at = |x: usize, y: usize| p[y * 200 + x];
        assert_eq!(at(1, 1), BG, "a corner, outside the round tile");
        assert_eq!(at(30, 170), TILE, "the empty tile");
        assert_eq!(at(100, 74), COPPER, "the head");
        assert_eq!(at(100, 66), TILE, "the stripe across the head");
        assert_eq!(at(100, 112), COPPER, "the body");
        assert_eq!(at(93, 140), COPPER, "the left leg");
        assert_eq!(at(78, 86), COPPER, "the left arm");
        assert_eq!(at(121, 86), COPPER, "the right arm");
        assert_eq!(at(100, 150), TILE, "between the feet");
    }

    #[test]
    fn the_still_icon_is_symmetric() {
        for size in [24, 64, 200] {
            let p = picture(size, &Pose::STILL, true);
            let n = size as usize;
            for y in 0..n {
                for x in 0..n {
                    let (a, b) = (p[y * n + x], p[y * n + n - 1 - x]);
                    assert!(near(a, b, 24), "size {size} at ({x}, {y}): {a:06x} {b:06x}");
                }
            }
        }
    }

    #[test]
    fn the_figure_alone_leaves_the_rest() {
        let (x, y, size) = figure_square(0, 0, 40);
        let w = figure_width(40);
        assert!((25..=27).contains(&w), "{w}");
        let mut px = vec![BG; 64 * 64];
        let mut s = Surface {
            px: &mut px,
            stride: 64,
            clip: (0, 0, 64, 64),
        };
        draw(&mut s, x, y, size, &Pose::STILL, false);
        assert_eq!(px[39 * 64 + 1], BG, "no tile beside the feet");
        assert!(px.contains(&COPPER));
        // Nothing beyond the figure's box (and a pixel of smoothing).
        for yy in 0..64 {
            for xx in 0..64 {
                if xx > w + 1 || yy > 41 {
                    assert_eq!(px[(yy * 64 + xx) as usize], BG, "({xx}, {yy})");
                }
            }
        }
    }

    #[test]
    fn only_the_clip_is_drawn() {
        let mut px = vec![BG; 100 * 100];
        let mut s = Surface {
            px: &mut px,
            stride: 100,
            clip: (10, 20, 50, 60),
        };
        draw(&mut s, 0, 0, 100, &Pose::STILL, true);
        for y in 0..100 {
            for x in 0..100 {
                let inside = (10..50).contains(&x) && (20..60).contains(&y);
                if !inside {
                    assert_eq!(px[y * 100 + x], BG);
                }
            }
        }
        assert!(px.contains(&TILE));
    }

    #[test]
    fn every_frame_stays_in_its_square() {
        // The overshoot (1.08) stays within 5% around the square; nothing
        // breaks at any moment of the animation, at any size.
        for size in [20, 96, 240] {
            let m = size / 20 + 2;
            let n = size + 2 * m;
            for ms in (0..INTRO_MS + LOOP_MS).step_by(50) {
                let mut px = vec![BG; (n * n) as usize];
                let mut s = Surface {
                    px: &mut px,
                    stride: n as usize,
                    clip: (0, 0, n, n),
                };
                draw(&mut s, m, m, size, &loading(ms), true);
                let n = n as usize;
                for i in 0..n {
                    for at in [i, (n - 1) * n + i, i * n, i * n + n - 1] {
                        assert_eq!(px[at], BG, "size {size} at {ms} ms: the border");
                    }
                }
            }
        }
    }

    #[test]
    fn frames_on_the_tile_are_whole_frames() {
        for size in [96, 182] {
            let n = size + 2 * (size / 20 + 2);
            let at = size / 20 + 2;
            let fresh = || vec![BG; (n * n) as usize];
            let mut base = fresh();
            let mut s = Surface {
                px: &mut base,
                stride: n as usize,
                clip: (0, 0, n, n),
            };
            draw(&mut s, at, at, size, &Pose::TILE, true);
            assert!(!base.contains(&COPPER), "the tile alone");
            for ms in (INTRO_MS..INTRO_MS + LOOP_MS).step_by(150) {
                let pose = loading(ms);
                let mut whole = fresh();
                let mut s = Surface {
                    px: &mut whole,
                    stride: n as usize,
                    clip: (0, 0, n, n),
                };
                draw(&mut s, at, at, size, &pose, true);
                let mut on = base.clone();
                let mut s = Surface {
                    px: &mut on,
                    stride: n as usize,
                    clip: (0, 0, n, n),
                };
                let (x0, y0, x1, y1) = draw_on_tile(&mut s, at, at, size, &pose);
                assert!(on == whole, "size {size} at {ms} ms");
                for y in 0..n {
                    for x in 0..n {
                        let i = (y * n + x) as usize;
                        let inside = (x0..x1).contains(&x) && (y0..y1).contains(&y);
                        assert!(inside || on[i] == base[i], "({x}, {y}) changed outside");
                    }
                }
            }
        }
    }

    #[test]
    fn curves_and_angles() {
        for e in [POP, SETTLE, LIFT, SWAY] {
            assert_eq!(e.at(0), 0);
            assert!(e.at(4096) >= 4090);
            let mut last = 0;
            for x in (0..=4096).step_by(64) {
                let y = e.at(x);
                assert!(y + 8 >= last, "monotonic");
                last = y;
            }
        }
        assert_eq!(sin(0), 0);
        assert_eq!(sin(900), 16384);
        assert_eq!(sin(-900), -16384);
        assert_eq!(sin(300), 8192);
        assert_eq!(sin(2100), -8192);
        for n in [0, 1, 2, 3, 4, 15, 16, 17, 1 << 40, (1 << 40) + 12345] {
            let r = isqrt(n);
            assert!(r * r <= n && (r + 1) * (r + 1) > n, "{n}");
        }
    }
}
