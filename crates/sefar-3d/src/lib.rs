// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! sefar-3d: drawing triangles, lines and points with programs, for any card.
//!
//! - A program is SPIR-V, the open format shader compilers write
//!   (`shader.rs`).
//! - A [`Pipeline`] is a vertex program, a pixel program and the fixed
//!   choices around them. A [`Draw`] is one call: numbers in, a picture out.
//! - A [`Renderer`] carries it out. [`Reference`] does it on the processor,
//!   exactly and the same everywhere. A card's driver does it with the
//!   card, and is right if its pictures match the reference's.
//!
//! Coordinates are Vulkan's: depth from 0 to 1, y downwards. Nothing here
//! knows a card, a window or the system (docs/gpu-3d-plan.md).
#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate self as sefar_3d;
#[cfg(test)]
extern crate std;

mod check;
mod finished;
mod lanes;
#[cfg(test)]
mod more_tests;
mod raster;
mod run;
pub mod shader;
pub mod shared;
#[cfg(test)]
mod tests;
mod texture;
pub mod tiles;
pub mod wire;

pub use check::{
    check, draw_crossing, draw_endless, draw_endless_corners, test_numbers, test_programs,
};
pub use finished::{Finished, finish, together};
pub use raster::{Cover, FOUR, Raw, Reference, corners, four, raw_corners};
pub use run::Machine;
pub use shader::{PUSH, Program, Stage};
pub use texture::{Layout, Levels, Look, MOST_SIDE, MOST_TEXTURES, Small, Texture, Wrap};
pub use wire::Far;

use alloc::{boxed::Box, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// 1 to 4 `f32`.
    Float(u32),
    /// 1 to 4 bytes, 0 to 255 for 0.0 to 1.0.
    Unorm8(u32),
}

/// One input of the vertex program, in every vertex's bytes.
#[derive(Clone, Copy, Debug)]
pub struct Attribute {
    pub location: u32,
    pub offset: u32,
    pub format: Format,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cull {
    None,
    Front,
    Back,
    /// No triangle at all; points and lines have no faces.
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Factor {
    Zero,
    One,
    Source,
    LessSource,
    SourceAlpha,
    LessSourceAlpha,
    Target,
    LessTarget,
    TargetAlpha,
    LessTargetAlpha,
    /// [`Live::mix`], and its opacity.
    Given,
    LessGiven,
    GivenAlpha,
    LessGivenAlpha,
    /// The source's opacity, but no more than the target's leaves room for;
    /// one for the opacity.
    Room,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sum {
    Add,
    /// Source less target.
    Subtract,
    ReverseSubtract,
}

/// source * factor, `sum`, target * factor: for the colour, and for the
/// opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blend {
    pub color: (Factor, Sum, Factor),
    pub alpha: (Factor, Sum, Factor),
}

impl Blend {
    /// By the source's opacity.
    pub const OVER: Self = Self {
        color: (Factor::SourceAlpha, Sum::Add, Factor::LessSourceAlpha),
        alpha: (Factor::One, Sum::Add, Factor::LessSourceAlpha),
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depth {
    pub test: Compare,
    pub write: bool,
}

/// What a stencil becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Change {
    #[default]
    Keep,
    Zero,
    /// [`Marks::value`].
    Replace,
    /// One more, or less, up to the last there is.
    Up,
    Down,
    Invert,
    /// The same, and from one end to the other.
    UpAround,
    DownAround,
}

/// The stencil's part for one face: [`Marks::value`] is held against what is
/// there, and that becomes something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stencil {
    pub test: Compare,
    /// Where that test fails.
    pub fail: Change,
    /// Where it passes, but the depth's does not.
    pub behind: Change,
    pub pass: Change,
}

/// The fixed choices of a pipeline.
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub cull: Cull,
    /// Triangles whose corners go against the clock are the front ones.
    pub front_against_clock: bool,
    pub depth: Option<Depth>,
    /// For front faces, points and lines, and for those that face away.
    pub stencil: Option<[Stencil; 2]>,
    pub blend: Option<Blend>,
    /// Red, green, blue, opacity: which are written.
    pub write: [bool; 4],
}

impl Default for State {
    fn default() -> Self {
        Self {
            cull: Cull::None,
            front_against_clock: true,
            depth: None,
            stencil: None,
            blend: None,
            write: [true; 4],
        }
    }
}

pub struct Pipeline {
    pub vertex: Program,
    pub pixel: Program,
    /// What the two were read from, for a card's driver.
    pub vertex_words: Vec<u32>,
    pub pixel_words: Vec<u32>,
    /// Bytes from one vertex to the next.
    pub stride: u32,
    pub attributes: Vec<Attribute>,
    pub state: State,
    /// For each input of the pixel program, which output of the vertex
    /// program feeds it.
    pub links: Vec<usize>,
}

impl Pipeline {
    pub fn new(
        vertex: &[u32],
        pixel: &[u32],
        stride: u32,
        attributes: &[Attribute],
        state: State,
    ) -> Result<Self, &'static str> {
        let vertex_words = vertex.to_vec();
        let vertex = Program::new(vertex, Stage::Vertex)?;
        let pixel_words = pixel.to_vec();
        let pixel = Program::new(pixel, Stage::Fragment)?;
        for a in attributes {
            let bytes = match a.format {
                Format::Float(n @ 1..=4) => n * 4,
                Format::Unorm8(n @ 1..=4) => n,
                _ => return Err("an attribute of this size"),
            };
            if a.offset.checked_add(bytes).is_none_or(|end| end > stride) {
                return Err("an attribute outside its vertex");
            }
        }
        let mut links = Vec::new();
        for i in &pixel.inputs {
            let same = |o: &shader::Port| (o.location, o.component) == (i.location, i.component);
            let link = vertex.outputs.iter().position(same);
            links.push(link.ok_or("a pixel program's input that no vertex program writes")?);
        }
        Ok(Self {
            vertex,
            pixel,
            vertex_words,
            pixel_words,
            stride,
            attributes: attributes.to_vec(),
            state,
            links,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Indices<'a> {
    /// The vertices in order, from the first on.
    None {
        first: u32,
    },
    U16(&'a [u16]),
    U32(&'a [u32]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topology {
    Triangles,
    Strip,
    Fan,
    /// Squares around a place, as wide as the vertex program says.
    Points,
    /// One pixel wide, two vertices each.
    Lines,
    LineStrip,
}

impl Topology {
    /// Vertices of each piece.
    pub fn corners(self) -> usize {
        match self {
            Self::Points => 1,
            Self::Lines | Self::LineStrip => 2,
            _ => 3,
        }
    }
    /// How many of `count` vertices are of a piece that has all of its own.
    pub fn whole(self, count: u32) -> u32 {
        let each = self.corners() as u32;
        match self {
            Self::Points | Self::Lines | Self::Triangles => count / each * each,
            _ if count < each => 0,
            _ => count,
        }
    }
}

/// Pixels a point is wide at most: what cards of several makers can do.
pub const MOST_POINT: f32 = 255.0;

/// Depths moved, so that what lies on a surface is not lost in it: this
/// many of the smallest steps at that depth, and this many times how fast
/// the depth changes from pixel to pixel. Triangles only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offset {
    pub steps: f32,
    pub slope: f32,
    /// No step is smaller, for depths that stand for ones of fewer bits.
    pub least: f32,
}

/// Which bits of a stencil count, which may change, and the number it is
/// held against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub read: u8,
    pub write: u8,
    pub value: u8,
}

/// Numbers beside the fixed choices, which change from draw to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    /// What the depths 0 and 1 become: both from 0 to 1.
    pub depths: [f32; 2],
    pub offset: Offset,
    /// Red, green, blue and opacity for [`Factor::Given`].
    pub mix: [f32; 4],
    /// For the two of [`State::stencil`].
    pub marks: [Marks; 2],
}

impl Default for Live {
    fn default() -> Self {
        Self {
            depths: [0.0, 1.0],
            offset: Offset::default(),
            mix: [0.0; 4],
            marks: [Marks::default(); 2],
        }
    }
}

/// x, y, width, height in pixels.
pub type Area = (i32, i32, u32, u32);

#[derive(Clone, Copy, Debug)]
pub struct Draw<'a> {
    pub topology: Topology,
    pub vertices: &'a [u8],
    pub indices: Indices<'a>,
    pub count: u32,
    /// By `set << 16 | binding`, or [`PUSH`].
    pub uniforms: &'a [(u32, &'a [u8])],
    /// By the same numbers.
    pub textures: &'a [(u32, Texture<'a>)],
    pub viewport: Area,
    /// Nothing outside it is touched.
    pub scissor: Option<Area>,
    pub live: Live,
}

/// One of several draws on one picture.
#[derive(Clone, Copy)]
pub struct Step<'a> {
    pub pipeline: &'a Pipeline,
    pub draw: Draw<'a>,
    /// Every pixel's depth is this first. None: as it was left.
    pub clear: Option<f32>,
}

/// The picture drawn into: 0xAARRGGBB, `pitch` pixels from line to line,
/// and a depth and a stencil for each pixel without padding.
pub struct Target<'a> {
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub color: &'a mut [u32],
    pub depth: Option<&'a mut [f32]>,
    pub stencil: Option<&'a mut [u8]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Triangles, lines or points after what cannot be seen was cut away.
    pub triangles: u32,
    pub pixels: u64,
}

pub trait Renderer {
    fn name(&self) -> &str;
    /// An error leaves the picture in any state, but touches nothing else.
    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str>;
    /// One after the other, each on what those before it left.
    fn several(&mut self, all: &[Step], to: &mut Target) -> Result<Drawn, &'static str> {
        one_by_one(self, all, to)
    }
}

fn one_by_one<R: Renderer + ?Sized>(
    by: &mut R,
    all: &[Step],
    to: &mut Target,
) -> Result<Drawn, &'static str> {
    let mut sum = Drawn::default();
    for s in all {
        if let (Some(v), Some(depth)) = (s.clear, &mut to.depth) {
            depth.fill(v);
        }
        let one = by.draw(s.pipeline, &s.draw, to)?;
        sum.triangles += one.triangles;
        sum.pixels += one.pixels;
    }
    Ok(sum)
}

/// The words of a SPIR-V file.
pub fn words(bytes: &[u8]) -> Vec<u32> {
    let all = bytes.as_chunks().0.iter();
    all.map(|b| u32::from_le_bytes(*b)).collect()
}

/// Sine and cosine, for programs without the standard library.
pub fn sin_cos(angle: f32) -> (f32, f32) {
    let v = lanes::splat(angle);
    let get = |v: lanes::Lanes| f32::from_bits(v[0]);
    (get(lanes::sin(&v)), get(lanes::cos(&v)))
}

/// The programs of the cube in examples/cube: vertices, pixels.
pub fn cube_programs() -> [Vec<u32>; 2] {
    [
        words(include_bytes!("../shaders/cube.vert.O.spv")),
        words(include_bytes!("../shaders/cube.frag.O.spv")),
    ]
}

/// The same for the cube whose sides the pixel program makes up: a uniform
/// place in a plane, at binding 2, says which picture.
pub fn dream_programs() -> [Vec<u32>; 2] {
    [
        words(include_bytes!("../shaders/picture.vert.O.spv")),
        words(include_bytes!("../shaders/dream.frag.O.spv")),
    ]
}

/// The same for the cube with a picture on its sides.
pub fn picture_programs() -> [Vec<u32>; 2] {
    [
        words(include_bytes!("../shaders/picture.vert.O.spv")),
        words(include_bytes!("../shaders/picture.frag.O.spv")),
    ]
}

/// The programs of the room in examples/cube: vertices; the sky, the floor,
/// the cube and glass.
pub fn room_programs() -> [Vec<u32>; 5] {
    [
        words(include_bytes!("../shaders/room.vert.O.spv")),
        words(include_bytes!("../shaders/room_sky.frag.O.spv")),
        words(include_bytes!("../shaders/room_floor.frag.O.spv")),
        words(include_bytes!("../shaders/room_mirror.frag.O.spv")),
        words(include_bytes!("../shaders/room_glass.frag.O.spv")),
    ]
}

/// What goes in comes out: for vertices, for pixels, and for those a texel.
pub fn plain_programs() -> [Vec<u32>; 3] {
    [
        words(include_bytes!("../shaders/flat.vert.O.spv")),
        words(include_bytes!("../shaders/smooth.frag.O.spv")),
        words(include_bytes!("../shaders/look.frag.O.spv")),
    ]
}

/// Points as wide as their color says, and where in them a pixel is.
pub fn point_programs() -> [Vec<u32>; 2] {
    [
        words(include_bytes!("../shaders/point.vert.O.spv")),
        words(include_bytes!("../shaders/point.frag.O.spv")),
    ]
}

/// Programs that look textures up by their levels, and cubes: the plain
/// way, and every other one.
pub fn level_programs() -> [Vec<u32>; 4] {
    [
        words(include_bytes!("../shaders/floor.frag.O.spv")),
        words(include_bytes!("../shaders/levels.frag.O.spv")),
        words(include_bytes!("../shaders/sky.frag.O.spv")),
        words(include_bytes!("../shaders/skies.frag.O.spv")),
    ]
}
