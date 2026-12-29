// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A draw with programs in the words of Ivy Bridge's render engine (PRM
//! volume 2 part 1): the page of tables, and the commands. What a draw is
//! made of, and the tests, are `gen7_3d.rs`, which other cards' drivers use
//! too (`gen9/put.rs`).
use super::{
    three::{CODE, CORNERS_FROM, GIVEN, Picture, There},
    *,
};
use alloc::vec;
use sefar_3d::{
    Attribute, Change, Compare, Cull, Depth, Factor, Format, Levels, Marks, Offset, State, Stencil,
    Sum, Topology, Wrap, tiles,
};

// Offsets in the page of tables. Where the depth test stands, the page of
// the desktop's own draws has zeros: no test.
const DEPTH_TEST: usize = 0xc0;
const VIEW: usize = 0x140;
/// Zeros: what lies past an edge, which nobody asks for. The manual wants
/// another place for it than any entry of the binding table has.
const BORDER: usize = 0x200;
/// The numbers stencils are held against, and the color that is given.
const GIVEN_COLOR: usize = 0x180;
/// The part of the picture that may change, if not all of it.
const SCISSOR: usize = 0x220;
/// After `SURFACE`, for each texture 32 and 16 bytes.
const TEXTURES: usize = 0x300;
const SAMPLERS: usize = 0x400;
/// 32 bytes for each view of a uniform buffer.
const VIEWS: usize = 0x500;
/// The same two for a vertex program: which surfaces it has, and them.
const VERTEX_TABLE: usize = 0x700;
const VERTEX_VIEWS: usize = 0x740;

/// Finished programs in this card's own instructions: they are.
pub(super) fn native(_: &mut [u32]) -> Done {
    Ok(())
}

/// Volume 2 part 1: 3.2.1.2, 11.2.2 and 1.7.1.
impl Crew {
    /// The manual names two numbers for each and not which card has which:
    /// the smaller are right for both.
    pub const FEW: Self = Self {
        corners: 36,
        pixels: 40,
        places: 64,
    };
    /// An HD Graphics 4000 has the larger: 128 threads for corners, 172 for
    /// pixels, 704 places (Mesa, MIT licence: `intel_device_info_ivb_gt2` in
    /// src/intel/dev/intel_device_info.c, and 8086:0166 in crocus_pci_ids.h).
    /// But 172 are for a card that does not deal its pixels out in squares
    /// (GT_MODE); this one does, and then the manual allows 86, "to avoid
    /// potential deadlock".
    pub const MANY: Self = Self {
        corners: 128,
        pixels: 86,
        places: 704,
    };

    /// Where the places of all other stages, which have none, begin: after
    /// those of corners, which begin at 8 KiB. In 8 KiB.
    fn after(self) -> u32 {
        1 + (self.places * 128).div_ceil(8192)
    }
    /// What the four stages in front of the pixels are told of their places.
    pub(super) fn rooms(self) -> [u32; 4] {
        let none = self.after() << 25;
        [1 << 25 | 1 << 16 | self.places, none, none, 1 << 25]
    }
}
/// How the card fetches an attribute (volume 2 part 1, 2.4.2). What it does
/// not have is 0, 0, 0, 1; so is one that was not given.
pub(super) fn element(a: Option<&Attribute>) -> [u32; 2] {
    let (format, many, offset) = match a {
        None => (0, 0, 0),
        Some(a) => {
            let (format, many) = match a.format {
                Format::Float(n) => ([0xd8, 0x85, 0x40, 0][n as usize - 1], n),
                Format::Unorm8(n) => ([0x140, 0x106, 0x193, 0xc7][n as usize - 1], n),
            };
            (format, many, a.offset)
        }
    };
    let part = |n: u32| match n {
        _ if n < many => 1,
        3 => 3,
        _ => 2,
    };
    [
        1 << 25 | format << 16 | offset,
        part(0) << 28 | part(1) << 24 | part(2) << 20 | part(3) << 16,
    ]
}

fn compare(c: Compare) -> u32 {
    match c {
        Compare::Always => 0,
        Compare::Never => 1,
        Compare::Less => 2,
        Compare::Equal => 3,
        Compare::LessEqual => 4,
        Compare::Greater => 5,
        Compare::NotEqual => 6,
        Compare::GreaterEqual => 7,
    }
}

/// How the engine mixes the program's colors with those that are there
/// (volume 2 part 1, BLEND_STATE), and which it writes.
fn blending(s: &State) -> [u32; 2] {
    let factor = |f: Factor, alpha: bool| match f {
        Factor::Zero => 0x11,
        Factor::One => 1,
        // For the opacity a color is the opacity.
        Factor::Source if !alpha => 2,
        Factor::LessSource if !alpha => 0x12,
        Factor::Target if !alpha => 5,
        Factor::LessTarget if !alpha => 0x15,
        Factor::Source | Factor::SourceAlpha => 3,
        Factor::LessSource | Factor::LessSourceAlpha => 0x13,
        Factor::Target | Factor::TargetAlpha => 4,
        Factor::LessTarget | Factor::LessTargetAlpha => 0x14,
        Factor::Given if !alpha => 7,
        Factor::LessGiven if !alpha => 0x17,
        Factor::Given | Factor::GivenAlpha => 8,
        Factor::LessGiven | Factor::LessGivenAlpha => 0x18,
        Factor::Room => 6,
    };
    let sum = |s: Sum| match s {
        Sum::Add => 0,
        Sum::Subtract => 1,
        Sum::ReverseSubtract => 2,
    };
    let mix = s.blend.map_or(1 << 5 | 0x11, |b| {
        let one =
            |(from, how, to), alpha| sum(how) << 11 | factor(from, alpha) << 5 | factor(to, alpha);
        1 << 31 | 1 << 30 | one(b.alpha, true) << 15 | one(b.color, false)
    });
    // Red, green, blue, opacity: what is not written.
    let not = [26, 25, 24, 27].into_iter().zip(s.write);
    let not = not.fold(0, |all, (bit, write)| all | u32::from(!write) << bit);
    [mix, not | 3]
}

/// The first two words of DEPTH_STENCIL_STATE (volume 2 part 1, 12.2.2).
fn stencilling([front, back]: &[Stencil; 2], marks: &[Marks; 2]) -> [u32; 2] {
    let change = |c: Change| match c {
        Change::Keep => 0,
        Change::Zero => 1,
        Change::Replace => 2,
        Change::Up => 3,
        Change::Down => 4,
        Change::UpAround => 5,
        Change::DownAround => 6,
        Change::Invert => 7,
    };
    let one = |s: &Stencil| {
        compare(s.test) << 9 | change(s.fail) << 6 | change(s.behind) << 3 | change(s.pass)
    };
    let masks = |m: &Marks| u32::from(m.read) << 8 | u32::from(m.write);
    let writes = 1 << 18;
    [
        1 << 31 | one(front) << 19 | writes | 1 << 15 | one(back) << 3,
        masks(&marks[0]) << 16 | masks(&marks[1]),
    ]
}

/// What 3DPRIMITIVE calls them.
fn shape(t: Topology) -> u32 {
    match t {
        Topology::Points => 1,
        Topology::Lines => 2,
        Topology::LineStrip => 3,
        Topology::Triangles => 4,
        Topology::Strip => 5,
        Topology::Fan => 6,
    }
}

impl Picture<'_> {
    pub fn put_tables(&self, io: &mut impl Io) {
        let (at, depth) = (&self.place, self.depth.map(|d| d.0));
        for i in 0..1024 {
            io.store(at.work, i, 0);
        }
        let mut put = |offset: usize, data: &[u32]| {
            for (i, &v) in data.iter().enumerate() {
                io.store(at.work, offset / 4 + i, v);
            }
        };
        put(BLENDING, &blending(self.state));
        let [near, far] = self.live.depths;
        put(
            DEPTH_RANGE,
            &[near.min(far), near.max(far)].map(f32::to_bits),
        );
        let test = |d: Depth| 1 << 31 | compare(d.test) << 27 | u32::from(d.write) << 26;
        let marks = self.live.marks;
        let [both, masks] = match (self.state.stencil, at.stencils) {
            (Some(both), Some(_)) => stencilling(&both, &marks),
            _ => [0; 2],
        };
        put(DEPTH_TEST, &[both, masks, depth.map_or(0, test)]);
        if self.given() {
            let value = u32::from(marks[0].value) << 24 | u32::from(marks[1].value) << 16;
            let [r, g, b, a] = self.live.mix.map(f32::to_bits);
            put(GIVEN_COLOR, &[value, 0, r, g, b, a]);
        }
        // From -1..1 to pixels, y downwards. The guard band is not used.
        let (x, y, w, h) = self.part.map_or((0, 0, at.w, at.h), |p| p.view);
        let [wide, high] = [w, h].map(|v| v as f32 / 2.0);
        let middle = [x as f32 + wide, y as f32 + high].map(f32::to_bits);
        let [wide, high] = [wide, high].map(f32::to_bits);
        let (one, less) = (1f32.to_bits(), (-1f32).to_bits());
        let [across, down] = middle;
        let deep = [far - near, near].map(f32::to_bits);
        put(
            VIEW,
            &[
                wide, high, deep[0], across, down, deep[1], 0, 0, less, one, less, one,
            ],
        );
        if let Some(p) = &self.part {
            let ([left, right], [top, bottom]) = (p.columns, p.lines);
            put(SCISSOR, &[top << 16 | left, bottom << 16 | right]);
        }
        put(BINDING, &[SURFACE as u32]);
        for (n, (card, t)) in self.textures.iter().enumerate() {
            let surface = TEXTURES + n * 32;
            put(BINDING + 4 + n * 4, &[surface as u32]);
            // 2D, linear in memory, one level; kept in the caches the
            // address table says. Depths are single numbers in tiles.
            let format = match (t.look.depth, t.look.rgba) {
                (true, _) => 0xd8,
                (_, true) => 0xc7,
                _ => 0xc0,
            };
            let mut kind = 1 << 29 | format << 18;
            let mut pitch = t.pitch() * 4;
            if t.look.depth || t.tiled {
                kind |= 1 << 14 | 1 << 13;
                pitch = tiles::depths(t.width, t.height).0;
            }
            if !t.layout().plain() {
                // Levels, and sides of a cube, begin at every fourth line.
                kind |= 1 << 16;
            }
            if t.cube {
                // All six. If there is one level each lies right below the
                // one before; if there are more, `Layout::apart` says where.
                kind |= 2 << 29 | u32::from(t.levels == 1) << 10 | 63;
            }
            put(
                surface,
                &[
                    kind,
                    *card,
                    (t.height - 1) << 16 | (t.width - 1),
                    pitch - 1,
                    0,
                    t.levels - 1,
                    0,
                    0,
                ],
            );
            let wrap = |w| match w {
                Wrap::Repeat => 0,
                Wrap::Mirror => 1,
                Wrap::Clamp => 2,
            };
            let [across, down] = t.look.wrap.map(wrap);
            let [across, down, deep] = match t.cube {
                // Past an edge comes the next side.
                true => [3; 3],
                false => [across, down, 2],
            };
            let large = t.look.linear;
            let small = t.look.small.map_or(large, |s| s.linear);
            // Which level counts; the program gives it as a number. Below
            // or at 0 the picture is large. The last there is ends it.
            let (levels, most) = match t.look.small.map(|s| s.levels) {
                None => (0, 0),
                Some(Levels::First) => (1 << 28, 14 << 16),
                Some(Levels::Nearest) => (1 << 28 | 1 << 20, 14 << 16),
                Some(Levels::Linear) => (1 << 28 | 3 << 20, 14 << 16),
            };
            // The manual does not say what rounding a place does; for the
            // nearest texel only cutting it can be right. Of each two bits
            // the first is for large pictures.
            let round = |linear: bool, bits| if linear != self.turned { bits } else { 0 };
            let round = round(large, 0b10_1010) | round(small, 0b01_0101);
            put(
                SAMPLERS + n * 16,
                &[
                    levels | u32::from(large) << 17 | u32::from(small) << 14,
                    most,
                    BORDER as u32,
                    round << 13 | across << 6 | down << 3 | deep,
                ],
            );
        }
        // A list of uniform numbers for a program: `first` buffers come
        // before its own.
        let list = |v: &eu::View, first: usize| {
            let n = first + v.buffer as usize;
            let before = self.numbers().take(n);
            let from: usize = before.map(|u| u.len().next_multiple_of(16).max(16)).sum();
            let words = self.numbers().nth(n).map_or(0, |u| u.len());
            // A list of words, or of four each; how many, less one, goes
            // into three places.
            let (format, bytes) = if v.four { (0x02, 16) } else { (0xd7, 4) };
            let last = (words as u32 * 4).div_ceil(bytes).max(1) - 1;
            [
                4 << 29 | format << 18,
                at.work_at + GIVEN as u32 * PAGE + from as u32 * 4,
                (last >> 7 & 0x3fff) << 16 | (last & 127),
                (last >> 21) << 21 | (bytes - 1),
                0,
                0,
                0,
                0,
            ]
        };
        for (n, v) in self.kernel.views.iter().enumerate() {
            let surface = VIEWS + n * 32;
            put(
                BINDING + 4 + (self.textures.len() + n) * 4,
                &[surface as u32],
            );
            put(surface, &list(v, 0));
        }
        if let Some(own) = &self.vertices {
            // Its first is nothing it asks for.
            put(VERTEX_TABLE, &[SURFACE as u32]);
            for (n, v) in own.program.kernel.views.iter().enumerate() {
                let surface = VERTEX_VIEWS + n * 32;
                put(VERTEX_TABLE + 4 + n * 4, &[surface as u32]);
                put(surface, &list(v, self.uniforms.len()));
            }
        }
        // 2D, B8G8R8A8, linear; or a picture for each of four samples, each
        // right below the one before, in tiles (volume 4 part 1, 2.12.2: "Y",
        // lines by fours, ARYSPC_LOD0, MULTISAMPLECOUNT_4).
        let (kind, many) = match at.four {
            Some(_) => (1 << 16 | 1 << 14 | 1 << 13 | 1 << 10, 2 << 3),
            None => (0, 0),
        };
        let (w, h) = at.told();
        put(
            SURFACE,
            &[
                kind | 1 << 29 | if at.rgba { 0xc7 } else { 0xc0 } << 18,
                at.colors_at,
                (h - 1) << 16 | (w - 1),
                at.pitch * 4 - 1,
                many,
                1 << 16,
                0,
                0,
            ],
        );
    }

    /// The commands, `ahead` in front of them.
    pub fn put(&self, io: &mut impl Io, ahead: Option<Ahead>, serial: u32) -> usize {
        let at = &self.place;
        let groups = self.kernel.groups;
        let mut b = Batch { io, n: 0 };
        b.emit(ahead.as_ref().map_or(&[], |a| a));
        b.open(
            at.work_at,
            self.vertices.as_ref().map(|v| VertexStage {
                program: CODE as u32 * PAGE + self.vertex_code() as u32 * 4,
                table: VERTEX_TABLE as u32,
                surfaces: 1 + v.program.kernel.views.len() as u32,
                alone: v.program.alone,
                fetched: v.elements.len() as u32,
                crew: self.crew,
            }),
            at.four,
        );
        let against = u32::from(self.state.front_against_clock);
        if !self.flat {
            // Cut at the sides of the view; facing away is SF's business. A
            // point outside may still reach in: only depths cut those.
            let points = self.topology == Topology::Points;
            let sides = u32::from(!points) << 28 | 1 << 27;
            // From 1 to 255 pixels, in eighths.
            let wide = u32::from(points) * (8 << 17 | 2040 << 6);
            b.set(
                0x12,
                &[
                    against << 20 | 1 << 16,
                    1 << 31 | self.near << 30 | sides,
                    wide | 1 << 5,
                ],
            );
            b.set(0x21, &[VIEW as u32]);
        }
        let stencils = at.stencils.filter(|_| self.state.stencil.is_some());
        let tests_depth = self.depth.is_some();
        let format = u32::from(tests_depth || stencils.is_some()) << 12;
        // Steps of the depths there are, or of those they stand for. Not
        // for points and lines, which the card leaves out itself.
        let moved = self.live.offset;
        let (mut moves, mut by) = (0, [0; 2]);
        if moved != Offset::default() {
            let steps = if moved.least > 0.0 {
                moved.steps * moved.least
            } else {
                moved.steps
            };
            moves = 1 << 9 | u32::from(moved.least > 0.0) << 11;
            by = [steps, moved.slope].map(f32::to_bits);
        }
        let cull = match self.state.cull {
            Cull::Both => 0,
            Cull::None => 1,
            Cull::Front => 2,
            Cull::Back => 3,
        };
        let place = u32::from(!self.flat) << 1;
        let cut = u32::from(self.part.is_some()) << 11;
        // Covered by samples (MSRASTMODE_ON_PATTERN), lines a pixel wide,
        // for there are none without a width then; and a program for each
        // pixel, not for each sample.
        let (by_samples, wide, each) = match at.four {
            Some(_) => (3, 1 << 7 << 18, 1 << 31),
            None => (0, 0, 0),
        };
        b.set(
            0x13,
            &[
                format | moves | place | against,
                cull << 29 | wide | cut | by_samples << 8,
                2 << 25,
                by[0],
                by[1],
                0,
            ],
        );
        if self.part.is_some() {
            b.set(0x0f, &[SCISSOR as u32]);
        }
        // What the program wants to know, and whether it leaves pixels out.
        let wants = u32::from(self.kernel.deep) << 20 | u32::from(self.kernel.kills) << 25;
        b.set(0x14, &[1 << 29 | 1 << 11 | wants | by_samples, each]);
        b.set(0x1e, &[0, 0]);
        // The engine is idle and flushed: the depth buffer may change.
        if tests_depth || stencils.is_some() {
            let marks = u32::from(stencils.is_some()) << 27;
            let (w, h) = at.told();
            b.set(
                0x05,
                &[
                    1 << 29 | 1 << 28 | marks | 1 << 18 | (at.depth_tiles().0 - 1),
                    at.depths_at,
                    (h - 1) << 18 | (w - 1) << 4,
                    0,
                    0,
                    0,
                ],
            );
        } else {
            b.set(0x05, &[7 << 29 | 1 << 18, 0, 0, 0, 0, 0]);
        }
        b.set(
            0x06,
            &stencils.map_or([0; 2], |(at, pitch)| [pitch - 1, at]),
        );
        b.set(0x07, &[0, 0]); // no coarse depths
        b.set(0x04, &[0, 0]);
        b.set(0x24, &[BLENDING as u32]);
        b.set(0x25, &[DEPTH_TEST as u32]);
        if self.given() {
            b.set(0x0e, &[GIVEN_COLOR as u32]);
        }
        b.set(0x23, &[DEPTH_RANGE as u32]);
        let mut varyings = [0; 13];
        varyings[0] = groups << 22 | groups.div_ceil(2) << 11 | 1 << 4;
        if let (Topology::Points, Some(n)) = (self.topology, self.kernel.sprite) {
            varyings[9] = 1 << n;
        }
        b.set(0x1f, &varyings);
        let textures = self.textures.len() as u32;
        if textures != 0 {
            b.set(0x2f, &[SAMPLERS as u32]);
        }
        // Eight pixels at once.
        b.set(
            0x20,
            &[
                CODE as u32 * PAGE, // the program, from the tables
                textures.div_ceil(4) << 27 | (1 + textures + self.kernel.views.len() as u32) << 18,
                0,
                (self.crew.pixels - 1) << 24 | 1 << 10 | 1,
                self.kernel.numbers << 16,
                0,
                0,
            ],
        );
        if let Some(v) = &self.vertices {
            b.set(0x09, v.elements.as_flattened());
            let from = at.work_at + CORNERS_FROM as u32 * PAGE;
            let size = self.corners.len() as u32 * 4;
            let (from, size) = v.there.map_or((from, size), |t| (t.vertices, t.bytes));
            b.set(0x08, &[0x4000 | v.stride, from, from + size - 1, 0]);
            let mut shape = shape(self.topology);
            if let Some(There {
                order: Some(from),
                count,
                ..
            }) = v.there
            {
                b.emit(&[0x780a_0201, from, from + count * 4 - 1]);
                shape |= 1 << 8;
            } else if let Some(order) = v.order {
                // Numbers of 32 bits, and the triangles by them.
                let from = from + size.next_multiple_of(64);
                b.emit(&[0x780a_0201, from, from + order.len() as u32 * 4 - 1]);
                shape |= 1 << 8;
            }
            b.set(0x2a, &[BINDING as u32]);
            let four = at.four.is_some();
            return b.close_with((at.w, at.h), shape, self.count(), serial, four);
        }
        // Four zeros, the place, the groups: each four numbers.
        let mut elements = vec![0x0200_0000, 0x2222_0000];
        for n in 0..=groups {
            elements.extend([0x0200_0000 | (n * 16), 0x1111_0000]);
        }
        b.set(0x09, &elements);
        let (from, size, count) = (
            at.work_at + CORNERS_FROM as u32 * PAGE,
            16 + groups * 16,
            self.count(),
        );
        b.set(0x08, &[0x4000 | size, from, from + count * size - 1, 0]);
        b.set(0x2a, &[BINDING as u32]);
        let four = at.four.is_some();
        b.close_with((at.w, at.h), shape(self.topology), count, serial, four)
    }
}
