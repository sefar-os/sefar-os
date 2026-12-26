// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pictures that programs look things up in: two directions, or the six
//! sides of a cube, each with smaller and smaller levels of itself.
//!
//! A place between texels is known to 1/256 of one, as cards know it, and
//! so is one between two levels. Which of two texels counts exactly on the
//! line between them, and the last bit of a mixture, are the card's own
//! affair.
use alloc::{vec, vec::Vec};

/// Of one program: the least WebGL 1 lets a pixel program have.
pub const MOST_TEXTURES: usize = 8;
pub const MOST_SIDE: u32 = 4096;

/// What lies past the edge. On a cube that is the next side, whatever is
/// said here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    /// The texel at the edge.
    Clamp,
}

/// Which levels count where a picture is smaller than it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    First,
    Nearest,
    /// A mixture of two.
    Linear,
}

/// How a program looks at a picture that is smaller there than it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Small {
    pub linear: bool,
    pub levels: Levels,
}

/// How a program looks at a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// 0xAABBGGRR, as WebGL has it; else 0xAARRGGBB, as a [`crate::Target`].
    pub rgba: bool,
    /// Each texel is a depth, an `f32`: seen as red, with opacity 1.
    pub depth: bool,
    /// A mixture of the four texels around the place; else the nearest.
    pub linear: bool,
    /// Sideways, and downwards.
    pub wrap: [Wrap; 2],
    /// None: the same as where it is larger, and the first level only.
    pub small: Option<Small>,
}

/// Where the levels and sides of a picture are in one rectangle of texels:
/// the second level below the first, the others below each other to the
/// right of the second, all on every fourth texel and line; the sides of a
/// cube (+x, -x, +y, -y, +z, -z) below each other. Cards of more than one
/// maker's generation can read this as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub cube: bool,
}

/// Lines a cube with levels has free after each side, besides the first
/// two levels.
const BETWEEN: u32 = 12 * 4;

impl Layout {
    pub fn fits(&self) -> bool {
        let side = 1..=MOST_SIDE;
        side.contains(&self.width)
            && side.contains(&self.height)
            && (1..=Self::most_levels(self.width, self.height)).contains(&self.levels)
            && (!self.cube || self.width == self.height)
    }
    /// Down to one texel.
    pub fn most_levels(width: u32, height: u32) -> u32 {
        32 - width.max(height).leading_zeros()
    }
    /// Only one level of one side.
    pub fn plain(&self) -> bool {
        self.levels == 1 && !self.cube
    }
    pub fn size(&self, level: u32) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }
    fn filled(&self, level: u32) -> (u32, u32) {
        let (w, h) = self.size(level);
        (w.next_multiple_of(4), h.next_multiple_of(4))
    }
    /// Texels of a line that are used at least.
    pub fn wide(&self) -> u32 {
        let right = |l| if l < self.levels { self.filled(l).0 } else { 0 };
        self.width.max(right(1) + right(2))
    }
    /// Lines from a side of a cube to the next.
    pub fn apart(&self) -> u32 {
        match self.levels {
            1 => self.filled(0).1,
            _ => self.filled(0).1 + self.filled(1).1 + BETWEEN,
        }
    }
    /// The first texel of a level: how far right, how far down.
    pub fn place(&self, side: u32, level: u32) -> (u32, u32) {
        let top = side * self.apart();
        let below: u32 = (2..level).map(|l| self.filled(l).1).sum();
        match level {
            0 => (0, top),
            1 => (0, top + self.filled(0).1),
            _ => (self.filled(1).0, top + self.filled(0).1 + below),
        }
    }
    pub fn sides(&self) -> u32 {
        if self.cube { 6 } else { 1 }
    }
    /// Lines of all together.
    pub fn lines(&self) -> u32 {
        let last = self.sides() - 1;
        let ends = (0..self.levels).map(|l| self.place(last, l).1 + self.size(l).1);
        ends.max().unwrap_or(0)
    }

    /// Where the middle of a texel of a cube's first level is.
    pub fn direction(&self, side: u32, x: u32, y: u32) -> [f32; 3] {
        let (axis, near, right, down) = SIDES[side as usize % 6];
        let mut at = [0.0; 3];
        at[axis] = if near { -1.0 } else { 1.0 };
        for ((axis, back), n) in [(right, x), (down, y)] {
            let v = (2 * n + 1) as f32 / self.width as f32 - 1.0;
            at[axis] = if back { -v } else { v };
        }
        at
    }

    /// All texels, `wide` from line to line: the first level is what
    /// `texel` says for side, column and line, each other one the one
    /// before at half its size.
    pub fn fill(&self, texel: impl Fn(u32, u32, u32) -> u32) -> Vec<u32> {
        let wide = self.wide() as usize;
        let mut all = vec![0; wide * self.lines() as usize];
        for side in 0..self.sides() {
            for level in 0..self.levels {
                let (x, y) = self.place(side, level);
                let (w, h) = self.size(level);
                for (r, c) in (0..h).flat_map(|r| (0..w).map(move |c| (r, c))) {
                    let v = if level == 0 {
                        texel(side, c, r)
                    } else {
                        let (from, above) = self.place(side, level - 1);
                        let (last, lowest) = self.size(level - 1);
                        let part = |n: u32| {
                            let c = (c * 2 + n % 2).min(last - 1);
                            let r = (r * 2 + n / 2).min(lowest - 1);
                            all[(above + r) as usize * wide + (from + c) as usize]
                        };
                        let four = [0, 1, 2, 3].map(part);
                        [0, 8, 16, 24].into_iter().fold(0, |v, s| {
                            let sum: u32 = four.iter().map(|t| t >> s & 255).sum();
                            v | ((sum + 2) / 4) << s
                        })
                    };
                    all[(y + r) as usize * wide + (x + c) as usize] = v;
                }
            }
        }
        all
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Texture<'a> {
    pub width: u32,
    pub height: u32,
    /// Texels from line to line.
    pub pitch: u32,
    /// Everything [`Layout`] speaks of.
    pub texels: &'a [u32],
    pub look: Look,
    pub levels: u32,
    pub cube: bool,
}

/// One texel, black.
impl Default for Texture<'_> {
    fn default() -> Self {
        Self {
            width: 1,
            height: 1,
            pitch: 1,
            texels: &[0xff00_0000],
            look: Look::default(),
            levels: 1,
            cube: false,
        }
    }
}

fn floor(v: f32) -> i64 {
    let t = v as i64;
    t.saturating_sub(i64::from(t as f32 > v))
}

/// Where `v` (0 to 1 over the picture) is among `n` texels, in texels.
/// Far outside it stays a small number, so that nothing is lost.
fn place(v: f32, n: u32, wrap: Wrap) -> f32 {
    let v = match wrap {
        Wrap::Repeat => v - floor(v) as f32,
        Wrap::Mirror => v - 2.0 * floor(v * 0.5) as f32,
        Wrap::Clamp => v.clamp(-1.0, 2.0),
    };
    // Infinite, or no number at all.
    if v.is_finite() { v * n as f32 } else { 0.0 }
}

/// The texel that stands for number `i` of `n`.
fn inside(i: i64, n: u32, wrap: Wrap) -> u32 {
    let n = i64::from(n);
    (match wrap {
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Mirror => {
            let i = i.rem_euclid(2 * n);
            i.min(2 * n - 1 - i)
        }
        Wrap::Clamp => i.clamp(0, n - 1),
    }) as u32
}

/// For each side of a cube: the axis it stands on and whether that is the
/// near end, then which axis goes right and which goes down, and whether
/// the wrong way round. As WebGL, Vulkan and Direct3D have it.
type Facing = (usize, bool, (usize, bool), (usize, bool));
const SIDES: [Facing; 6] = [
    (0, false, (2, true), (1, true)),
    (0, true, (2, false), (1, true)),
    (1, false, (0, false), (2, false)),
    (1, true, (0, false), (2, true)),
    (2, false, (0, false), (1, true)),
    (2, true, (0, true), (1, true)),
];

/// The side a direction meets, and where, from -1 to 1.
fn side_of(d: [f32; 3]) -> (u32, f32, f32) {
    let d = d.map(|v| if v.is_finite() { v } else { 0.0 });
    let [x, y, z] = d.map(f32::abs);
    let axis = if z >= x && z >= y {
        2
    } else if y >= x {
        1
    } else {
        0
    };
    let most = [x, y, z][axis];
    let side = axis * 2 + usize::from(d[axis] < 0.0);
    let (.., right, down) = SIDES[side];
    let along = |(axis, back): (usize, bool)| {
        let v = if most > 0.0 { d[axis] / most } else { 0.0 };
        if back { -v } else { v }
    };
    (side as u32, along(right), along(down))
}

/// The texel past the edge of a cube's side, of `n` by `n`: one of the side
/// that meets it there. None past a corner, where there is none.
fn over_the_edge(side: u32, x: i64, y: i64, n: u32) -> Option<(u32, u32, u32)> {
    let n = i64::from(n);
    let (out_x, out_y) = (!(0..n).contains(&x), !(0..n).contains(&y));
    if !out_x && !out_y {
        return Some((side, x as u32, y as u32));
    }
    if out_x && out_y {
        return None;
    }
    // The middles of texels in a cube from -n to n, in whole numbers.
    let (axis, near, right, down) = SIDES[side as usize];
    let mut at = [0i64; 3];
    let signed = |v: i64, back: bool| if back { -v } else { v };
    at[right.0] = signed(2 * x + 1 - n, right.1);
    at[down.0] = signed(2 * y + 1 - n, down.1);
    // Round the edge it lies on the other side, next to the edge.
    let over = if out_x { right.0 } else { down.0 };
    at[over] = at[over].signum() * n;
    at[axis] = signed(n - 1, near);
    let side = over * 2 + usize::from(at[over] < 0);
    let (.., right, down) = SIDES[side];
    let along = |(axis, back): (usize, bool)| ((signed(at[axis], back) + n - 1) / 2) as u32;
    Some((side as u32, along(right), along(down)))
}

impl Texture<'_> {
    pub fn layout(&self) -> Layout {
        Layout {
            width: self.width,
            height: self.height,
            levels: self.levels,
            cube: self.cube,
        }
    }
    /// Whether it matters how small the picture is at a place.
    pub fn has_levels(&self) -> bool {
        self.look.small.is_some()
    }

    pub(crate) fn fits(&self) -> bool {
        let layout = self.layout();
        layout.fits() && {
            let wide = layout.wide();
            let last = u64::from(self.pitch) * (u64::from(layout.lines()) - 1);
            self.pitch >= wide && last + u64::from(wide) <= self.texels.len() as u64
        }
    }

    /// Red, green, blue and opacity at a place of the first level.
    pub fn at(&self, u: f32, v: f32) -> [f32; 4] {
        self.look_up([u, v, 0.0], 0.0)
    }

    /// The same at a place, or for a cube in a direction. `level`: how
    /// small the picture is there, as a power of two.
    pub fn look_up(&self, at: [f32; 3], level: f32) -> [f32; 4] {
        let Some(small) = self.look.small.filter(|_| level > 0.0) else {
            return self.one_level(at, 0, self.look.linear);
        };
        let last = self.levels - 1;
        let level = level.min(last as f32);
        match small.levels {
            Levels::First => self.one_level(at, 0, small.linear),
            Levels::Nearest => {
                let level = floor(level + 0.5) as u32;
                self.one_level(at, level.min(last), small.linear)
            }
            Levels::Linear => {
                let fine = floor(level * 256.0 + 0.5) as u32;
                let (level, part) = (fine >> 8, (fine & 255) as f32 / 256.0);
                let one = self.one_level(at, level, small.linear);
                if part == 0.0 {
                    return one;
                }
                let two = self.one_level(at, level + 1, small.linear);
                core::array::from_fn(|n| one[n] * (1.0 - part) + two[n] * part)
            }
        }
    }

    /// The same for depths, which have no 256 steps.
    fn one_depth(&self, at: [f32; 3], level: u32, linear: bool) -> [f32; 4] {
        let layout = self.layout();
        let (w, h) = layout.size(level);
        let texel = |side: u32, x: u32, y: u32| {
            let (left, top) = layout.place(side, level);
            f32::from_bits(self.texels[((top + y) * self.pitch + left + x) as usize])
        };
        if self.cube {
            // The nearest of a cube: nobody mixes depths over its edges.
            let (side, x, y) = side_of(at);
            let [x, y] = [x, y].map(|v| (v + 1.0) * 0.5 * w as f32);
            let [x, y] = [x, y].map(|v| inside(floor(v), w, Wrap::Clamp));
            return [texel(side, x, y), 0.0, 0.0, 1.0];
        }
        let [across, down] = self.look.wrap;
        let (x, y) = (place(at[0], w, across), place(at[1], h, down));
        let texel = |x, y| texel(0, inside(x, w, across), inside(y, h, down));
        if !linear {
            return [texel(floor(x), floor(y)), 0.0, 0.0, 1.0];
        }
        let fine = |v: f32| floor((v - 0.5) * 256.0 + 0.5);
        let (x, y) = (fine(x), fine(y));
        let (left, top) = (x >> 8, y >> 8);
        let [fx, fy] = [x, y].map(|v| (v & 255) as f32 / 256.0);
        let line = |y| texel(left, y) * (1.0 - fx) + texel(left + 1, y) * fx;
        let mixed = line(top) * (1.0 - fy) + line(top + 1) * fy;
        [mixed, 0.0, 0.0, 1.0]
    }

    fn one_level(&self, at: [f32; 3], level: u32, linear: bool) -> [f32; 4] {
        if self.look.depth {
            return self.one_depth(at, level, linear);
        }
        let layout = self.layout();
        let (w, h) = layout.size(level);
        let shifts = if self.look.rgba {
            [0, 8, 16, 24]
        } else {
            [16, 8, 0, 24]
        };
        let texel = |(left, top): (u32, u32), x: u32, y: u32| {
            let t = self.texels[((top + y) * self.pitch + left + x) as usize];
            shifts.map(|s| t >> s & 255)
        };
        // From the middle of a texel, in 1/256.
        let fine = |v: f32| floor((v - 0.5) * 256.0 + 0.5);
        let mix = |[a, b, c, d]: [[u32; 4]; 4], fx: u32, fy: u32| {
            core::array::from_fn(|n| {
                let above = a[n] * (256 - fx) + b[n] * fx;
                let below = c[n] * (256 - fx) + d[n] * fx;
                (above * (256 - fy) + below * fy) as f32 / (255.0 * 65536.0)
            })
        };
        let whole = |c: [u32; 4]| c.map(|c| c as f32 / 255.0);
        if self.cube {
            let (side, x, y) = side_of(at);
            let [x, y] = [x, y].map(|v| (v + 1.0) * 0.5 * w as f32);
            if !linear {
                let [x, y] = [x, y].map(|v| inside(floor(v), w, Wrap::Clamp));
                return whole(texel(layout.place(side, level), x, y));
            }
            let (x, y) = (fine(x), fine(y));
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, down)| {
                over_the_edge(side, (x >> 8) + right, (y >> 8) + down, w)
                    .map(|(side, x, y)| texel(layout.place(side, level), x, y))
            });
            // Three meet at a corner; the fourth is as they are together.
            let mut sum = [0; 4];
            for v in four.iter().flatten() {
                (0..4).for_each(|n| sum[n] += v[n]);
            }
            let four = four.map(|v| v.unwrap_or(sum.map(|v| (v + 1) / 3)));
            return mix(four, (x & 255) as u32, (y & 255) as u32);
        }
        let [across, down] = self.look.wrap;
        let x = place(at[0], w, across);
        let y = place(at[1], h, down);
        let own = layout.place(0, level);
        let texel = |x, y| texel(own, inside(x, w, across), inside(y, h, down));
        if !linear {
            return whole(texel(floor(x), floor(y)));
        }
        let (x, y) = (fine(x), fine(y));
        let (left, top) = (x >> 8, y >> 8);
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(r, d)| texel(left + r, top + d));
        mix(four, (x & 255) as u32, (y & 255) as u32)
    }
}
