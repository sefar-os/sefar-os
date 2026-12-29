// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A draw with programs in the words of this card's render engine: the page
//! of tables (Kaby Lake PRM volume 2d) and the commands (volume 2a). What a
//! draw is made of, and the tests, are `../gen7_3d.rs`. As for the
//! desktop's tints (`draw.rs`) nothing the engine was told before counts:
//! every list sets every state there is.
use super::{
    draw::{DONE, OUT, PIPE_CONTROL, STALL, WRITE, all_anew, fence},
    recode::recode,
    three::{CODE, CORNERS_FROM, GIVEN, Picture, There, rest::four::PLACES},
    *,
};
use alloc::vec;
use sefar_3d::{
    Attribute, Change, Compare, Cull, Factor, Format, Levels, MOST_TEXTURES, Marks, Offset,
    Stencil, Sum, Topology, Wrap, tiles,
};

// Offsets in the page of tables. What a command wants on 64 bytes is.
/// Zeros: no color is given.
const NO_COLOR: usize = 0;
const BLENDING: usize = 0x40;
const DEPTH_RANGE: usize = 0x80;
const VIEW: usize = 0xc0;
const GIVEN_COLOR: usize = 0x100;
/// The part of the picture that may change, if not all of it.
const SCISSOR: usize = 0x140;
/// Zeros: what lies past an edge, which nobody asks for.
const BORDER: usize = 0x180;
/// Numbers of surfaces: the picture, textures, views of uniform buffers.
const BINDING: usize = 0x1c0;
/// The same for a vertex program.
const VERTEX_TABLE: usize = 0x200;
/// A surface takes 64 bytes: the picture, then the others.
const SURFACE: usize = 0x240;
const TEXTURES: usize = SURFACE + EACH;
const VIEWS: usize = TEXTURES + MOST_TEXTURES * EACH;
const VERTEX_VIEWS: usize = VIEWS + 16 * EACH;
/// 16 bytes for each texture.
const SAMPLERS: usize = VERTEX_VIEWS + 16 * EACH;
const EACH: usize = 64;
const _: () = assert!(SAMPLERS + MOST_TEXTURES * 16 <= PAGE as usize);

/// Finished programs in this card's own instructions.
pub(super) fn native(words: &mut [u32]) -> Done {
    recode(words)
}

/// Volume 2a, "3DSTATE_VS", "3DSTATE_PS", "3DSTATE_URB_VS": what they may
/// be. This card has 168 threads.
impl Crew {
    pub const FEW: Self = Self {
        corners: 64,
        pixels: 64,
        places: 64,
    };
    /// Threads for pixels are counted for each third of the card, and 64 is
    /// the most a command can say.
    pub const MANY: Self = Self {
        corners: 336,
        pixels: 64,
        places: 1024,
    };

    /// In 8 KiB: after 32 KiB for constants.
    const FIRST: u32 = 4;
    /// Where the places of all other stages, which have none, begin.
    fn after(self) -> u32 {
        Self::FIRST + (self.places * 128).div_ceil(8192)
    }
    /// What the four stages in front of the pixels are told of their places.
    fn rooms(self) -> [u32; 4] {
        let none = self.after() << 25;
        [Self::FIRST << 25 | 1 << 16 | self.places, none, none, none]
    }
}

/// How the card fetches an attribute ("VERTEX_ELEMENT_STATE"). What it does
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

/// "3D_Compare_Function".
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

/// "3D_Stencil_Operation".
fn change(c: Change) -> u32 {
    match c {
        Change::Keep => 0,
        Change::Zero => 1,
        Change::Replace => 2,
        Change::Up => 3,
        Change::Down => 4,
        Change::UpAround => 5,
        Change::DownAround => 6,
        Change::Invert => 7,
    }
}

/// "3D_Color_Buffer_Blend_Factor". For the opacity a color is the opacity.
fn factor(f: Factor, alpha: bool) -> u32 {
    match f {
        Factor::Zero => 0x11,
        Factor::One => 0x01,
        Factor::Source if !alpha => 0x02,
        Factor::LessSource if !alpha => 0x12,
        Factor::Target if !alpha => 0x05,
        Factor::LessTarget if !alpha => 0x15,
        Factor::Source | Factor::SourceAlpha => 0x03,
        Factor::LessSource | Factor::LessSourceAlpha => 0x13,
        Factor::Target | Factor::TargetAlpha => 0x04,
        Factor::LessTarget | Factor::LessTargetAlpha => 0x14,
        Factor::Given if !alpha => 0x07,
        Factor::LessGiven if !alpha => 0x17,
        Factor::Given | Factor::GivenAlpha => 0x08,
        Factor::LessGiven | Factor::LessGivenAlpha => 0x18,
        Factor::Room => 0x06,
    }
}

/// What 3DPRIMITIVE calls them ("3D_Prim_Topo_Type").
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

/// Lines of a picture up to the next one, as a surface is told them.
fn apart(lines: u32) -> u32 {
    lines.next_multiple_of(4) >> 2
}

/// The rest of a surface's words: channels in their own order, its place.
fn surface([kind, lines, size, line, levels]: [u32; 5], at: u32) -> [u32; 9] {
    const IN_ORDER: u32 = 4 << 25 | 5 << 22 | 6 << 19 | 7 << 16;
    [kind, lines, size, line, 0, levels, 0, IN_ORDER, at]
}
/// Y tiles.
const TILES: u32 = 3 << 12;
/// Both alignments 4: levels and sides of a cube begin at every fourth line.
const IN_FOURS: u32 = 1 << 16 | 1 << 14;

impl Picture<'_> {
    pub fn put_tables(&self, io: &mut impl Io) {
        let at = &self.place;
        for i in 0..1024 {
            io.store(at.work, i, 0);
        }
        let mut put = |offset: usize, data: &[u32]| {
            for (i, &v) in data.iter().enumerate() {
                io.store(at.work, offset / 4 + i, v);
            }
        };
        put(BLENDING, &self.blend_state());
        let [near, far] = self.live.depths;
        put(
            DEPTH_RANGE,
            &[near.min(far), near.max(far)].map(f32::to_bits),
        );
        if self.given() {
            let [r, g, b, a] = self.live.mix.map(f32::to_bits);
            put(GIVEN_COLOR, &[0, 0, r, g, b, a]);
        }
        // From -1..1 to pixels, y downwards. The guard band is not used.
        let (x, y, w, h) = self.part.map_or((0, 0, at.w, at.h), |p| p.view);
        let [wide, high] = [w, h].map(|v| v as f32 / 2.0);
        let middle = [x as f32 + wide, y as f32 + high];
        let (one, less) = (1f32.to_bits(), (-1f32).to_bits());
        let [across, down] = middle.map(f32::to_bits);
        let deep = [far - near, near].map(f32::to_bits);
        put(
            VIEW,
            &[
                wide.to_bits(),
                high.to_bits(),
                deep[0],
                across,
                down,
                deep[1],
                0,
                0,
                less,
                one,
                less,
                one,
            ],
        );
        // What may change is the scissors' business; this is not less.
        let part = self.part.as_ref();
        let ([left, right], [top, bottom]) =
            part.map_or(([0, at.w - 1], [0, at.h - 1]), |p| (p.columns, p.lines));
        let ends = [left, right + 1, top, bottom + 1];
        put(VIEW + 48, &ends.map(|v| (v as f32).to_bits()));
        put(SCISSOR, &[corner(left, top), corner(right, bottom)]);
        put(BINDING, &[SURFACE as u32]);
        for (n, (card, t)) in self.textures.iter().enumerate() {
            let place = TEXTURES + n * EACH;
            put(BINDING + 4 + n * 4, &[place as u32]);
            // 2D, linear in memory; depths are single numbers in tiles.
            let format = match (t.look.depth, t.look.rgba) {
                (true, _) => 0xd8,
                (_, true) => 0xc7,
                _ => 0xc0,
            };
            let mut kind = 1 << 29 | format << 18 | IN_FOURS;
            let mut pitch = t.pitch() * 4;
            if t.look.depth || t.tiled {
                kind |= TILES;
                pitch = tiles::depths(t.width, t.height).0;
            }
            if t.cube {
                kind |= 2 << 29 | 63; // a cube, all six
            }
            let words = [
                kind,
                apart(t.layout().apart()),
                corner(t.width - 1, t.height - 1),
                pitch - 1,
                t.levels - 1,
            ];
            put(place, &surface(words, *card));
            put(SAMPLERS + n * 16, &self.sampler(&t.look, t.cube));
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
            let words = [
                4 << 29 | format << 18,
                0,
                (last >> 7 & 0x3fff) << 16 | last & 127,
                last >> 21 << 21 | (bytes - 1),
                0,
            ];
            surface(words, at.work_at + GIVEN as u32 * PAGE + from as u32 * 4)
        };
        for (n, v) in self.kernel.views.iter().enumerate() {
            let place = VIEWS + n * EACH;
            put(BINDING + 4 + (self.textures.len() + n) * 4, &[place as u32]);
            put(place, &list(v, 0));
        }
        if let Some(own) = &self.vertices {
            // Its first is nothing it asks for.
            put(VERTEX_TABLE, &[SURFACE as u32]);
            for (n, v) in own.program.kernel.views.iter().enumerate() {
                let place = VERTEX_VIEWS + n * EACH;
                put(VERTEX_TABLE + 4 + n * 4, &[place as u32]);
                put(place, &list(v, self.uniforms.len()));
            }
        }
        // With four samples a pixel a picture for each, one right below the
        // other, in tiles; no second surface says which of them are alike.
        let kind = if at.four.is_some() { TILES } else { 0 };
        let (w, h) = at.told();
        let words = [
            1 << 29 | if at.rgba { 0xc7 } else { 0xc0 } << 18 | IN_FOURS | kind,
            apart(h),
            corner(w - 1, h - 1),
            at.pitch * 4 - 1,
            0,
        ];
        let mut words = surface(words, at.colors_at);
        words[4] = at.four.map_or(0, |_| 2 << 3);
        put(SURFACE, &words);
    }

    /// "SAMPLER_STATE".
    fn sampler(&self, look: &sefar_3d::Look, cube: bool) -> [u32; 4] {
        let wrap = |w| match w {
            Wrap::Repeat => 0,
            Wrap::Mirror => 1,
            Wrap::Clamp => 2,
        };
        let [across, down] = look.wrap.map(wrap);
        let [across, down, deep] = match cube {
            true => [3; 3], // past an edge comes the next side
            false => [across, down, 2],
        };
        let large = look.linear;
        let small = look.small.map_or(large, |s| s.linear);
        // Which level counts; the program gives it as a number, which is
        // held between the first and the last as OpenGL wants it (2 from
        // bit 27 on). Below or at 0 the picture is large.
        let (levels, most) = match look.small.map(|s| s.levels) {
            None => (0, 0),
            Some(Levels::First) => (2 << 27, 14 << 16),
            Some(Levels::Nearest) => (2 << 27 | 1 << 20, 14 << 16),
            Some(Levels::Linear) => (2 << 27 | 3 << 20, 14 << 16),
        };
        // Places are rounded for mixtures and cut for the nearest texel. Of
        // each two bits the first is for large pictures.
        let round = |linear: bool, bits| if linear != self.turned { bits } else { 0 };
        let round = round(large, 0b10_1010) | round(small, 0b01_0101);
        [
            levels | u32::from(large) << 17 | u32::from(small) << 14,
            most,
            BORDER as u32,
            round << 13 | across << 6 | down << 3 | deep,
        ]
    }

    /// Factors of colors and of the opacity: from the program, from what is
    /// there. None: nothing is mixed.
    fn factors(&self) -> Option<[u32; 4]> {
        let b = self.state.blend?;
        let two =
            |(from, _, to): (Factor, Sum, Factor), alpha| [factor(from, alpha), factor(to, alpha)];
        let ([a, b], [c, d]) = (two(b.color, false), two(b.alpha, true));
        Some([a, b, c, d])
    }

    /// "BLEND_STATE": for all pictures, then for the one there is.
    fn blend_state(&self) -> [u32; 3] {
        let sum = |s: Sum| match s {
            Sum::Add => 0,
            Sum::Subtract => 1,
            Sum::ReverseSubtract => 2,
        };
        let mix = match (self.factors(), self.state.blend) {
            (Some([from, to, from_a, to_a]), Some(b)) => {
                1 << 31
                    | from << 26
                    | to << 21
                    | sum(b.color.1) << 18
                    | from_a << 13
                    | to_a << 8
                    | sum(b.alpha.1) << 5
            }
            _ => 0,
        };
        // Red, green, blue, opacity: what is not written.
        let not = [2, 1, 0, 3].into_iter().zip(self.state.write);
        let not = not.fold(0, |all, (bit, write)| all | u32::from(!write) << bit);
        // The opacity has factors of its own; colors stay within 0..1.
        [u32::from(mix != 0) << 30, mix | not, 3]
    }

    /// "3DSTATE_WM_DEPTH_STENCIL".
    fn depth_and_stencils(&self) -> [u32; 3] {
        let mut all = [0; 3];
        if let Some((d, _)) = self.depth {
            all[0] = compare(d.test) << 5 | 1 << 1 | u32::from(d.write);
        }
        if let (Some([front, back]), Some(_)) = (self.state.stencil, self.place.stencils) {
            let four = |s: &Stencil| [change(s.fail), change(s.behind), change(s.pass)];
            let [fail, behind, pass] = four(&front);
            all[0] |= fail << 29 | behind << 26 | pass << 23 | compare(front.test) << 8;
            let [fail, behind, pass] = four(&back);
            all[0] |= compare(back.test) << 20 | fail << 17 | behind << 14 | pass << 11;
            // Two kinds of faces; tested; changed.
            all[0] |= 1 << 4 | 1 << 3 | 1 << 2;
            let masks = |m: &Marks| u32::from(m.read) << 8 | u32::from(m.write);
            let marks = &self.live.marks;
            all[1] = masks(&marks[0]) << 16 | masks(&marks[1]);
            all[2] = u32::from(marks[0].value) << 8 | u32::from(marks[1].value);
        }
        all
    }

    /// The commands, `ahead` in front of them.
    pub fn put(&self, io: &mut impl Io, ahead: Option<Ahead>, serial: u32) -> usize {
        let at = &self.place;
        let mut b = Batch { io, n: 0 };
        if let Some((words, n)) = &ahead {
            b.emit(&words[..*n]);
        }
        b.emit(&all_anew());
        b.emit(&[0x6904_0300]); // the 3D pipeline
        self.put_bases(&mut b);
        self.put_corners(&mut b);
        self.put_shape(&mut b);
        self.put_depths(&mut b);
        self.put_pixels(&mut b);
        b.set(0x100, &[0, corner(at.w - 1, at.h - 1), 0]);
        let indexed = u32::from(self.order().is_some()) << 8;
        b.emit(&[
            0x7b00_0005,
            indexed | shape(self.topology),
            self.count(),
            0,
            1,
            0,
            0,
        ]);
        // Written once every pixel and every depth is in memory.
        b.emit(&[PIPE_CONTROL, STALL | WRITE | OUT, fence(DONE), 0, serial, 0]);
        if b.n % 2 != 0 {
            b.emit(&[0]);
        }
        b.n
    }

    /// Tables, programs and their numbers are found from one place on.
    fn put_bases(&self, b: &mut Batch<impl Io>) {
        let at = self.place.work_at | 1;
        let pages = |n: u32| n << 12 | 1;
        let own = pages(CORNERS_FROM as u32);
        b.emit(&[
            0x6101_0011,
            at,
            0,
            0,
            at,
            0,
            at,
            0,
            at,
            0,
            at,
            0,
            own,
            pages(1),
            own,
            own,
            at,
            0,
            0,
        ]);
    }

    /// Where the numbers of corners in their order are, and their bytes.
    fn order(&self) -> Option<(u32, u32)> {
        let v = self.vertices.as_ref()?;
        match (v.there, v.order) {
            (Some(There { order, count, .. }), _) => order.map(|at| (at, count * 4)),
            (None, Some(order)) => {
                let size = self.corners.len() as u32 * 4;
                let from = self.place.work_at + CORNERS_FROM as u32 * PAGE;
                Some((from + size.next_multiple_of(64), order.len() as u32 * 4))
            }
            _ => None,
        }
    }

    /// Where corners come from and which program they pass.
    fn put_corners(&self, b: &mut Batch<impl Io>) {
        // Room for constants, which nobody has, then places for corners.
        for op in 0x112..0x116 {
            b.set(op, &[0]);
        }
        b.set(0x116, &[32 / 2]);
        let crew = self.vertices.as_ref().map_or(Crew::FEW, |_| self.crew);
        for (op, room) in (0x30..).zip(crew.rooms()) {
            b.set(op, &[room]);
        }
        for op in [0x15, 0x19, 0x1a, 0x16, 0x17] {
            b.set(op, &[0; 10]);
        }
        let groups = self.kernel.groups;
        let first = self.place.work_at + CORNERS_FROM as u32 * PAGE;
        let elements = match &self.vertices {
            Some(v) => {
                let code = CODE as u32 * PAGE + self.vertex_code() as u32 * 4;
                let surfaces = 1 + v.program.kernel.views.len() as u32;
                let fetched = v.elements.len() as u32;
                b.set(
                    0x10,
                    &[
                        code,
                        0,
                        u32::from(v.program.alone) << 31 | surfaces << 18,
                        0,
                        0,
                        // After the thread's own register, two by two.
                        1 << 20 | fetched.div_ceil(2) << 11,
                        (crew.corners - 1) << 23 | 1,
                        // What comes after the header and the place.
                        1 << 21 | groups.div_ceil(2).max(1) << 16,
                    ],
                );
                let size = self.corners.len() as u32 * 4;
                let (from, size) = v.there.map_or((first, size), |t| (t.vertices, t.bytes));
                b.set(0x08, &[1 << 14 | v.stride, from, 0, size]);
                v.elements.as_flattened().to_vec()
            }
            None => {
                b.set(0x10, &[0; 8]);
                let size = self.stride() as u32 * 4;
                b.set(0x08, &[1 << 14 | size, first, 0, self.count() * size]);
                // Four zeros, the place, the groups: each four numbers.
                let mut all = vec![1 << 25, 0x2222_0000];
                for n in 0..=groups {
                    all.extend([1 << 25 | (n * 16), 0x1111_0000]);
                }
                all
            }
        };
        b.set(0x09, &elements);
        for n in 0..elements.len() as u32 / 2 {
            b.set(0x49, &[n, 0]); // not per instance
        }
        b.set(0x4a, &[0]); // no numbers added
        b.set(0x0c, &[0]);
        // Whole numbers of 32 bits, if any.
        let (from, bytes) = self.order().unwrap_or((0, 0));
        b.set(0x0a, &[2 << 8, from, 0, bytes]);
        b.set(0x4b, &[shape(self.topology)]);
        // No hull, domain or geometry programs, no tessellation, no stream
        // output.
        for (op, len) in [(0x1b, 8), (0x1c, 3), (0x1d, 10), (0x11, 9), (0x1e, 4)] {
            b.set(op, &[0; 10][..len]);
        }
    }

    /// From corners to the pixels they cover.
    fn put_shape(&self, b: &mut Batch<impl Io>) {
        let points = self.topology == Topology::Points;
        if self.flat {
            // No cutting, no division by w; without it all has to be let
            // through ("3DSTATE_CLIP").
            b.set(0x12, &[0, 1 << 9 | 4 << 13, 0]);
        } else {
            // Cut at the sides of the view. A point outside may still reach
            // in: only depths cut those. From 1 to 255 pixels, in eighths.
            let sides = u32::from(!points) << 28;
            let wide = u32::from(points) * (8 << 17 | 2040 << 6);
            b.set(0x12, &[0, 1 << 31 | self.near << 30 | sides, wide | 1 << 5]);
        }
        b.set(0x21, &[VIEW as u32]);
        b.set(0x0f, &[SCISSOR as u32]);
        // One sample a pixel, in its middle, or four. All that was drawn
        // before is in memory (`all_anew`): their number may change.
        let four = self.place.four;
        b.set(0x0d, &[four.map_or(0, |_| 2 << 1)]);
        b.set(0x18, &[four.map_or(1, u32::from)]);
        const MIDDLE: u32 = 0x8888_8888;
        let mut middles = [MIDDLE; 8];
        middles[7] &= 0xff_ffff;
        if four.is_some() {
            middles[6] = PLACES;
        }
        b.set(0x11c, &middles);

        // Steps of the depths there are, or of those they stand for. Not
        // for points and lines, which the card leaves out itself.
        let moved = self.live.offset;
        let (mut moves, mut few, mut by) = (0, 0, [0; 2]);
        if moved != Offset::default() {
            let steps = if moved.least > 0.0 {
                moved.steps * moved.least
            } else {
                moved.steps
            };
            moves = 1 << 9;
            few = u32::from(moved.least > 0.0) << 11;
            by = [steps, moved.slope].map(f32::to_bits);
        }
        // Covered by samples: lines are rectangles then, a pixel wide, for
        // there are none without a width.
        let (wide, by_samples) = match four {
            Some(_) => (1 << 7 << 12, 1 << 12),
            None => (0, 0),
        };
        // The size of a point comes with its corner.
        b.set(0x13, &[few | wide | u32::from(!self.flat) << 1, 0, 0]);
        let cull = match self.state.cull {
            Cull::Both => 0,
            Cull::None => 1,
            Cull::Front => 2,
            Cull::Back => 3,
        };
        let against = u32::from(self.state.front_against_clock) << 21;
        let cut = u32::from(self.part.is_some()) << 1;
        let deep = u32::from(!self.flat) * (1 << 26 | 1);
        b.set(
            0x50,
            &[
                against | cull << 16 | by_samples | moves | cut | deep,
                by[0],
                by[1],
                0,
            ],
        );
        let groups = self.kernel.groups;
        let mut sprite = 0;
        if let (true, Some(n)) = (points, self.kernel.sprite) {
            sprite = 1 << n;
        }
        // All four numbers of each group are in use.
        let four = u64::MAX.checked_shr(64 - 2 * groups).unwrap_or(0);
        b.set(
            0x1f,
            &[
                1 << 29 | 1 << 28 | groups << 22 | groups.div_ceil(2).max(1) << 11 | 1 << 5,
                sprite,
                0,
                four as u32,
                (four >> 32) as u32,
            ],
        );
        b.set(0x51, &[0; 10]);
    }

    fn put_depths(&self, b: &mut Batch<impl Io>) {
        let at = &self.place;
        let stencils = at.stencils.filter(|_| self.state.stencil.is_some());
        let (w, h) = at.told();
        let size = (h - 1) << 18 | (w - 1) << 4;
        // Everything before is done and in memory: they may change.
        if self.depth.is_some() || stencils.is_some() {
            let writes = 1 << 28 | u32::from(stencils.is_some()) << 27;
            let (pitch, lines) = at.depth_tiles();
            let kind = 1 << 29 | writes | 1 << 18 | (pitch - 1);
            b.set(0x05, &[kind, at.depths_at, 0, size, 0, 0, apart(lines)]);
        } else {
            b.set(0x05, &[7 << 29 | 1 << 18, 0, 0, 0, 0, 0, 0]);
        }
        b.set(0x07, &[0; 4]); // no coarse depths
        b.set(
            0x06,
            &stencils.map_or([0; 4], |(place, pitch)| {
                let lines = match at.four {
                    Some(_) => tiles::four_stencils(at.w, at.h).1,
                    None => at.h.next_multiple_of(64),
                };
                [1 << 31 | (pitch - 1), place, 0, apart(lines)]
            }),
        );
        b.set(0x04, &[0; 2]);
        b.set(0x4e, &self.depth_and_stencils());
        b.set(0x52, &[0; 4]);
        b.set(0x4c, &[0]);
    }

    fn put_pixels(&self, b: &mut Batch<impl Io>) {
        let (kernel, groups) = (self.kernel, self.kernel.groups);
        let (textures, views) = (self.textures.len() as u32, kernel.views.len() as u32);
        // Where a pixel lies comes along always: a program that begins with
        // its header alone may hang the card (volume 16, 0877).
        b.set(0x14, &[1 << 11]);
        // Eight pixels at once.
        b.set(
            0x20,
            &[
                CODE as u32 * PAGE,
                0,
                textures.div_ceil(4) << 27 | (1 + textures + views) << 18,
                0,
                0,
                (self.crew.pixels - 1) << 23 | 1,
                kernel.numbers << 16,
                0,
                0,
                0,
                0,
            ],
        );
        // Whether it leaves pixels out, asks for depths, has numbers.
        let wants = u32::from(kernel.kills) << 28 | u32::from(kernel.deep) << 24;
        b.set(0x4f, &[1 << 31 | wants | u32::from(groups != 0) << 8]);
        let mix = self.factors().map_or(0, |[from, to, from_a, to_a]| {
            1 << 29 | from_a << 24 | to_a << 19 | from << 14 | to << 9 | 1 << 7
        });
        let writes = u32::from(self.state.write != [false; 4]) << 30;
        b.set(0x4d, &[writes | mix]);
        b.set(0x24, &[BLENDING as u32 | 1]);
        let color = if self.given() { GIVEN_COLOR } else { NO_COLOR };
        b.set(0x0e, &[color as u32 | 1]);
        b.set(0x23, &[DEPTH_RANGE as u32]);
        b.set(0x119, &[0; 3]);
        // Samplers, then surfaces; for the vertex program the latter only.
        for op in 0x2b..0x2f {
            b.set(op, &[0]);
        }
        b.set(0x2f, &[if textures != 0 { SAMPLERS as u32 } else { 0 }]);
        let table = self.vertices.as_ref().map_or(0, |_| VERTEX_TABLE as u32);
        b.set(0x26, &[table]);
        for op in 0x27..0x2a {
            b.set(op, &[0]);
        }
        b.set(0x2a, &[BINDING as u32]);
    }
}

/// Commands on their way into the render engine's ring.
struct Batch<'a, D: Io> {
    io: &'a mut D,
    n: usize,
}
impl<D: Io> Batch<'_, D> {
    fn emit(&mut self, data: &[u32]) {
        for &v in data {
            self.io.store(DRAW.page, self.n, v);
            self.n += 1;
        }
    }
    /// One of the 3DSTATE commands.
    fn set(&mut self, op: u32, data: &[u32]) {
        self.emit(&[0x7800_0000 | op << 16 | (data.len() as u32 - 1)]);
        self.emit(data);
    }
}
