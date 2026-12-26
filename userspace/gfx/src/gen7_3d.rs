// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Triangles with programs on Ivy Bridge's render engine (PRM volume 2
//! part 1). The CPU runs the vertex program; the card cuts, places, hides
//! and blends the triangles and runs the pixel program on every pixel.
//!
//! So far only tried out, when the driver starts: pictures in memory that
//! nobody sees, each with one more thing the card has not done before, and
//! compared with the same picture drawn by the CPU. No program on the
//! system can ask for them.
use super::*;
use alloc::{vec, vec::Vec};
use core::fmt::Arguments;
use sefar_3d::{
    Area, Attribute, Blend, Change, Compare, Cull, Depth, Draw, Drawn, Factor, Format, Indices,
    Layout, Levels, Live, Look, Marks, Offset, Pipeline, Program, Reference, Renderer, Small,
    Stage, State, Stencil, Sum, Target, Texture, Topology, Wrap, cube_programs, dream_programs,
    level_programs, picture_programs,
    shader::{Block, End, One, Op, Port, Special, Two},
    test_numbers, test_programs, tiles,
    wire::{self, MOST_BUFFERS, MOST_UNIFORMS, Part, Stored},
};

#[path = "gen7_rest.rs"]
pub(super) mod rest;
#[allow(dead_code)]
#[path = "../../../examples/cube/src/room.rs"]
pub(super) mod room;
#[allow(dead_code)]
#[path = "../../../examples/cube/src/scene.rs"]
pub(super) mod scene;
#[path = "gen7_vertex.rs"]
pub(super) mod vertex;
use vertex::{How, Shape, VERTICES, Work, attribute, numbers};

/// The pictures are this wide and high.
pub(super) const SIDE: u32 = 240;
pub(super) const PIXELS: usize = (SIDE * SIDE) as usize;

/// Pages for this, after the engines' own.
const TABLES: usize = super::PAGES;
/// In the work of a draw, by its pages: the tables, the program, uniform
/// numbers, corners.
const CODE: usize = 1;
const CODE_PAGES: usize = 8;
const GIVEN: usize = CODE + CODE_PAGES;
/// Each buffer begins on a line of 64 bytes.
const GIVEN_PAGES: usize = (MOST_UNIFORMS + MOST_BUFFERS * 16).div_ceil(1024);
pub(super) const CORNERS_FROM: usize = GIVEN + GIVEN_PAGES;
const CORNER_LIST: usize = TABLES + CORNERS_FROM;
const COLORS: usize = CORNER_LIST + 4;
const DEPTHS: usize = COLORS + PIXELS.div_ceil(1024);
const TEXELS: usize = DEPTHS
    + (SIDE as usize * 4).next_multiple_of(128) * (SIDE as usize).next_multiple_of(32) / 4096;
const TEXEL_PAGES: usize = (scene::PICTURE * scene::PICTURE) as usize / 1024;
/// Twice what stencils take, for a card that counts their lines in another
/// way.
const STENCILS: usize = TEXELS + TEXEL_PAGES;
const STENCIL_PAGES: usize =
    2 * (SIDE as usize).next_multiple_of(128) * (SIDE as usize).next_multiple_of(64) / 4096;
pub const PAGES: usize = STENCILS + STENCIL_PAGES - TABLES;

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
/// Words of a program: past its end the card still reads 128 bytes.
pub(super) const MOST_CODE: usize = CODE_PAGES * 1024 - 32;

/// The card, as sefar-3d wants it.
struct Trial<'a, D: Io> {
    engine: &'a mut Engine,
    io: &'a mut D,
    /// Corners are given to the card in pixels, nothing is cut.
    flat: bool,
    /// Where the near side is: the manual names two ways and explains one.
    near: u32,
    /// Places in textures are cut where they are rounded else, and the
    /// other way round.
    turned: bool,
    /// Programs that leave pixels out keep them all.
    all_stay: bool,
    /// Lines less than they should be from one side of a cube to the next.
    closer: u32,
    how: How,
    /// Depths and stencils go to the card as the target has them, and come
    /// back; everything is drawn as it comes. They lie like this.
    kept: Option<rest::Tiles>,
    /// Microseconds of the engine alone.
    drew: u64,
}

/// Words into the pages from `first` on, and out to memory.
pub(super) fn fill(io: &mut impl Io, first: usize, words: impl Iterator<Item = u32>) {
    let mut n = 0;
    for v in words {
        io.store(first + n / 1024, n % 1024, v);
        n += 1;
    }
    for page in 0..n.div_ceil(1024) {
        io.publish(first + page, (n - page * 1024).min(1024));
    }
}

/// Where the things of a draw are, for the CPU (its number of the first
/// page) and for the card.
#[derive(Clone, Copy)]
pub(super) struct Place {
    /// The tables, the program, then the corners.
    pub work: usize,
    pub work_at: u32,
    pub corner_pages: usize,
    pub depths: usize,
    pub depths_at: u32,
    /// For the card, and bytes from line to line as it is told.
    pub stencils: Option<(u32, u32)>,
    pub colors_at: u32,
    /// Pixels from line to line, and whether red comes first.
    pub pitch: u32,
    pub rgba: bool,
    pub w: u32,
    pub h: u32,
}
const PLACE: Place = Place {
    work: TABLES,
    work_at: OWN + TABLES as u32 * PAGE,
    corner_pages: COLORS - CORNER_LIST,
    depths: DEPTHS,
    depths_at: OWN + DEPTHS as u32 * PAGE,
    stencils: None,
    colors_at: OWN + COLORS as u32 * PAGE,
    pitch: SIDE,
    rgba: false,
    w: SIDE,
    h: SIDE,
};

/// The depth buffer comes in tiles of 128 bytes by 32 lines ("Y"): bytes of
/// a line, and lines, in whole ones. Their order is the card's business:
/// they are filled with one number and never read here.
fn depth_tiles(w: u32, h: u32) -> (u32, u32) {
    ((w * 4).next_multiple_of(128), h.next_multiple_of(32))
}
pub(super) fn depth_pages(w: u32, h: u32) -> usize {
    let (pitch, lines) = depth_tiles(w, h);
    (pitch * lines).div_ceil(PAGE) as usize
}

/// One draw over a whole picture, with everything it needs.
pub(super) struct Picture<'a> {
    pub place: Place,
    pub state: &'a State,
    pub live: Live,
    pub topology: Topology,
    /// The test, and what every pixel's depth is before; none: what the
    /// draw before left.
    pub depth: Option<(Depth, Option<f32>)>,
    pub kernel: &'a eu::Kernel,
    /// For each corner x, y, z, w and the program's numbers: so many.
    pub each: usize,
    pub corners: &'a [u32],
    /// For each of the program's: where the card finds it, and what it is.
    pub textures: &'a [(u32, Stored)],
    /// The words of each of its uniform buffers.
    pub uniforms: &'a [&'a [u32]],
    pub turned: bool,
    /// Corners are given to the card in pixels, nothing is cut.
    pub flat: bool,
    pub near: u32,
    pub crew: Crew,
    /// None: all of the picture.
    pub part: Option<Part>,
    /// The card works the corners out. `corners` are vertices then, as they
    /// come.
    pub vertices: Option<Vertices<'a>>,
}

pub(super) struct Vertices<'a> {
    pub program: &'a eu::vertex::Corners,
    /// For each thing that is fetched, see `element`.
    pub elements: &'a [[u32; 2]],
    /// Bytes.
    pub stride: u32,
    /// Three for each triangle. None: as they come.
    pub order: Option<&'a [u32]>,
    pub uniforms: &'a [&'a [u32]],
    /// Instead of the picture's `corners` and `order`. The card reads nothing
    /// past the end of the vertices, whatever number one has (volume 2 part
    /// 1, 2.3: "will return 0's for all elements").
    pub there: Option<There>,
}

/// Bytes from one vertex to the next (volume 2 part 1, 2.3).
const _: () =
    assert!(wire::MOST_STRIDE <= 2048 && wire::MOST_ATTRIBUTES == eu::vertex::MOST_FETCHED);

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

impl<D: Io> Renderer for Trial<'_, D> {
    fn name(&self) -> &str {
        "HD Graphics 4000"
    }

    /// The depths are not handed back.
    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
        if let Some(tiles) = self.kept {
            return self.draw_kept(p, d, to, tiles);
        }
        if (to.width, to.height, to.pitch) != (SIDE, SIDE, SIDE) || to.color.len() < PIXELS {
            return Err("a picture of this size");
        }
        let part = wire::part(d, SIDE, SIDE)?;
        let depth = match (p.state.depth, &to.depth) {
            (Some(test), Some(all)) => {
                let first = *all.first().ok_or("no depths")?;
                if all.iter().any(|v| v.to_bits() != first.to_bits()) {
                    return Err("depths from another draw");
                }
                Some((test, Some(first)))
            }
            _ => None,
        };
        let mut kernel = eu::compile_for(&p.pixel, p.pixel.small_ones(d.textures))?;
        if self.all_stay {
            kernel.leave_nothing_out();
        }
        let work = match self.how {
            How::Own => Some(Work::own(p, d)?),
            _ => None,
        };
        let mut all = match &work {
            Some(_) => Vec::new(),
            None => sefar_3d::corners(p, d)?,
        };
        let each = 4 + p.pixel.inputs.len();
        if self.flat {
            for c in all.chunks_mut(each) {
                let at = |v: f32| (v / c[3] + 1.0) * 0.5 * SIDE as f32;
                let place = [at(c[0]), at(c[1]), c[2] / c[3], 1.0];
                c[..4].copy_from_slice(&place);
            }
        }
        if all.is_empty() && work.is_none() {
            return Ok(Drawn::default());
        }
        let mut textures = Vec::new();
        let mut page = 0;
        for binding in &p.pixel.textures {
            let given = d.textures.iter().find(|t| t.0 == *binding);
            let from = given.ok_or("a texture that was not given")?.1;
            let to = Stored::new(&from, (TEXELS + page) * 1024);
            page += to.words().div_ceil(1024);
            if page > TEXEL_PAGES {
                return Err("textures this large");
            }
            // Whoever worked on the corners found that all of them fit.
            let layout = from.layout();
            let line = |n: u32| {
                let l = &from.texels[(n * from.pitch) as usize..];
                let own = l[..layout.wide() as usize].iter().copied();
                own.chain(core::iter::repeat(0)).take(to.pitch() as usize)
            };
            let (apart, closer) = (layout.apart(), self.closer);
            let lines = (0..layout.lines()).filter(|n| n % apart < apart - closer);
            fill(self.io, to.at / 1024, lines.flat_map(line));
            textures.push((OWN + to.at as u32 * 4, to));
        }
        let given = numbers(&p.pixel, d);
        let uniforms: Vec<&[u32]> = given.iter().map(|n| &n[..]).collect();
        let bits: Vec<u32> = all.iter().map(|v| v.to_bits()).collect();
        let work = match self.how {
            How::Through | How::Turned => {
                let turned = self.how == How::Turned;
                Some(Work::through(&bits, each, kernel.groups, turned))
            }
            _ => work,
        };
        let more = work.as_ref().map_or(Vec::new(), Work::uniforms);
        let picture = Picture {
            place: PLACE,
            state: &p.state,
            live: Live::default(),
            topology: Topology::Triangles,
            depth,
            kernel: &kernel,
            each,
            corners: work.as_ref().map_or(&bits, |w| &w.words),
            vertices: work.as_ref().map(|w| w.vertices(&more)),
            textures: &textures,
            uniforms: &uniforms,
            turned: self.turned,
            flat: self.flat,
            near: self.near,
            crew: Crew::FEW,
            part,
        };
        let count = picture.prepare(self.io)?;
        fill(self.io, COLORS, to.color[..PIXELS].iter().copied());

        let serial = self.engine.next()?;
        let start = self.io.now();
        awake(self.io, |io| {
            if !wait(io, WAKE_MODE, 32, 32) {
                return Err("the render engine cannot be kept awake");
            }
            let words = picture.put(io, None, serial);
            DRAW.run(io, words, serial, &mut Stages::default())
        })?;
        self.drew = self.io.now().wrapping_sub(start);
        for (n, v) in to.color[..PIXELS].iter_mut().enumerate() {
            *v = self.io.load(COLORS + n / 1024, n % 1024);
        }
        Ok(Drawn {
            triangles: count,
            pixels: 0,
        })
    }
}

/// Vertices in memory the card has already: card addresses.
#[derive(Clone, Copy)]
pub(super) struct There {
    pub vertices: u32,
    pub bytes: u32,
    pub order: Option<u32>,
    pub count: u32,
}

impl Picture<'_> {
    /// Whether it needs the numbers for stencils and the color that is
    /// given.
    fn given(&self) -> bool {
        use Factor::{Given, GivenAlpha, LessGiven, LessGivenAlpha};
        let asks = |f: Factor| matches!(f, Given | GivenAlpha | LessGiven | LessGivenAlpha);
        let mixes = self.state.blend.is_some_and(|b| {
            let ((a, _, b), (c, _, d)) = (b.color, b.alpha);
            [a, b, c, d].into_iter().any(asks)
        });
        self.state.stencil.is_some() || mixes
    }
    /// Four numbers of the place, then the program's in groups of four.
    fn stride(&self) -> usize {
        4 + self.kernel.groups as usize * 4
    }
    fn count(&self) -> u32 {
        match &self.vertices {
            Some(Vertices { there: Some(t), .. }) => t.count,
            Some(v) => v.order.map_or(self.vertex_count(v), |o| o.len() as u32),
            None => (self.corners.len() / self.each) as u32,
        }
    }
    fn vertex_count(&self, v: &Vertices) -> u32 {
        self.corners.len() as u32 * 4 / v.stride
    }
    /// The word of the program's pages where the one for vertices begins.
    fn vertex_code(&self) -> usize {
        (self.kernel.words.len() + 32).next_multiple_of(16)
    }
    /// All buffers of uniform numbers, the pixel program's first.
    fn numbers(&self) -> impl Iterator<Item = &[u32]> {
        let more = self.vertices.iter().flat_map(|v| v.uniforms);
        self.uniforms.iter().chain(more).copied()
    }

    /// Everything but the colors goes where the card finds it. Returns how
    /// many triangles there are.
    pub fn prepare(&self, io: &mut impl Io) -> Done<u32> {
        let (at, stride) = (&self.place, self.stride());
        if self.kernel.words.len() > MOST_CODE {
            return Err("a program this long");
        }
        let room = at.corner_pages * 1024;
        if self.vertices.as_ref().is_some_and(|v| v.there.is_some()) {
            // Nothing to bring.
        } else if let Some(v) = &self.vertices {
            let order = v.order.unwrap_or(&[]);
            let from = self.corners.len().next_multiple_of(16);
            if from + order.len() > room {
                return Err("too many corners");
            }
            let all = self.corners.iter().chain(core::iter::repeat(&0));
            let all = all.take(from).chain(order).copied();
            fill(io, at.work + CORNERS_FROM, all);
        } else {
            if self.each > stride || self.count() as usize * stride > room {
                return Err("too many corners");
            }
            let corner = |c| core::iter::chain(c, core::iter::repeat(&0)).take(stride);
            let corners = self.corners.chunks_exact(self.each).flat_map(corner);
            fill(io, at.work + CORNERS_FROM, corners.copied());
        }
        let mut code = self.kernel.words.clone();
        for &(word, texture, axis) in &self.kernel.sizes {
            let t = self.textures.get(texture as usize).ok_or("no texture")?.1;
            let size = if axis == 0 { t.width } else { t.height };
            code[word] = (size as f32).to_bits();
        }
        // The card reads a little further than a program goes.
        code.extend([0; 32]);
        if let Some(v) = &self.vertices {
            code.resize(self.vertex_code(), 0);
            code.extend(v.program.kernel.words.iter().chain(&[0; 32]));
            if code.len() > CODE_PAGES * 1024 {
                return Err("two programs this long");
            }
        }
        fill(io, at.work + CODE, code.into_iter());
        let count: usize = self.numbers().map(|u| u.len()).sum();
        if count > MOST_UNIFORMS || self.numbers().count() > MOST_BUFFERS {
            return Err("this many uniform numbers");
        }
        // The rest of the last line of each are zeros.
        let lines = self.numbers().flat_map(|u| {
            let own = u.iter().copied().chain(core::iter::repeat(0));
            own.take(u.len().next_multiple_of(16).max(16))
        });
        fill(io, at.work + GIVEN, lines);
        if let Some((_, Some(v))) = self.depth {
            let (pitch, lines) = depth_tiles(at.w, at.h);
            let words = (pitch * lines / 4) as usize;
            fill(io, at.depths, core::iter::repeat_n(v.to_bits(), words));
        }
        self.put_tables(io);
        io.publish(at.work, 1024);
        Ok(self.count() / 3)
    }

    fn put_tables(&self, io: &mut impl Io) {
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
            if t.look.depth {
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
        // 2D, B8G8R8A8, linear.
        put(
            SURFACE,
            &[
                1 << 29 | if at.rgba { 0xc7 } else { 0xc0 } << 18,
                at.colors_at,
                (at.h - 1) << 16 | (at.w - 1),
                at.pitch * 4 - 1,
                0,
                1 << 16,
                0,
                0,
            ],
        );
    }

    /// The commands, `ahead` in front of them.
    pub fn put(&self, io: &mut impl Io, ahead: Option<[u32; 6]>, serial: u32) -> usize {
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
        b.set(
            0x13,
            &[
                format | moves | place | against,
                cull << 29 | cut,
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
        b.set(0x14, &[1 << 29 | 1 << 11 | wants, 0]);
        b.set(0x1e, &[0, 0]);
        // The engine is idle and flushed: the depth buffer may change.
        if tests_depth || stencils.is_some() {
            let marks = u32::from(stencils.is_some()) << 27;
            b.set(
                0x05,
                &[
                    1 << 29 | 1 << 28 | marks | 1 << 18 | (depth_tiles(at.w, at.h).0 - 1),
                    at.depths_at,
                    (at.h - 1) << 18 | (at.w - 1) << 4,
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
            return b.close((at.w, at.h), shape, self.count(), serial);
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
        b.close((at.w, at.h), shape(self.topology), count, serial)
    }
}

// ---- The tests, from the simplest to the cube ----

/// The card's picture beside the CPU's.
#[derive(Debug, Default, PartialEq, Clone, Copy)]
pub(super) struct Match {
    /// The largest difference of a color where both agree, of 255.
    pub worst: u32,
    /// Pixels that have what a neighbour should have: an edge one further.
    pub moved: usize,
    pub wrong: usize,
    /// The first wrong one: x, y, what is there, what should be.
    pub first: Option<(usize, usize, u32, u32)>,
}
/// Largest difference of a color that still counts as the same. The two
/// round differently; bytes are 1/255 apart.
const CLOSE: u32 = 2;
const MOST_MOVED: usize = 100;

impl Match {
    pub fn new(card: &[u32], cpu: &[u32], side: usize) -> Self {
        let far = |a: u32, b: u32| {
            let one = |s: u32| (a >> s & 255).abs_diff(b >> s & 255);
            one(0).max(one(8)).max(one(16)).max(one(24))
        };
        let high = cpu.len() / side;
        let mut m = Self::default();
        for (n, (&a, &b)) in card.iter().zip(cpu).enumerate() {
            let d = far(a, b);
            if d <= CLOSE {
                m.worst = m.worst.max(d);
                continue;
            }
            let (x, y) = (n % side, n / side);
            let mut around = (y.saturating_sub(1)..(y + 2).min(high))
                .flat_map(|y| (x.saturating_sub(1)..(x + 2).min(side)).map(move |x| y * side + x));
            if around.any(|at| far(a, cpu[at]) <= CLOSE) {
                m.moved += 1;
            } else {
                m.wrong += 1;
                m.first.get_or_insert((x, y, a, b));
            }
        }
        m
    }
    pub fn good(&self) -> bool {
        self.wrong == 0 && self.moved <= MOST_MOVED
    }
}

/// Steps of the worked out picture which end alike everywhere.
pub(super) const FEW: i32 = 6;

/// Eight numbers a corner: x, y, z, w and a color.
type Corners = Vec<[f32; 8]>;

/// A program with four numbers to look at and nothing else to do.
fn program(stage: Stage, registers: u32, ops: Vec<Op>, inputs: u32, colors: u32) -> Program {
    let port = |n: u32, reg| Port {
        location: n / 4,
        component: n % 4,
        reg,
        flat: false,
    };
    Program {
        stage,
        blocks: vec![Block {
            ops,
            end: End::Done,
        }],
        registers,
        constants: Vec::new(),
        initial: Vec::new(),
        inputs: (0..inputs).map(|n| port(n, n)).collect(),
        outputs: (0..4).map(|n| port(n, colors + n)).collect(),
        special_in: Vec::new(),
        special_out: match stage {
            Stage::Vertex => vec![(Special::Position, 0)],
            Stage::Fragment => Vec::new(),
        },
        buffers: Vec::new(),
        textures: Vec::new(),
        cubes: 0,
        kills: false,
    }
}

/// Every operation the compiler knows, on the numbers from the corners.
fn sums() -> Program {
    use {One::*, Two::*};
    let constants = [8.0f32, 0.125, 0.75, 5.0, 0.2, 0.3, 0.55, 1.0, 0.0];
    const C: u32 = 40;
    let two = Op::Two;
    let one = Op::One;
    let mut p = program(
        Stage::Fragment,
        C + constants.len() as u32,
        vec![
            // Red: steps up to the middle, a root after it.
            two(Mul, 4, C, 0),
            one(Floor, 5, 4),
            two(Mul, 6, 5, C + 1),
            one(Sqrt, 7, 1),
            two(Lt, 8, 0, 1),
            Op::Select(9, 8, 6, 7),
            // Green: how far two are apart, within bounds.
            two(Sub, 10, 0, 1),
            one(Abs, 11, 10),
            two(Min, 12, 11, C + 2),
            two(Max, 13, C + 5, 12),
            two(Sub, 14, C + 7, 13),
            // Blue: steps the other way; a part of the picture turned.
            two(Mul, 15, 2, C + 3),
            one(Ceil, 16, 15),
            two(Div, 17, 16, C + 3),
            two(Le, 18, C + 6, 1),
            two(Le, 19, 0, C + 6),
            two(And, 20, 18, 19),
            one(Not, 21, 20),
            one(Neg, 22, 17),
            two(Add, 23, C + 7, 22),
            Op::Select(24, 21, 17, 23),
            // Opacity: a quotient of two that change.
            two(Add, 25, 1, C + 7),
            two(Div, 26, C + 7, 25),
            two(Eq, 27, 26, C + 8),
            two(Lt, 28, C + 4, 3),
            two(Or, 29, 27, 28),
            two(Xor, 30, 29, 28),
            Op::Select(31, 30, C + 8, 26),
        ],
        4,
        0,
    );
    p.constants = (C..)
        .zip(constants)
        .map(|(r, v)| (r, v.to_bits()))
        .collect();
    for (o, reg) in p.outputs.iter_mut().zip([9, 14, 24, 31]) {
        o.reg = reg;
    }
    p
}

/// How much of leaving pixels out a test tries: a real card got stuck there
/// and could not say in what.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    /// The longer message alone; nobody is left out.
    Header,
    Holes,
    All,
}

pub(super) struct Test {
    name: &'static str,
    corners: Corners,
    state: State,
    pixel: Program,
    textures: Vec<Texels>,
    uniforms: Vec<(u32, Vec<u8>)>,
    flat: bool,
    out: Out,
    /// Where in the picture, and what of that may change.
    view: Area,
    scissor: Option<Area>,
    /// Other corners than these pictures have else.
    shape: Option<Shape>,
    topology: Topology,
    live: Live,
    /// What its programs are read from, if an order is to have them.
    words: [Vec<u32>; 2],
}
const WHOLE: Area = (0, 0, SIDE, SIDE);

/// A texture of its own, its lines as `Layout` has them.
struct Texels {
    layout: Layout,
    texels: Vec<u32>,
    look: Look,
}
fn one_level(width: u32, height: u32, texels: Vec<u32>, look: Look) -> Texels {
    Texels {
        layout: Layout {
            width,
            height,
            levels: 1,
            cube: false,
        },
        texels,
        look,
    }
}

const RED: [f32; 4] = [1.0, 0.1, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 0.9, 0.2, 0.8];
const BLUE: [f32; 4] = [0.1, 0.0, 1.0, 0.5];
const WHITE: [f32; 4] = [1.0; 4];

/// The colors of its corners and nothing else.
fn plain(name: &'static str, corners: Corners) -> Test {
    Test {
        name,
        corners,
        state: State::default(),
        pixel: program(Stage::Fragment, 4, Vec::new(), 4, 0),
        textures: Vec::new(),
        uniforms: Vec::new(),
        flat: false,
        out: Out::All,
        view: WHOLE,
        scissor: None,
        shape: None,
        topology: Topology::Triangles,
        live: Live::default(),
        words: Default::default(),
    }
}

fn tests() -> Vec<Test> {
    let at = |p: [f32; 4], c: [f32; 4]| [p[0], p[1], p[2], p[3], c[0], c[1], c[2], c[3]];
    let test = plain;
    // Off the pixel grid, so that no sample lies on an edge.
    let triangle = vec![
        at([-0.81, -0.72, 0.5, 1.0], RED),
        at([0.77, -0.53, 0.5, 1.0], GREEN),
        at([-0.13, 0.86, 0.5, 1.0], BLUE),
    ];
    let depth = |test| Some(Depth { test, write: true });
    let square = |c: [[f32; 4]; 4]| {
        let e = 0.913;
        let p = [[-e, -e], [e, -e], [e, e], [-e, e]];
        [0, 1, 2, 0, 2, 3].map(|n: usize| at([p[n][0], p[n][1], 0.5, 1.0], c[n]))
    };
    vec![
        Test {
            flat: true,
            ..test("numbers between the corners", triangle.clone())
        },
        test("the view", triangle),
        test(
            "distance",
            vec![
                at([-0.81, -0.72, 0.5, 1.0], RED),
                at([2.77, -1.53, 2.0, 3.0], GREEN),
                at([-0.53, 5.06, 3.0, 6.0], BLUE),
            ],
        ),
        test(
            "cutting at the sides",
            vec![
                at([-2.31, -0.72, 0.5, 1.0], RED),
                at([1.97, -3.53, 0.5, 1.0], GREEN),
                at([0.43, 2.86, 0.5, 1.0], BLUE),
            ],
        ),
        test(
            "cutting near and far",
            vec![
                at([-0.81, -0.72, -0.41, 1.0], RED),
                at([0.77, -0.53, 0.52, 1.0], GREEN),
                at([-0.13, 0.86, 1.57, 1.0], BLUE),
            ],
        ),
        Test {
            state: State {
                cull: Cull::Back,
                ..State::default()
            },
            ..test(
                "which side faces us",
                vec![
                    at([-0.91, -0.72, 0.5, 1.0], RED),
                    at([-0.13, -0.53, 0.5, 1.0], RED),
                    at([-0.53, 0.86, 0.5, 1.0], RED),
                    at([0.11, -0.72, 0.5, 1.0], BLUE),
                    at([0.47, 0.86, 0.5, 1.0], BLUE),
                    at([0.87, -0.53, 0.5, 1.0], BLUE),
                ],
            )
        },
        Test {
            state: State {
                depth: depth(Compare::Less),
                ..State::default()
            },
            ..test(
                "what hides what",
                vec![
                    at([-0.91, -0.82, 0.11, 1.0], RED),
                    at([0.93, -0.53, 0.93, 1.0], RED),
                    at([-0.73, 0.86, 0.21, 1.0], RED),
                    at([0.91, 0.82, 0.13, 1.0], GREEN),
                    at([-0.93, 0.53, 0.91, 1.0], GREEN),
                    at([0.73, -0.86, 0.23, 1.0], GREEN),
                    at([-0.31, -0.22, 0.97, 1.0], WHITE),
                    at([0.33, -0.23, 0.97, 1.0], WHITE),
                    at([0.03, 0.36, 0.97, 1.0], WHITE),
                ],
            )
        },
        Test {
            pixel: sums(),
            ..test(
                "a program's sums",
                square([
                    [0.0, 0.1, 0.0, 0.0],
                    [1.0, 0.0, 0.3, 1.0],
                    [0.9, 1.0, 1.0, 0.6],
                    [0.1, 0.8, 0.6, 0.2],
                ])
                .into(),
            )
        },
    ]
}

// Textures: a second row of tests with an answer of its own.

/// `n` texels up and down again, so that the ends fit together, and never
/// far from one to the next. Moved, or both directions would look alike.
fn hill(i: u32, n: u32) -> u32 {
    let i = (i + n / 4) % n;
    i.min(n - i) * 480 / n
}
/// What a difference in a place cannot change much.
fn smooth(w: u32, h: u32) -> Vec<u32> {
    let texel = |n: u32| {
        let (a, b) = (hill(n % w, w), hill(n / w, h));
        (255 - b / 2) << 24 | a << 16 | b << 8 | ((a + 255 - b) / 2)
    };
    (0..w * h).map(texel).collect()
}
/// No two neighbours alike.
fn rough(w: u32, h: u32) -> Vec<u32> {
    let texel = |n: u32| (n % w).wrapping_mul(0x254d_6511) ^ (n / w).wrapping_mul(0x5931_9b47);
    (0..w * h).map(texel).collect()
}

/// Every texture at the same place, or the second at the other two
/// numbers; each as strong as the others.
fn looking(textures: u32, apart: bool) -> Program {
    let mut ops = Vec::new();
    let part = 8 + textures * 4;
    let end = part + 1;
    for t in 0..textures {
        let (at, to) = (if apart { t * 2 } else { 0 }, 8 + t * 4);
        ops.push(Op::Sample {
            to,
            texture: t,
            at: [at, at + 1],
            deep: None,
            level: None,
        });
        for n in 0..4 {
            let (one, sum) = (end + n, 4 + n);
            ops.push(Op::Two(Two::Mul, one, to + n, part));
            ops.push(match t {
                0 => Op::One(One::Copy, sum, one),
                _ => Op::Two(Two::Add, sum, sum, one),
            });
        }
    }
    let mut p = program(Stage::Fragment, end + 4, ops, 4, 4);
    p.constants = vec![(part, (1.0 / textures as f32).to_bits())];
    p.textures = (0..textures).collect();
    p
}

fn look(linear: bool, wrap: [Wrap; 2]) -> Look {
    Look {
        linear,
        wrap,
        ..Look::default()
    }
}

/// A square with the places `from` to `to` of its textures.
fn wall(name: &'static str, from: f32, to: f32, textures: Vec<Texels>, apart: bool) -> Test {
    // Off the pixel grid.
    let (l, r) = (-0.913f32, 0.907f32);
    let at = |(x, y): (f32, f32)| {
        let place = |v: f32| from + (to - from) * (v - l) / (r - l);
        let (u, v) = (place(x), place(y));
        [x, y, 0.5, 1.0, u, v, v, u]
    };
    Test {
        name,
        corners: [(l, l), (r, l), (r, r), (l, l), (r, r), (l, r)]
            .map(at)
            .into(),
        state: State::default(),
        pixel: looking(textures.len() as u32, apart),
        textures,
        uniforms: Vec::new(),
        flat: false,
        out: Out::All,
        view: WHOLE,
        scissor: None,
        shape: None,
        topology: Topology::Triangles,
        live: Live::default(),
        words: Default::default(),
    }
}

fn texture_tests() -> Vec<Test> {
    use Wrap::{Clamp, Mirror, Repeat};
    let ends = [Clamp; 2];
    let many = (0..8).map(|n| {
        let (w, h) = (37 - n * 3, 5 + n * 4);
        let all = [Repeat, Mirror, Clamp];
        let look = Look {
            rgba: n % 3 == 1,
            depth: false,
            linear: n % 2 == 0,
            wrap: [all[n as usize % 3], all[n as usize / 3]],
            small: None,
        };
        one_level(w, h, smooth(w, h), look)
    });
    vec![
        wall(
            "the nearest texel",
            0.0,
            1.0,
            vec![one_level(16, 16, rough(16, 16), look(false, ends))],
            false,
        ),
        wall(
            "a mixture of four",
            0.0,
            1.0,
            vec![one_level(16, 16, smooth(16, 16), look(true, ends))],
            false,
        ),
        wall(
            "past the edges",
            -1.3,
            2.3,
            vec![
                one_level(16, 16, smooth(16, 16), look(true, [Repeat, Mirror])),
                one_level(20, 12, smooth(20, 12), look(true, [Clamp, Repeat])),
            ],
            true,
        ),
        wall("eight at once", -0.6, 1.4, many.collect(), false),
    ]
}

/// Triangles a pixel or two wide.
fn thin() -> Corners {
    let one = |n: u8| {
        let x = -0.87 + f32::from(n) * 0.0973;
        [(x, -0.88), (x + 0.0213, -0.87), (x + 0.31, 0.86)].map(|(x, y)| {
            let part = |v: f32| 0.013 + 0.971 * (v + 1.0) / 2.0;
            [x, y, 0.5, 1.0, part(y), part(x), 0.5, 1.0]
        })
    };
    (0..15).flat_map(one).collect()
}

/// Programs of several ways, functions and all else: a third row, with an
/// answer for each thing they use.
fn program_tests() -> Done<Vec<Test>> {
    let square = |z: f32, last: f32, e: f32| {
        let at = |(x, y): (f32, f32)| {
            // No row or column may lie just where a program decides.
            let part = |v: f32| 0.0031 + 0.9917 * (v + e) / (2.0 * e);
            [x, y, z, 1.0, part(x), part(y), 0.5, last]
        };
        [(-e, -e), (e, -e), (e, e), (-e, -e), (e, e), (-e, e)].map(at)
    };
    let programs = test_programs().into_iter();
    // The holes three times, each with one thing more.
    let programs = programs.flat_map(|(name, words)| {
        let parts = match name {
            "holes" => &[Out::Header, Out::Holes, Out::All][..],
            _ => &[Out::All],
        };
        parts.iter().map(move |&out| (name, words.clone(), out))
    });
    let all = programs.map(|(name, words, out)| {
        let mut state = State::default();
        let mut corners: Corners = square(0.5, 1.0, 0.913).into();
        let name = match (name, out) {
            ("ways", _) => "loops and lists",
            ("rings", _) => {
                // Over it thin ones that lean, with other numbers: an edge
                // goes through most of their squares.
                corners.extend(thin());
                "the pixels beside one"
            }
            ("steps", _) => "those in a program of several ways",
            ("sums", _) => "functions",
            ("whole", _) => "whole numbers",
            ("given", _) => "uniform numbers",
            ("holes", Out::Header) => {
                corners = square(0.5, 0.0, 0.913).into();
                "a message with a header"
            }
            ("holes", Out::Holes) => "holes",
            ("holes", Out::All) => {
                // One behind the other, to be seen through the holes only.
                state.depth = Some(Depth {
                    test: Compare::Less,
                    write: true,
                });
                corners.extend(square(0.7, 0.0, 0.807));
                "what is behind holes"
            }
            _ => {
                // One triangle shows its front, the other its back, and
                // both lean.
                corners = [
                    (-0.91, -0.72, 0.1, 0.0),
                    (-0.13, -0.53, 0.5, 1.0),
                    (-0.53, 0.86, 0.9, 0.4),
                    (0.11, -0.72, 0.3, 0.2),
                    (0.47, 0.86, 0.8, 0.9),
                    (0.87, -0.53, 0.2, 0.6),
                ]
                .map(|(x, y, z, v)| [x, y, z, 1.0, v, 0.0, 0.0, 0.0])
                .into();
                "where a pixel is"
            }
        };
        Ok(Test {
            name,
            corners,
            state,
            pixel: Program::new(&words, Stage::Fragment)?,
            textures: Vec::new(),
            uniforms: test_numbers().into(),
            flat: false,
            out,
            view: WHOLE,
            scissor: None,
            shape: None,
            topology: Topology::Triangles,
            live: Live::default(),
            words: Default::default(),
        })
    });
    all.collect()
}

// What came with step C3: a fourth row, each picture made of several draws
// over a ground that is not the same everywhere.

/// What a card does right beside programs and plain textures, each with
/// pictures of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct More {
    /// New colors with those that are there, and not all of them written.
    pub mixes: bool,
    /// Drawing in a part of the picture.
    pub parts: bool,
    /// Smaller levels of a texture.
    pub levels: bool,
    pub cubes: bool,
    pub cube_levels: bool,
}
impl More {
    fn each(self) -> [(bool, &'static str); 5] {
        [
            (self.mixes, "mixing with what is there"),
            (self.parts, "a part of the picture"),
            (self.levels, "levels of a texture"),
            (self.cubes, "cube textures"),
            (self.cube_levels, "levels of a cube texture"),
        ]
    }
    /// What an order asks for.
    pub fn asked(state: &State, part: bool, textures: &[Stored]) -> Self {
        let small = |t: &Stored| t.levels > 1 || t.look.small.is_some();
        Self {
            mixes: state.blend.is_some() || state.write != [true; 4],
            parts: part,
            levels: textures.iter().any(|t| small(t) && !t.cube),
            cubes: textures.iter().any(|t| t.cube),
            cube_levels: textures.iter().any(|t| small(t) && t.cube),
        }
    }
    /// The first thing a card that has `right` right lacks for this.
    pub fn beyond(self, right: Self) -> Option<&'static str> {
        let mut both = self.each().into_iter().zip(right.each());
        both.find(|(want, has)| want.0 && !has.0).map(|b| b.0.1)
    }
    pub fn with(self, o: Self, f: fn(bool, bool) -> bool) -> Self {
        Self {
            mixes: f(self.mixes, o.mixes),
            parts: f(self.parts, o.parts),
            levels: f(self.levels, o.levels),
            cubes: f(self.cubes, o.cubes),
            cube_levels: f(self.cube_levels, o.cube_levels),
        }
    }
}

struct Set {
    name: &'static str,
    draws: Vec<Test>,
    /// What it tells about; nothing else is to blame if it is wrong.
    about: More,
}
impl Set {
    fn draw(&self, by: &mut dyn Renderer) -> Result<Vec<u32>, &'static str> {
        picture(|to| {
            for (n, v) in smooth(SIDE, SIDE).into_iter().enumerate() {
                to.color[n] = v;
            }
            let mut all = Drawn::default();
            for t in &self.draws {
                if let Some(depth) = &mut to.depth {
                    depth.fill(1.0);
                }
                all = t.draw_on(by, to)?;
            }
            Ok(all)
        })
    }
    /// What its programs use.
    fn uses(&self) -> Done<eu::Uses> {
        let mut all = eu::Uses::default();
        for t in &self.draws {
            let small = |t: &Texels| t.look.small.is_some();
            let bits = t.textures.iter().zip(0..);
            let bits = bits.fold(0, |all, (t, n)| all | u32::from(small(t)) << n);
            all = all.either(eu::compile_for(&t.pixel, bits)?.uses);
        }
        Ok(all)
    }
}

/// A square with four numbers at each corner (left and right below, then
/// above), its places divided by the third of `at`.
fn sheet(name: &'static str, at: [[f32; 3]; 4], numbers: [[f32; 4]; 4], pixel: Program) -> Test {
    let corner = |n: usize| {
        let ([x, y, w], [a, b, c, d]) = (at[n], numbers[n]);
        [x * w, y * w, 0.5 * w, w, a, b, c, d]
    };
    Test {
        name,
        corners: [0, 1, 2, 2, 1, 3].map(corner).into(),
        state: State::default(),
        pixel,
        textures: Vec::new(),
        uniforms: Vec::new(),
        flat: false,
        out: Out::All,
        view: WHOLE,
        scissor: None,
        shape: None,
        topology: Topology::Triangles,
        live: Live::default(),
        words: Default::default(),
    }
}
/// Cell `n` of `across` by `down`, off the pixel grid and with some room.
fn cell(n: u32, across: u32, down: u32) -> [[f32; 3]; 4] {
    let part = |n: u32, of: u32, v: f32| -1.0 + 2.0 * (n as f32 + v) / of as f32;
    let xs = [0.043, 0.957].map(|v| part(n % across, across, v) + 0.0007);
    let ys = [0.043, 0.957].map(|v| part(n / across, down, v) + 0.0011);
    [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y): (usize, usize)| [xs[x], ys[y], 1.0])
}

/// The blue of each level: far enough from the next to be told apart, near
/// enough that a mixture may be as rough as 1/32.
const BLUES: [u32; 8] = [70, 125, 85, 150, 105, 170, 120, 180];
fn stairs(width: u32, height: u32, look: Look) -> Texels {
    let layout = Layout {
        width,
        height,
        levels: Layout::most_levels(width, height),
        cube: false,
    };
    let wide = layout.wide() as usize;
    let mut texels = vec![0; wide * layout.lines() as usize];
    for level in 0..layout.levels {
        let ((x, y), (w, h)) = (layout.place(0, level), layout.size(level));
        for (r, c) in (0..h).flat_map(|r| (0..w).map(move |c| (r, c))) {
            let (a, b) = (hill(c, w), hill(r, h));
            let blue = BLUES[level as usize];
            texels[(y + r) as usize * wide + (x + c) as usize] =
                (255 - b / 2) << 24 | a << 16 | b << 8 | blue;
        }
    }
    Texels {
        layout,
        texels,
        look,
    }
}
/// Another color in each direction, and another blue in each level.
fn compass(side: u32, levels: u32, look: Look) -> Texels {
    let layout = Layout {
        width: side,
        height: side,
        levels,
        cube: true,
    };
    let wide = layout.wide() as usize;
    let mut texels = vec![0; wide * layout.lines() as usize];
    for (level, which) in (0..levels).flat_map(|l| (0..6).map(move |s| (l, s))) {
        let ((x, y), (w, _)) = (layout.place(which, level), layout.size(level));
        let own = Layout { width: w, ..layout };
        for (r, c) in (0..w).flat_map(|r| (0..w).map(move |c| (r, c))) {
            let d = own.direction(which, c, r);
            let square: f32 = d.iter().map(|v| v * v).sum();
            // From 1 to 3: near enough to a sphere.
            let short = 1.0 - (square - 1.0) * 0.21;
            let part = |v: f32, low: f32, much: f32| (low + much * v * short) as u32;
            let blue = BLUES[level as usize] as f32;
            texels[(y + r) as usize * wide + (x + c) as usize] = part(d[0] - d[2], 128.0, 60.0)
                << 24
                | part(d[0], 128.0, 120.0) << 16
                | part(d[1], 128.0, 120.0) << 8
                | part(d[2], blue, 65.0);
        }
    }
    Texels {
        layout,
        texels,
        look,
    }
}

/// A cube from inside: in twelve cells each side in the middle, and past
/// its edges what comes there, `far` out, and past two of them `high`.
fn inside(pixel: &Program, far: f32, high: f32, two: [Texels; 2]) -> Vec<Test> {
    let mut all = Vec::new();
    for (half, texels) in (0..).zip(two) {
        let mut corners = Vec::new();
        for side in 0..6 {
            let (axis, sign) = (side as usize / 2, if side % 2 == 0 { 1.0 } else { -1.0 });
            let numbers = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y): (usize, usize)| {
                let mut d = [0.0; 4];
                d[axis] = sign;
                // No two edges at the same place, none on a pixel.
                d[(axis + 1) % 3] = [-far, far * 0.983][x];
                d[(axis + 2) % 3] = [-high * 0.971, high * 1.013][y];
                d[3] = [0.02, 0.93][x];
                d
            });
            corners.extend(sheet("", cell(half * 6 + side, 4, 3), numbers, pixel.clone()).corners);
        }
        all.push(Test {
            corners,
            textures: vec![texels],
            ..sheet("", cell(0, 1, 1), [[0.0; 4]; 4], pixel.clone())
        });
    }
    all
}

fn more_tests() -> Done<Vec<Set>> {
    use {Factor::*, Wrap::*};
    let plain = || program(Stage::Fragment, 4, Vec::new(), 4, 0);
    let colors = [RED, GREEN, BLUE, [0.9, 0.7, 0.1, 0.15]];
    let none = More::default();

    // Every factor, every sum, the opacity in another way than the colors,
    // and some that are not written.
    let every = [
        (Blend::OVER, [true; 4]),
        ((One, Sum::Add, One), (Zero, Sum::Add, One)).into_blend(),
        ((Target, Sum::Add, Zero), (Target, Sum::Add, LessSource)).into_blend(),
        ((LessTarget, Sum::Add, One), (One, Sum::Subtract, One)).into_blend(),
        ((Zero, Sum::Add, Source), (SourceAlpha, Sum::Add, Zero)).into_blend(),
        ((One, Sum::Subtract, TargetAlpha), (One, Sum::Add, Zero)).into_blend(),
        (
            (SourceAlpha, Sum::ReverseSubtract, One),
            (Zero, Sum::Add, Source),
        )
            .into_blend(),
        (
            (TargetAlpha, Sum::Add, LessTargetAlpha),
            (LessTarget, Sum::Add, TargetAlpha),
        )
            .into_blend(),
        (
            (LessSource, Sum::Add, SourceAlpha),
            (One, Sum::ReverseSubtract, One),
        )
            .into_blend(),
        (
            (One, Sum::Add, LessSource),
            (LessTargetAlpha, Sum::Add, One),
        )
            .into_blend(),
        (Blend::OVER, [true, false, true, false]),
        (Blend::OVER, [false, true, false, true]),
    ];
    let mixing = (0..).zip(every).map(|(n, (blend, write))| Test {
        state: State {
            blend: Some(blend),
            write,
            ..State::default()
        },
        ..sheet("", cell(n, 4, 3), colors, plain())
    });
    let mut mixing: Vec<Test> = mixing.collect();
    // Not all written, and nothing mixed.
    mixing.push(Test {
        state: State {
            write: [false, true, true, false],
            ..State::default()
        },
        ..sheet(
            "",
            [
                [-0.31, -0.23, 1.0],
                [0.33, -0.27, 1.0],
                [-0.29, 0.21, 1.0],
                [0.27, 0.31, 1.0],
            ],
            colors,
            plain(),
        )
    });

    // A view inside, one past two sides of the picture, one of which only
    // a part may change, and one with depths.
    let part = |view, scissor| Test {
        view,
        scissor,
        shape: None,
        ..sheet(
            "",
            [
                [-1.7, -0.93, 1.0],
                [0.91, -1.3, 1.0],
                [-0.83, 1.9, 1.0],
                [1.4, 0.97, 1.0],
            ],
            colors,
            plain(),
        )
    };
    let depth = State {
        depth: Some(Depth {
            test: Compare::Less,
            write: true,
        }),
        ..State::default()
    };
    let crossing = tests().into_iter().find(|t| t.state.depth.is_some());
    let parts = vec![
        part((13, 17, 81, 62), None),
        part((-31, 139, 120, 143), None),
        part((97, 21, 151, 97), Some((123, 33, 72, 200))),
        part(WHOLE, Some((101, 131, 7, 90))),
        Test {
            view: (120, 128, 133, 101),
            scissor: Some((127, 0, 90, 211)),
            state: depth,
            ..crossing.ok_or("no crossing triangles")?
        },
    ];

    let [floor, levels, sky, skies] = level_programs();
    let [floor, levels, sky, skies] = [floor, levels, sky, skies].map(|w| {
        // They have no other way of going wrong than this driver.
        Program::new(&w, Stage::Fragment)
    });
    let (floor, levels, sky, skies) = (floor?, levels?, sky?, skies?);
    let small = |linear, levels| Some(Small { linear, levels });
    let seen = |linear, small| Look {
        linear,
        small,
        ..Look::default()
    };
    let ways = [
        seen(true, small(true, Levels::Linear)),
        seen(true, small(true, Levels::Nearest)),
        seen(false, small(true, Levels::Linear)),
        seen(true, small(false, Levels::Nearest)),
        seen(false, small(true, Levels::First)),
        seen(true, small(false, Levels::Linear)),
    ];
    let floors = (0..).zip(ways).map(|(n, look)| {
        let texture = stairs(64, 64, look);
        let mut at = cell(n, 3, 2);
        if n != 0 {
            // Where the line between two levels lies exactly is the card's
            // affair, and so is where large ends and small begins: strips,
            // each well away from any.
            let mut corners = Vec::new();
            for strip in 0..5 {
                let part = |v: f32| at[0][1] + (at[2][1] - at[0][1]) * v;
                let (low, high) = (part(strip as f32 * 0.2), part(strip as f32 * 0.2 + 0.18));
                let strip_at = [(0, low), (1, low), (0, high), (1, high)];
                let strip_at = strip_at.map(|(x, y)| [at[x][0], y, 1.0]);
                // From pixel to pixel half a texel, then one of the first
                // level, one of the second and on: whole levels, and each
                // pixel near the middle of its texel.
                let each = 0.5 * (1 << strip) as f32;
                let numbers = strip_at.map(|[x, y, _]| {
                    let place = |v: f32| {
                        let pixel = (v + 1.0) * SIDE as f32 / 2.0;
                        (pixel + 0.1) * each / 64.0
                    };
                    [place(x), place(y), 0.0, 0.0]
                });
                corners.extend(sheet("", strip_at, numbers, floor.clone()).corners);
            }
            return Test {
                corners,
                textures: vec![texture],
                ..sheet("", at, [[0.0; 4]; 4], floor.clone())
            };
        }
        // The upper edge is eleven times as far away.
        (at[2][2], at[3][2]) = (11.0, 11.0);
        let far = |x: f32, y: f32| [x, y, 0.0, 0.0];
        let numbers = [
            far(-0.41, 0.07),
            far(0.43, 0.09),
            far(-4.7, 7.3),
            far(4.6, 7.4),
        ];
        Test {
            textures: vec![texture],
            ..sheet("", at, numbers, floor.clone())
        }
    });
    let odd = Look {
        rgba: true,
        depth: false,
        wrap: [Mirror, Clamp],
        ..seen(false, small(true, Levels::Linear))
    };
    let asked = Test {
        textures: vec![
            stairs(64, 64, seen(true, small(true, Levels::Linear))),
            stairs(48, 20, odd),
        ],
        ..sheet(
            "",
            cell(0, 1, 1),
            [
                [-0.23, -0.11, 0.0, 0.0],
                [1.31, -0.13, 0.31, 0.0],
                [-0.21, 1.17, 0.67, 0.0],
                [1.33, 1.15, 0.98, 0.0],
            ],
            levels,
        )
    };

    let around = |linear| Look {
        rgba: !linear,
        ..seen(linear, None)
    };
    let cubes = inside(
        &sky,
        1.31,
        1.31,
        [compass(32, 1, around(true)), compass(32, 1, around(false))],
    );
    // What a mixture is where only three texels meet the manual does not
    // say; with few of them that is seen. So never near a corner, and no
    // level that is all corner.
    let both = || [0, 1].map(|_| compass(16, 4, ways[0]));
    let mut cube_levels = inside(&skies, 1.37, 0.43, both());
    cube_levels.truncate(1);
    cube_levels.extend(inside(&sky, 5.3, 0.43, both()).into_iter().skip(1));
    let cubes_too = More {
        cube_levels: true,
        ..none
    };
    Ok(vec![
        Set {
            name: "mixing with what is there",
            draws: mixing,
            about: More {
                mixes: true,
                ..none
            },
        },
        Set {
            name: "parts of a picture",
            draws: parts,
            about: More {
                parts: true,
                ..none
            },
        },
        Set {
            name: "a level that is asked for",
            draws: vec![asked],
            about: More {
                levels: true,
                ..none
            },
        },
        Set {
            name: "floors into the distance",
            draws: floors.collect(),
            about: More {
                levels: true,
                ..none
            },
        },
        Set {
            name: "a cube from inside",
            draws: cubes,
            // Without its sides nothing about its levels is right.
            about: More {
                cubes: true,
                cube_levels: true,
                ..none
            },
        },
        Set {
            name: "a cube with levels",
            draws: cube_levels,
            about: cubes_too,
        },
    ])
}

type Way = (Factor, Sum, Factor);
trait IntoBlend {
    fn into_blend(self) -> (Blend, [bool; 4]);
}
impl IntoBlend for (Way, Way) {
    fn into_blend(self) -> (Blend, [bool; 4]) {
        let (color, alpha) = self;
        (Blend { color, alpha }, [true; 4])
    }
}

/// Largest difference of a color, and in how many pixels there is any.
fn apart(a: &[u32], b: &[u32]) -> (u32, usize) {
    let far = |(a, b): (&u32, &u32)| {
        let one = |s: u32| (a >> s & 255).abs_diff(b >> s & 255);
        one(0).max(one(8)).max(one(16)).max(one(24))
    };
    let all = a.iter().zip(b).map(far);
    all.fold((0, 0), |(most, n), d| {
        (most.max(d), n + usize::from(d != 0))
    })
}

const GROUND: u32 = 0xff10_1820;

impl Test {
    fn draw(&self, by: &mut dyn Renderer) -> Result<Vec<u32>, &'static str> {
        picture(|to| {
            to.color.fill(GROUND);
            self.draw_on(by, to)
        })
    }
    pub(super) fn draw_on(
        &self,
        by: &mut dyn Renderer,
        to: &mut Target,
    ) -> Result<Drawn, &'static str> {
        let attributes = [0, 1].map(|n| Attribute {
            location: n,
            offset: n * 16,
            format: Format::Float(4),
        });
        let shape = self.shape.as_ref();
        let attributes = shape.map_or(attributes.into(), |s| s.attributes.clone());
        let copies = || program(Stage::Vertex, 8, Vec::new(), 8, 4);
        let order = shape.map(|s| &s.order[..]);
        let pipeline = Pipeline {
            vertex: shape.map_or_else(copies, |s| s.vertex.clone()),
            pixel: self.pixel.clone(),
            vertex_words: self.words[0].clone(),
            pixel_words: self.words[1].clone(),
            stride: 32,
            attributes,
            state: self.state,
            links: vec![0, 1, 2, 3],
        };
        let textures: Vec<(u32, Texture)> = (0..)
            .zip(&self.textures)
            .map(|(n, t)| {
                let texture = Texture {
                    width: t.layout.width,
                    height: t.layout.height,
                    pitch: t.layout.wide(),
                    texels: &t.texels,
                    look: t.look,
                    levels: t.layout.levels,
                    cube: t.layout.cube,
                };
                (n, texture)
            })
            .collect();
        let numbers = self.corners.as_flattened().iter();
        let bytes: Vec<u8> = numbers.flat_map(|n| n.to_le_bytes()).collect();
        let uniforms = self.uniforms.iter().map(|(at, all)| (*at, &all[..]));
        let uniforms: Vec<(u32, &[u8])> = uniforms.collect();
        let draw = Draw {
            topology: self.topology,
            vertices: &bytes,
            indices: order.map_or(Indices::None { first: 0 }, Indices::U32),
            count: order.map_or(self.corners.len(), <[u32]>::len) as u32,
            uniforms: &uniforms,
            textures: &textures,
            viewport: self.view,
            scissor: self.scissor,
            live: self.live,
        };
        by.draw(&pipeline, &draw, to)
    }
}

fn picture(
    draw: impl FnOnce(&mut Target) -> Result<Drawn, &'static str>,
) -> Result<Vec<u32>, &'static str> {
    let (mut color, mut depth) = (vec![0; PIXELS], vec![1.0; PIXELS]);
    draw(&mut Target {
        width: SIDE,
        height: SIDE,
        pitch: SIDE,
        color: &mut color,
        depth: Some(&mut depth),
        stencil: None,
    })?;
    Ok(color)
}

fn cube(by: &mut dyn Renderer, programs: [Vec<u32>; 2]) -> Result<Vec<u32>, &'static str> {
    let [vertex, pixel] = programs;
    let mut scene = scene::Scene::new(&vertex, &pixel)?;
    (scene.dream, scene.steps) = (1.1, FEW);
    picture(|to| scene.draw(by, to, (0.6, 0.45), GROUND))
}

impl Engine {
    /// Draw the test pictures into `memory` (the card address of [`PAGES`]
    /// pages in one piece) and say how each went. What the desktop uses is
    /// tested again afterwards, and `draws` holds the answer: whatever
    /// happens here, it goes on only with what still works. Returns whether
    /// all were right, and an error if the engine may still use the memory.
    pub fn try_3d<D: Io>(
        &mut self,
        io: &mut D,
        memory: u64,
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        if self.failed || self.draws.is_err() {
            return Err("the render engine is not used");
        }
        let size = PAGES as u32 * PAGE;
        let card = u32::try_from(memory)
            .ok()
            .filter(|m| m % PAGE == 0 && *m != 0 && m.checked_add(size).is_some())
            .ok_or("bad memory for the test pictures")?;
        let at = |p: usize| own(super::PAGES + p);
        for p in 0..PAGES {
            point(io, at(p), card + p as u32 * PAGE);
        }
        publish_table(io);
        let done = self.ladder(io, say);
        self.draws = awake(io, |io| self.test_draw(io)).or_else(|_| self.recover(io, DRAW));
        if self.draws.is_ok() {
            for p in 0..PAGES {
                point(io, at(p), self.memory + SCRATCH as u32 * PAGE);
            }
            publish_table(io);
        }
        self.draws.and(done)
    }

    fn ladder<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) -> Done<bool> {
        let tests = tests();
        let all = tests.len() + 1;
        let (mut near, mut right) = (1, 0);
        for n in 0..all {
            let test = tests.get(n);
            let name = test.map_or("the cube", |t| t.name);
            let draw = |by: &mut dyn Renderer| match test {
                Some(t) => t.draw(by),
                None => cube(by, cube_programs()),
            };
            let start = io.now();
            let cpu = draw(&mut Reference)?;
            let slow = io.now().wrapping_sub(start);
            let mut go = |io: &mut D, near| {
                let mut by = Trial {
                    engine: self,
                    io,
                    flat: test.is_some_and(|t| t.flat),
                    near,
                    turned: false,
                    all_stay: false,
                    closer: 0,
                    how: How::Finished,
                    kept: None,
                    drew: 0,
                };
                draw(&mut by).map(|card| (Match::new(&card, &cpu, SIDE as usize), by.drew))
            };
            let mut result = go(io, near);
            // The first that has anything in front of the near side.
            if matches!(&result, Ok((m, _)) if !m.good()) && near == 1 && right == n {
                let other = go(io, 0);
                if matches!(&other, Ok((m, _)) if m.good()) {
                    say(format_args!("3D: the near side is the other way"));
                    (near, result) = (0, other);
                }
            }
            let n = n + 1;
            match result {
                Ok((m, us)) if m.good() => {
                    right += 1;
                    say(format_args!(
                        "3D {n}/{all} {name}: right (worst {}, moved {}), card {us} us, CPU {slow} us",
                        m.worst, m.moved
                    ));
                }
                Ok((m, _)) => {
                    let (x, y, is, should) = m.first.unwrap_or_default();
                    say(format_args!(
                        "3D {n}/{all} {name}: WRONG, {} pixels, {} moved; at {x},{y} {is:08x} for {should:08x}",
                        m.wrong, m.moved
                    ));
                }
                Err(why) => {
                    say(format_args!("3D {n}/{all} {name}: FAILED, {why}"));
                    return Err("the 3D tests stopped");
                }
            }
        }
        self.near = near;
        self.three = right == all;
        say(format_args!("3D: {right} of {all} right"));
        if self.three {
            self.looks = self.textures(io, say)?;
            self.uses = self.programs(io, say)?;
            self.more = self.further(io, say)?;
            if VERTICES {
                self.vertices = self.corners(io, say)?;
                if self.vertices.is_some() {
                    self.rest = self.rest(io, say)?;
                }
            }
        }
        Ok(right == all)
    }

    /// The same for what pixel programs may do beyond that. Returns what
    /// came out right and is not to blame for one that did not.
    fn programs<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) -> Done<eu::Uses> {
        let tests = program_tests()?;
        let (all, near) = (tests.len() + 1, self.near);
        let (mut right, mut wrong) = (eu::Uses::default(), eu::Uses::default());
        let (mut stops, mut good) = (eu::Uses::default(), 0);
        for n in 0..all {
            let test = tests.get(n);
            let name = test.map_or("a cube that is worked out", |t| t.name);
            let uses = match test {
                Some(t) => eu::compile(&t.pixel).map(|k| k.uses),
                None => Program::new(&dream_programs()[1], Stage::Fragment)
                    .and_then(|p| eu::compile(&p).map(|k| k.uses)),
            };
            let draw = |by: &mut dyn Renderer| match test {
                Some(t) => t.draw(by),
                None => cube(by, dream_programs()),
            };
            // What stopped the engine once would only do so again.
            if let Ok(uses) = &uses
                && let Some(what) = uses.beyond(stops.not())
            {
                say(format_args!(
                    "programs {}/{all} {name}: not tried, it has {what}",
                    n + 1
                ));
                continue;
            }
            let start = io.now();
            let cpu = draw(&mut Reference)?;
            let slow = io.now().wrapping_sub(start);
            let mut by = Trial {
                engine: self,
                io,
                flat: false,
                near,
                turned: false,
                all_stay: test.is_some_and(|t| t.out == Out::Header),
                closer: 0,
                how: How::Finished,
                kept: None,
                drew: 0,
            };
            let done = uses.and_then(|uses| {
                let card = draw(&mut by)?;
                Ok((uses, Match::new(&card, &cpu, SIDE as usize), by.drew))
            });
            let n = n + 1;
            let (uses, m, us) = match done {
                Ok(done) => done,
                Err(why) => {
                    say(format_args!("programs {n}/{all} {name}: FAILED, {why}"));
                    let uses = uses.unwrap_or(eu::Uses::default().not());
                    stops = uses.blame(right, stops);
                    wrong = wrong.either(stops);
                    // What was right before stays so: the engine starts
                    // again, and that is not the desktop's fault.
                    let before = self.restarts;
                    self.recover(io, DRAW)?;
                    self.restarts = before;
                    continue;
                }
            };
            match m.good() {
                true => {
                    let part = test.is_some_and(|t| t.out != Out::All);
                    let kills = uses.kills && !part;
                    right = right.either(eu::Uses { kills, ..uses });
                }
                false => wrong = uses.blame(right, wrong),
            }
            good += usize::from(m.good());
            say(format_args!(
                "programs {n}/{all} {name}: {} (worst {}, moved {}, wrong {} {:x?}), card {us} us, CPU {slow} us",
                if m.good() { "right" } else { "WRONG" },
                m.worst,
                m.moved,
                m.wrong,
                m.first
            ));
        }
        say(format_args!("programs: {good} of {all} right"));
        Ok(right.both(wrong.not()))
    }

    /// The same for what came with step C3. What has no picture that came
    /// out right is not used.
    fn further<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) -> Done<More> {
        let sets = more_tests()?;
        let (all, near) = (sets.len(), self.near);
        let (mut right, mut wrong) = (More::default(), More::default());
        let (mut stops, mut good) = (false, 0);
        for (n, set) in (1..).zip(&sets) {
            let (name, uses) = (set.name, set.uses()?);
            let textures = set.draws.iter().any(|t| !t.textures.is_empty());
            let lacks = match uses.beyond(self.uses) {
                None if textures && !self.looks => Some("textures"),
                None if stops => Some("something that stopped the engine"),
                None => set.about.with(wrong, |a, b| a && b).beyond(More::default()),
                what => what,
            };
            if let Some(what) = lacks {
                say(format_args!(
                    "more {n}/{all} {name}: not tried, it has {what}"
                ));
                wrong = wrong.with(set.about, |a, b| a || b);
                continue;
            }
            let start = io.now();
            let cpu = set.draw(&mut Reference)?;
            let slow = io.now().wrapping_sub(start);
            let mut go = |io: &mut D, closer| {
                let mut by = Trial {
                    engine: self,
                    io,
                    flat: false,
                    near,
                    turned: false,
                    all_stay: false,
                    closer,
                    how: How::Finished,
                    kept: None,
                    drew: 0,
                };
                set.draw(&mut by)
                    .map(|card| (Match::new(&card, &cpu, SIDE as usize), by.drew))
            };
            let (m, us) = match go(io, 0) {
                Ok(done) => done,
                Err(why) => {
                    say(format_args!("more {n}/{all} {name}: FAILED, {why}"));
                    wrong = wrong.with(set.about, |a, b| a || b);
                    stops = true;
                    // As in `programs`: not the desktop's fault.
                    let before = self.restarts;
                    self.recover(io, DRAW)?;
                    self.restarts = before;
                    continue;
                }
            };
            say(format_args!(
                "more {n}/{all} {name}: {} (worst {}, moved {}, wrong {} {:x?}), card {us} us, CPU {slow} us",
                if m.good() { "right" } else { "WRONG" },
                m.worst,
                m.moved,
                m.wrong,
                m.first
            ));
            if m.good() {
                good += 1;
                right = right.with(set.about, |a, b| a || b);
                continue;
            }
            wrong = wrong.with(set.about, |a, b| a || b);
            // The manual says how far apart the sides of a cube are, and
            // makers of other drivers once found less. Only told.
            if set.about.cube_levels
                && !set.about.cubes
                && matches!(go(io, 4), Ok((m, _)) if m.good())
            {
                say(format_args!(
                    "more: the sides of a cube are four lines closer"
                ));
            }
        }
        say(format_args!("more: {good} of {all} right"));
        Ok(right.with(wrong, |a, b| a && !b))
    }

    /// The same for textures. What else the card does right stays so
    /// whatever comes out here.
    fn textures<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) -> Done<bool> {
        let tests = texture_tests();
        let (all, near) = (tests.len() + 1, self.near);
        let mut go = |io: &mut D, turned, draw: &Drawing| {
            let mut by = Trial {
                engine: self,
                io,
                flat: false,
                near,
                turned,
                all_stay: false,
                closer: 0,
                how: How::Finished,
                kept: None,
                drew: 0,
            };
            draw(&mut by).map(|card| (card, by.drew))
        };
        let mut right = 0;
        for n in 0..all {
            let test = tests.get(n);
            let name = test.map_or("the cube with pictures", |t| t.name);
            let draw = |by: &mut dyn Renderer| match test {
                Some(t) => t.draw(by),
                None => cube(by, picture_programs()),
            };
            let start = io.now();
            let cpu = draw(&mut Reference)?;
            let slow = io.now().wrapping_sub(start);
            let (card, us) = go(io, false, &draw).inspect_err(|why| {
                say(format_args!("textures {name}: FAILED, {why}"));
            })?;
            let (m, n) = (Match::new(&card, &cpu, SIDE as usize), n + 1);
            right += usize::from(m.good());
            say(format_args!(
                "textures {n}/{all} {name}: {} (worst {}, moved {}, wrong {} {:x?}), card {us} us, CPU {slow} us",
                if m.good() { "right" } else { "WRONG" },
                m.worst,
                m.moved,
                m.wrong,
                m.first
            ));
        }
        // What the manual leaves open, as numbers and nothing more: how
        // finely the card mixes, and what rounding a place changes. From
        // pixel to pixel the second goes on by a texel and 1/4096, past
        // the line between two in the middle.
        let ends = [Wrap::Clamp; 2];
        let edge = one_level(2, 2, vec![0, u32::MAX, u32::MAX, 0], look(true, ends));
        let grid = one_level(16, 16, rough(16, 16), look(false, [Wrap::Repeat; 2]));
        let first = -0.087 / 16.0;
        let last = first + 218.4 * (1.0 + 1.0 / 4096.0) / 16.0;
        for (what, from, to, texels) in
            [("mixing", 0.25, 0.75, edge), ("nearest", first, last, grid)]
        {
            let test = wall(what, from, to, vec![texels], false);
            let cpu = test.draw(&mut Reference)?;
            let [(a, b), (c, d)] = [
                apart(&go(io, false, &|by| test.draw(by))?.0, &cpu),
                apart(&go(io, true, &|by| test.draw(by))?.0, &cpu),
            ];
            say(format_args!(
                "textures, only measured: {what}: up to {a} in {b} pixels; rounded the other way up to {c} in {d}"
            ));
        }
        say(format_args!("textures: {right} of {all} right"));
        Ok(right == all)
    }
}
type Drawing<'a> = dyn Fn(&mut dyn Renderer) -> Result<Vec<u32>, &'static str> + 'a;

/// Microseconds the reference takes for each row of the tests.
#[cfg(test)]
pub fn reference_costs() -> [(&'static str, u128); 4] {
    let time = |f: &dyn Fn()| {
        let start = std::time::Instant::now();
        f();
        start.elapsed().as_micros()
    };
    let all = |tests: Vec<Test>| {
        tests.iter().for_each(|t| {
            t.draw(&mut Reference).unwrap();
        });
    };
    let sets = || {
        more_tests().unwrap().iter().for_each(|s| {
            s.draw(&mut Reference).unwrap();
        });
    };
    [
        ("the first row", time(&|| all(tests()))),
        ("textures", time(&|| all(texture_tests()))),
        ("programs", time(&|| all(program_tests().unwrap()))),
        ("the rest", time(&sets)),
    ]
}
