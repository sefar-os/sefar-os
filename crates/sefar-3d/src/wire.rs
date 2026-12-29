// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! A draw as words in memory a program shares with a display driver: what
//! [`put`] writes, [`read`] checks and takes apart. The driver copies the
//! words first and trusts none of them. The corners are worked out already,
//! or come as vertices with the program for them; the picture stays in the shared memory, from the start of a page on.
use super::{
    texture::{Layout, Levels, Small},
    *,
};

/// "S3D" and the version of all this: the second has textures, the third
/// may have some, and has uniform numbers. The fourth may have both, says
/// which part of the picture is meant, and has textures with levels and
/// cubes. An order is the first that will do, which older drivers take too.
/// The fifth is the fourth with the vertex program's work still to do. The
/// sixth is several of the others, drawn one after the other on one picture:
/// how many, for each its words and whether the depths stay as the one
/// before left them, and then they themselves.
const MAGIC: u32 = 0x5333_4401;
const WITH_TEXTURES: u32 = 0x5333_4402;
const WITH_UNIFORMS: u32 = 0x5333_4403;
/// The first word of several draws in one order.
pub const TOGETHER: u32 = 0x5333_4406;
/// With the words of one of several: its depths stay.
const KEEP: u32 = 1 << 31;
const WITH_LEVELS: u32 = 0x5333_4404;
const WITH_VERTICES: u32 = 0x5333_4405;
/// Words of the fifth version after the sizes of the uniform buffers: of
/// the vertex program, bytes from vertex to vertex, words of the order, how
/// many attributes, and buffers of its own. Then those, two words for each
/// attribute, and which outputs the pixel program gets.
const STAGE: usize = 5;
/// Words for each texture, after their number, after the head; the fourth
/// version has one more.
const EACH_TEXTURE: usize = 3;
/// Words of the fourth version after the head: x, y, width and height of
/// the view, then the first and last column and line that may change.
const PART: usize = 8;
const HEAD: usize = 12;
const PAGE: usize = 1024;

pub const MOST_PROGRAM: usize = 8192;
/// Draws in one order.
pub const MOST_DRAWS: usize = 32;
pub const MOST_CORNERS: usize = 1 << 18;
/// Numbers for the pixel program from each corner.
pub const MOST_NUMBERS: usize = 32;
pub const MOST_SIDE: u32 = 4096;
/// Buffers of uniform numbers, and the words of all together.
pub const MOST_BUFFERS: usize = 8;
pub const MOST_UNIFORMS: usize = 4096;
/// Things of a vertex, and bytes from one to the next.
pub const MOST_ATTRIBUTES: usize = 8;
pub const MOST_STRIDE: u32 = 2048;
/// 8 MiB: more than 1920 x 1080.
pub const MOST_PIXELS: usize = 1 << 21;
/// Words of an order without its picture.
pub const MOST_WORDS: usize = HEAD
    + PART
    + 1
    + MOST_TEXTURES * (EACH_TEXTURE + 1)
    + 1
    + MOST_BUFFERS
    + MOST_PROGRAM
    + MOST_CORNERS
    + MOST_UNIFORMS
    + STAGE
    + MOST_ATTRIBUTES * 2
    + MOST_NUMBERS
    + MOST_PROGRAM;

/// A texture in the shared memory. Its lines are filled up to 64 bytes and
/// their number is even: cards read that much whatever is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    pub width: u32,
    pub height: u32,
    pub look: Look,
    /// The word where it starts, which is the start of a page.
    pub at: usize,
    pub levels: u32,
    pub cube: bool,
    /// Colors that lie in tiles, as depths do: one sample of a picture that
    /// has four ([`tiles::four_depths`](super::tiles)).
    pub tiled: bool,
}

impl Stored {
    pub fn new(t: &Texture, at: usize) -> Self {
        Self {
            width: t.width,
            height: t.height,
            look: t.look,
            at,
            levels: t.levels,
            cube: t.cube,
            tiled: false,
        }
    }
    /// Where its levels and sides are.
    pub fn layout(&self) -> Layout {
        Layout {
            width: self.width,
            height: self.height,
            levels: self.levels,
            cube: self.cube,
        }
    }
    /// Only one level of one side, looked at in one way: what the first
    /// versions could say.
    pub fn plain(&self) -> bool {
        self.layout().plain() && self.look.small.is_none()
    }
    /// Texels from line to line.
    pub fn pitch(&self) -> u32 {
        self.width.next_multiple_of(16)
    }
    /// Words it takes, with all that is filled up.
    pub fn words(&self) -> usize {
        self.layout().words()
    }
    /// The last word is for the fourth version alone.
    pub(super) fn pack(&self) -> [u32; EACH_TEXTURE + 1] {
        let l = self.look;
        let [across, down] = l.wrap.map(|w| number(&WRAP, w));
        let small = l.small.map_or(0, |s| {
            1 | u32::from(s.linear) << 1 | number(&LEVELS, s.levels) << 2
        });
        [
            (self.at / PAGE) as u32,
            self.width | self.height << 16,
            u32::from(l.rgba) | u32::from(l.linear) << 1 | across << 2 | down << 4,
            self.levels | u32::from(self.cube) << 4 | small << 8,
        ]
    }
    pub(super) fn unpack(
        [page, size, look, more]: [u32; EACH_TEXTURE + 1],
    ) -> Result<Self, &'static str> {
        let small = Small {
            linear: more >> 9 & 1 != 0,
            levels: nth(&LEVELS, more >> 10)?,
        };
        if more & 0xe0 != 0 {
            return Err("a choice that does not exist");
        }
        let t = Self {
            width: size & 0xffff,
            height: size >> 16,
            look: Look {
                rgba: look & 1 != 0,
                depth: false,
                linear: look & 2 != 0,
                wrap: [nth(&WRAP, look >> 2 & 3)?, nth(&WRAP, look >> 4)?],
                small: (more >> 8 & 1 != 0).then_some(small),
            },
            at: page as usize * PAGE,
            levels: more & 15,
            cube: more >> 4 & 1 != 0,
            tiled: false,
        };
        t.layout()
            .fits()
            .then_some(t)
            .ok_or("a texture of this size")
    }
}

impl Layout {
    /// Words in shared memory: lines of 16 texels or more, two by two;
    /// where there is more than one level or side, four by four, and four
    /// more below a cube.
    pub fn words(&self) -> usize {
        let lines = match self.plain() {
            true => self.height.next_multiple_of(2),
            false => self.lines().next_multiple_of(4) + if self.cube { 4 } else { 0 },
        };
        self.width.next_multiple_of(16) as usize * lines as usize
    }
    /// Memory for one more of these.
    pub fn room(&self) -> u64 {
        (self.words() as u64 * 4).next_multiple_of(4096)
    }
}

/// Which part of the picture a draw goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub view: Area,
    /// The first and last column, and line, that may change: in the picture
    /// and in the view.
    pub columns: [u32; 2],
    pub lines: [u32; 2],
}
/// How far off the picture a view may begin.
const FARTHEST: i32 = 8192;

#[derive(Clone, Debug)]
pub struct Order<'a> {
    pub width: u32,
    pub height: u32,
    pub state: State,
    /// What every pixel's depth is before the draw.
    pub cleared: f32,
    /// The pixel program, SPIR-V.
    pub program: &'a [u32],
    /// For each corner of each triangle x, y, z, w and the numbers for the
    /// program's inputs: so many, their bits, all finite. With `vertices`
    /// they are what those say, and any bits at all.
    pub each: usize,
    pub corners: &'a [u32],
    pub vertices: Option<Vertices<'a>>,
    /// The word where the picture starts, without padding.
    pub picture: usize,
    /// None: all of it.
    pub part: Option<Part>,
    /// In the order of the program's own. None of them lies in the picture.
    pub textures: Vec<Stored>,
    /// The uniform numbers of each of the program's buffers.
    pub uniforms: Vec<&'a [u32]>,
}

/// Work for the vertex program. All of `order` are whole vertices in
/// `corners`, three for each triangle.
#[derive(Clone, Debug)]
pub struct Vertices<'a> {
    /// SPIR-V.
    pub program: &'a [u32],
    /// Bytes, whole words.
    pub stride: u32,
    /// Each begins on a word and ends within its vertex.
    pub attributes: Vec<Attribute>,
    /// For each input of the pixel program: which output.
    pub links: Vec<usize>,
    pub order: &'a [u32],
    pub uniforms: Vec<&'a [u32]>,
}

pub(super) fn pack_attribute(a: &Attribute) -> [u32; 2] {
    let kind = match a.format {
        Format::Float(n) => n,
        Format::Unorm8(n) => n | 8,
    };
    [a.location, a.offset | kind << 16]
}
pub(super) fn unpack_attribute(
    [location, how]: [u32; 2],
    stride: u32,
) -> Result<Attribute, &'static str> {
    let (offset, many) = (how & 0xffff, how >> 16 & 7);
    let (format, bytes) = match how >> 19 {
        0 => (Format::Float(many), many * 4),
        1 => (Format::Unorm8(many), many),
        _ => return Err("a choice that does not exist"),
    };
    if !(1..=4).contains(&many) || offset % 4 != 0 || offset + bytes > stride {
        return Err("an attribute outside its vertex");
    }
    Ok(Attribute {
        location,
        offset,
        format,
    })
}

const COMPARE: [Compare; 8] = [
    Compare::Never,
    Compare::Less,
    Compare::Equal,
    Compare::LessEqual,
    Compare::Greater,
    Compare::NotEqual,
    Compare::GreaterEqual,
    Compare::Always,
];
const CULL: [Cull; 3] = [Cull::None, Cull::Front, Cull::Back];
const FACTOR: [Factor; 10] = [
    Factor::Zero,
    Factor::One,
    Factor::Source,
    Factor::LessSource,
    Factor::SourceAlpha,
    Factor::LessSourceAlpha,
    Factor::Target,
    Factor::LessTarget,
    Factor::TargetAlpha,
    Factor::LessTargetAlpha,
];
const WRAP: [Wrap; 3] = [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp];
const LEVELS: [Levels; 3] = [Levels::First, Levels::Nearest, Levels::Linear];
const SUM: [Sum; 3] = [Sum::Add, Sum::Subtract, Sum::ReverseSubtract];

pub(super) fn number<T: PartialEq>(all: &[T], v: T) -> u32 {
    all.iter().position(|a| *a == v).unwrap_or(0) as u32
}
pub(super) fn nth<T: Copy>(all: &[T], n: u32) -> Result<T, &'static str> {
    let v = all.get(n as usize).copied();
    v.ok_or("a choice that does not exist")
}

type Mix = (Factor, Sum, Factor);
fn mix(m: Mix) -> u32 {
    number(&FACTOR, m.0) | number(&SUM, m.1) << 4 | number(&FACTOR, m.2) << 8
}
fn unmix(v: u32) -> Result<Mix, &'static str> {
    if v >> 12 != 0 {
        return Err("a choice that does not exist");
    }
    Ok((
        nth(&FACTOR, v & 15)?,
        nth(&SUM, v >> 4 & 15)?,
        nth(&FACTOR, v >> 8)?,
    ))
}

/// The state in four words: choices, depth test, blending.
pub(super) fn pack(s: &State) -> [u32; 4] {
    let write = s.write.iter().rev().fold(0, |v, &w| v << 1 | u32::from(w));
    let flags = u32::from(s.front_against_clock)
        | u32::from(s.depth.is_some()) << 1
        | u32::from(s.blend.is_some()) << 2;
    let depth = s
        .depth
        .map_or(0, |d| number(&COMPARE, d.test) << 1 | u32::from(d.write));
    let (color, alpha) = s.blend.map_or((0, 0), |b| (mix(b.color), mix(b.alpha)));
    [
        flags | write << 4 | number(&CULL, s.cull) << 8,
        depth,
        color,
        alpha,
    ]
}
fn unpack(w: [u32; 4]) -> Result<State, &'static str> {
    if w[0] & 8 != 0 || w[1] >> 4 != 0 {
        return Err("a choice that does not exist");
    }
    let depth = Depth {
        test: nth(&COMPARE, w[1] >> 1)?,
        write: w[1] & 1 != 0,
    };
    let blend = Blend {
        color: unmix(w[2])?,
        alpha: unmix(w[3])?,
    };
    Ok(State {
        cull: nth(&CULL, w[0] >> 8)?,
        front_against_clock: w[0] & 1 != 0,
        depth: (w[0] & 2 != 0).then_some(depth),
        stencil: None,
        blend: (w[0] & 4 != 0).then_some(blend),
        write: core::array::from_fn(|n| w[0] >> (4 + n) & 1 != 0),
    })
}

pub(super) fn size(width: u32, height: u32) -> Result<usize, &'static str> {
    let side = 1..=MOST_SIDE;
    let pixels = width as usize * height as usize;
    if !side.contains(&width) || !side.contains(&height) || pixels > MOST_PIXELS {
        return Err("a picture of this size");
    }
    Ok(pixels)
}

/// Memory for pictures up to this size and a usual number of corners.
pub fn room(width: u32, height: u32) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    (pixels * 4 + (1 << 18)).next_multiple_of(4096)
}

/// Memory for one texture more.
pub fn texture_room(width: u32, height: u32) -> u64 {
    let one = Layout {
        width,
        height,
        levels: 1,
        cube: false,
    };
    one.room()
}

/// The part of a picture of this size that a draw goes to; `None` if that
/// is all of it. An error if there is none.
pub fn part(d: &Draw, width: u32, height: u32) -> Result<Option<Part>, &'static str> {
    if d.viewport == (0, 0, width, height) && d.scissor.is_none() {
        return Ok(None);
    }
    let [left, top, right, bottom] = raster::limits(d, width, height);
    if left >= right || top >= bottom {
        return Err("a part of the picture without pixels");
    }
    let part = Part {
        view: d.viewport,
        columns: [left as u32, right as u32 - 1],
        lines: [top as u32, bottom as u32 - 1],
    };
    part.fits(width, height)
        .then_some(Some(part))
        .ok_or("a view of this size")
}

/// The same for all that is drawn as it comes; points may lie past the
/// view, and nothing is left out for being the whole. None: nothing there
/// may change.
pub fn reach(d: &Draw, width: u32, height: u32) -> Option<Part> {
    let whole = Draw {
        viewport: (0, 0, width, height),
        ..*d
    };
    let d = if d.topology == Topology::Points {
        &whole
    } else {
        d
    };
    let [left, top, right, bottom] = raster::limits(d, width, height);
    (left < right && top < bottom).then(|| Part {
        view: d.viewport,
        columns: [left as u32, right as u32 - 1],
        lines: [top as u32, bottom as u32 - 1],
    })
}

impl Part {
    /// For points, which may lie past the view: only the picture ends them.
    pub(super) fn reaches(&self, width: u32, height: u32) -> bool {
        let (x, y, w, h) = self.view;
        let one = |from: i32, size: u32, [first, last]: [u32; 2], all: u32| {
            (-FARTHEST..=FARTHEST).contains(&from)
                && (1..=MOST_SIDE).contains(&size)
                && first <= last
                && last < all
        };
        one(x, w, self.columns, width) && one(y, h, self.lines, height)
    }
    pub(super) fn fits(&self, width: u32, height: u32) -> bool {
        let one = |from: i32, size: u32, [first, last]: [u32; 2], all: u32| {
            (-FARTHEST..=FARTHEST).contains(&from)
                && (1..=MOST_SIDE).contains(&size)
                && first <= last
                && last < all
                && i64::from(first) >= i64::from(from)
                && i64::from(last) < i64::from(from) + i64::from(size)
        };
        let (x, y, w, h) = self.view;
        one(x, w, self.columns, width) && one(y, h, self.lines, height)
    }
    pub(super) fn pack(&self) -> [u32; PART] {
        let (x, y, w, h) = self.view;
        let ([a, b], [c, d]) = (self.columns, self.lines);
        [x as u32, y as u32, w, h, a, b, c, d]
    }
    pub(super) fn unpack([x, y, w, h, a, b, c, d]: [u32; PART]) -> Self {
        Self {
            view: (x as i32, y as i32, w, h),
            columns: [a, b],
            lines: [c, d],
        }
    }
    fn all(width: u32, height: u32) -> Self {
        Self {
            view: (0, 0, width, height),
            columns: [0, width - 1],
            lines: [0, height - 1],
        }
    }
}

/// Write a draw and the picture it goes on into `memory`. Returns how many
/// words the order has and where the picture is.
pub fn put(
    memory: &mut [u32],
    p: &Pipeline,
    d: &Draw,
    to: &Target,
) -> Result<(usize, usize), &'static str> {
    put_as(memory, p, d, to, false)
}

/// What the fifth version has more.
struct Work<'a> {
    raw: Raw,
    given: Vec<&'a [[u8; 4]]>,
    uniforms: usize,
}
impl<'a> Work<'a> {
    fn new(p: &Pipeline, d: &Draw<'a>) -> Result<Self, &'static str> {
        if p.vertex_words.is_empty() || p.vertex_words.len() > MOST_PROGRAM {
            return Err("a program of this length");
        }
        if p.stride > MOST_STRIDE
            || p.attributes.len() > MOST_ATTRIBUTES
            || p.attributes.iter().any(|a| a.offset % 4 != 0)
        {
            return Err("vertices like these");
        }
        let raw = raw_corners(p, d)?;
        if raw.order.is_empty() || raw.vertices.len() + raw.order.len() > MOST_CORNERS {
            return Err("this number of corners");
        }
        let given = buffers(&p.vertex, d);
        Ok(Self {
            raw,
            uniforms: given.iter().map(|g| g.len()).sum(),
            given,
        })
    }
    fn head(&self, p: &Pipeline) -> Vec<u32> {
        let mut all = alloc::vec![
            p.vertex_words.len() as u32,
            p.stride,
            self.raw.order.len() as u32,
            p.attributes.len() as u32,
            self.given.len() as u32,
        ];
        all.extend(p.attributes.iter().flat_map(pack_attribute));
        all.extend(p.links.iter().map(|&n| n as u32));
        all.extend(self.given.iter().map(|g| g.len() as u32));
        all
    }
    /// What comes after everything else.
    fn tail(&self, p: &Pipeline) -> Vec<u32> {
        let numbers = self.given.iter().copied().flatten();
        let numbers = numbers.map(|v| u32::from_le_bytes(*v));
        let first = p.vertex_words.iter().chain(&self.raw.order).copied();
        first.chain(numbers).collect()
    }
}

/// The uniform numbers of each of a program's buffers.
fn buffers<'a>(p: &Program, d: &Draw<'a>) -> Vec<&'a [[u8; 4]]> {
    let given = p.buffers.iter().map(|b| {
        let given = d.uniforms.iter().find(|u| u.0 == *b);
        given.map_or(&[][..], |u| u.1.as_chunks::<4>().0)
    });
    given.collect()
}

/// An order as it will be, but for where its picture and textures are.
struct Built<'a, 'b> {
    words: Vec<u32>,
    textures: Vec<&'a Texture<'b>>,
    /// Where the first of them is told, and words for each.
    list: (usize, usize),
}
impl Built<'_, '_> {
    fn place(&mut self, picture: usize, textures: &[usize]) {
        self.words[HEAD - 1] = (picture / PAGE) as u32;
        for (n, at) in textures.iter().enumerate() {
            self.words[self.list.0 + n * self.list.1] = (at / PAGE) as u32;
        }
    }
}

/// Whether the first six versions have words for all of this.
fn sayable(s: &State, d: &Draw) -> bool {
    let factors = s.blend.into_iter().flat_map(|b| {
        let ((a, _, b), (c, _, d)) = (b.color, b.alpha);
        [a, b, c, d]
    });
    // The colour given means nothing without a factor that asks for it.
    let live = Live {
        mix: Live::default().mix,
        ..d.live
    };
    s.stencil.is_none()
        && CULL.contains(&s.cull)
        && factors.into_iter().all(|f| FACTOR.contains(&f))
        && d.topology.corners() == 3
        && live == Live::default()
}

/// `raw`: the vertex program's work is left to the driver.
fn build<'a, 'b>(
    p: &Pipeline,
    d: &'a Draw<'b>,
    (width, height): (u32, u32),
    cleared: f32,
    raw: bool,
) -> Result<Built<'a, 'b>, &'static str> {
    size(width, height)?;
    if !sayable(&p.state, d) {
        return Err("more than an order can say");
    }
    let part = part(d, width, height)?;
    let work = raw.then(|| Work::new(p, d)).transpose()?;
    let given = buffers(&p.pixel, d);
    let uniforms: usize = given.iter().map(|g| g.len()).sum();
    let more = work
        .as_ref()
        .map_or((0, 0), |w| (w.given.len(), w.uniforms));
    if given.len() + more.0 > MOST_BUFFERS || uniforms + more.1 > MOST_UNIFORMS {
        return Err("this many uniform numbers");
    }
    if p.pixel_words.is_empty() || p.pixel_words.len() > MOST_PROGRAM {
        return Err("a program of this length");
    }
    let corners: Vec<u32> = match &work {
        Some(w) => w.raw.vertices.clone(),
        None => corners(p, d)?.iter().map(|v| v.to_bits()).collect(),
    };
    let each = 4 + p.links.len();
    if corners.is_empty() || corners.len() > MOST_CORNERS || each - 4 > MOST_NUMBERS {
        return Err("this number of corners");
    }
    let mut textures = Vec::new();
    for (n, binding) in p.pixel.textures.iter().enumerate() {
        let found = d.textures.iter().find(|t| t.0 == *binding);
        let t = &found.ok_or("a texture that was not given")?.1;
        if t.cube != (p.pixel.cubes >> n & 1 != 0) {
            return Err("a texture of another kind");
        }
        if t.look.depth {
            return Err("more than an order can say");
        }
        textures.push(t);
    }
    let plain = textures.iter().all(|t| Stored::new(t, 0).plain());
    let magic = match (given.len(), textures.len()) {
        _ if raw => WITH_VERTICES,
        _ if part.is_some() || !plain => WITH_LEVELS,
        (0, 0) => MAGIC,
        (0, _) => WITH_TEXTURES,
        _ => WITH_UNIFORMS,
    };
    let [flags, depth, color, alpha] = pack(&p.state);
    let mut words = alloc::vec![
        magic,
        width,
        height,
        p.pixel_words.len() as u32,
        each as u32,
        corners.len() as u32,
        flags,
        depth,
        color,
        alpha,
        cleared.to_bits(),
        0,
    ];
    let mut each_texture = EACH_TEXTURE;
    if magic >= WITH_LEVELS {
        each_texture += 1;
        words.extend(part.unwrap_or(Part::all(width, height)).pack());
    }
    let list = (words.len() + 1, each_texture);
    if magic != MAGIC {
        words.push(textures.len() as u32);
        let told = textures.iter().map(|t| Stored::new(t, 0).pack());
        told.for_each(|t| words.extend(&t[..each_texture]));
    }
    if !given.is_empty() || magic >= WITH_LEVELS {
        words.push(given.len() as u32);
        words.extend(given.iter().map(|g| g.len() as u32));
    }
    words.extend(work.iter().flat_map(|w| w.head(p)));
    words.extend(&p.pixel_words);
    words.extend(&corners);
    let numbers = given.iter().copied().flatten();
    words.extend(numbers.map(|v| u32::from_le_bytes(*v)));
    words.extend(work.iter().flat_map(|w| w.tail(p)));
    Ok(Built {
        words,
        textures,
        list,
    })
}

/// A texture into shared memory, at or after `from`. Returns where it is
/// and where it ends.
fn store(memory: &mut [u32], t: &Texture, from: usize) -> Result<(usize, usize), &'static str> {
    let to = Stored::new(t, from.next_multiple_of(PAGE));
    let end = to.at + to.words();
    let all = memory.get_mut(to.at..end).ok_or("no room")?;
    let lines = all.chunks_mut(to.pitch() as usize);
    let lines = lines.take(to.layout().lines() as usize);
    let wide = to.layout().wide() as usize;
    // Whoever worked on the corners found that all the textures fit.
    for (line, from) in lines.zip(t.texels.chunks(t.pitch as usize)) {
        line[..wide].copy_from_slice(&from[..wide]);
    }
    Ok((to.at, end))
}

/// The picture as it is, into shared memory without padding.
fn show(there: Option<&mut [u32]>, to: &Target) -> Result<(), &'static str> {
    let there = there.ok_or("no room")?;
    let (wide, pitch) = (to.width as usize, to.pitch as usize);
    if to.color.len() < pitch * (to.height as usize - 1) + wide || pitch < wide {
        return Err("a picture outside its memory");
    }
    for (line, from) in there.chunks_mut(wide).zip(to.color.chunks(pitch)) {
        line.copy_from_slice(&from[..wide]);
    }
    Ok(())
}

/// What all depths are.
fn depths(to: &Target) -> Result<f32, &'static str> {
    let pixels = size(to.width, to.height)?;
    let depths = to.depth.as_ref().and_then(|d| d.get(..pixels));
    let depths = depths.ok_or("no depths")?;
    if depths.iter().any(|v| v.to_bits() != depths[0].to_bits()) {
        return Err("depths from another draw");
    }
    Ok(depths[0])
}

/// `raw`: the vertex program's work is left to the driver.
pub fn put_as(
    memory: &mut [u32],
    p: &Pipeline,
    d: &Draw,
    to: &Target,
    raw: bool,
) -> Result<(usize, usize), &'static str> {
    let pixels = size(to.width, to.height)?;
    let cleared = p.state.depth.map_or(Ok(1.0), |_| depths(to))?;
    let mut order = build(p, d, (to.width, to.height), cleared, raw)?;
    let words = order.words.len();
    let picture = words.next_multiple_of(PAGE);
    let mut end = picture + pixels;
    let mut places = Vec::new();
    for t in &order.textures {
        let (at, after) = store(memory, t, end)?;
        places.push(at);
        end = after;
    }
    order.place(picture, &places);
    show(memory.get_mut(picture..picture + pixels), to)?;
    memory[..words].copy_from_slice(&order.words);
    Ok((words, picture))
}

/// Several draws on one picture as one order; for each, whether its vertex
/// program's work is left to the driver.
pub fn put_several(
    memory: &mut [u32],
    all: &[Step],
    to: &Target,
    raw: &[bool],
) -> Result<(usize, usize), &'static str> {
    if all.is_empty() || all.len() > MOST_DRAWS {
        return Err("this many draws at once");
    }
    let pixels = size(to.width, to.height)?;
    // What all depths are, if that is known; those given, until then.
    let (mut now, mut given) = (None, true);
    let mut head = alloc::vec![TOGETHER, all.len() as u32];
    let mut orders = Vec::with_capacity(all.len());
    for (s, &raw) in all.iter().zip(raw) {
        if s.clear.is_some() {
            (now, given) = (s.clear, false);
        }
        let mut keep = 0;
        if let Some(depth) = s.pipeline.state.depth {
            if to.depth.is_none() {
                return Err("no depths");
            }
            if given {
                (now, given) = (Some(depths(to)?), false);
            }
            keep = if now.is_none() { KEEP } else { 0 };
            if depth.write {
                (now, given) = (None, false);
            }
        }
        let cleared = match keep {
            0 => s.clear.or(now).unwrap_or(1.0),
            _ => 1.0,
        };
        let order = build(s.pipeline, &s.draw, (to.width, to.height), cleared, raw)?;
        head.push(order.words.len() as u32 | keep);
        orders.push(order);
    }
    let words = head.len() + orders.iter().map(|o| o.words.len()).sum::<usize>();
    if words > MOST_WORDS {
        return Err("an order this long");
    }
    let picture = words.next_multiple_of(PAGE);
    let mut end = picture + pixels;
    // One that several draws have is there once.
    let mut there: Vec<(&Texture, usize)> = Vec::new();
    for order in &mut orders {
        let mut places = Vec::new();
        for &t in &order.textures {
            let same = |o: &&(&Texture, usize)| {
                core::ptr::eq(o.0.texels, t.texels)
                    && (o.0.pitch, o.0.layout()) == (t.pitch, t.layout())
            };
            let at = match there.iter().find(same) {
                Some(o) => o.1,
                None => {
                    let (at, after) = store(memory, t, end)?;
                    end = after;
                    there.push((t, at));
                    at
                }
            };
            places.push(at);
        }
        order.place(picture, &places);
    }
    show(memory.get_mut(picture..picture + pixels), to)?;
    let all = head.iter().chain(orders.iter().flat_map(|o| &o.words));
    memory.iter_mut().zip(all).for_each(|(to, v)| *to = *v);
    Ok((words, picture))
}

/// Everything an order of any version has the driver draw, one after the
/// other on one picture, and for each whether the depths are those the ones
/// before left. For all of them what [`read`] says holds.
pub fn read_all(words: &[u32], memory: usize) -> Result<Vec<(Order<'_>, bool)>, &'static str> {
    if words.first() != Some(&TOGETHER) {
        return Ok(alloc::vec![(read(words, memory)?, false)]);
    }
    let count = *words.get(1).ok_or("cut short")? as usize;
    if !(1..=MOST_DRAWS).contains(&count) {
        return Err("this many draws at once");
    }
    let (sizes, mut rest) = words[2..].split_at_checked(count).ok_or("cut short")?;
    let mut all: Vec<(Order, bool)> = Vec::with_capacity(count);
    for &n in sizes {
        let (own, others) = (rest.split_at_checked((n & !KEEP) as usize)).ok_or("cut short")?;
        rest = others;
        let (order, keep) = (read(own, memory)?, n & KEEP != 0);
        let same = |o: &Order| (o.width, o.height, o.picture);
        if all.first().is_some_and(|f| same(&f.0) != same(&order)) {
            return Err("draws on several pictures");
        }
        if order.picture < words.len() || order.textures.iter().any(|t| t.at < words.len()) {
            return Err("a picture outside its memory");
        }
        // Else they would be another program's.
        let before = all.iter().any(|o| o.0.state.depth.is_some());
        if keep && !(before && order.state.depth.is_some()) {
            return Err("depths that nobody left");
        }
        all.push((order, keep));
    }
    if !rest.is_empty() {
        return Err("an order that does not add up");
    }
    Ok(all)
}

/// `words`: the driver's own copy of an order. `memory`: words of the
/// shared memory. Everything the order says about sizes holds afterwards;
/// the program is only as long as it says.
pub fn read(words: &[u32], memory: usize) -> Result<Order<'_>, &'static str> {
    let (head, rest) = words.split_first_chunk::<HEAD>().ok_or("cut short")?;
    let [
        magic,
        width,
        height,
        program,
        each,
        corners,
        flags,
        depth,
        color,
        alpha,
        cleared,
        picture,
    ] = *head;
    let (part, rest) = match magic {
        WITH_LEVELS | WITH_VERTICES => {
            let (part, rest) = rest.split_first_chunk::<PART>().ok_or("cut short")?;
            (Some(Part::unpack(*part)), rest)
        }
        _ => (None, rest),
    };
    let each_texture = match magic {
        WITH_LEVELS | WITH_VERTICES => EACH_TEXTURE + 1,
        _ => EACH_TEXTURE,
    };
    let (list, rest) = match magic {
        MAGIC => (&[][..], rest),
        WITH_TEXTURES | WITH_UNIFORMS | WITH_LEVELS | WITH_VERTICES => {
            let (&n, rest) = rest.split_first().ok_or("cut short")?;
            if n == 0 && magic == WITH_TEXTURES || n as usize > MOST_TEXTURES {
                return Err("this number of textures");
            }
            let n = n as usize * each_texture;
            rest.split_at_checked(n).ok_or("cut short")?
        }
        _ => return Err("an order of another version"),
    };
    let (sizes, rest) = match magic {
        WITH_UNIFORMS | WITH_LEVELS | WITH_VERTICES => {
            let (&n, rest) = rest.split_first().ok_or("cut short")?;
            if n == 0 && magic == WITH_UNIFORMS || n as usize > MOST_BUFFERS {
                return Err("this number of buffers");
            }
            rest.split_at_checked(n as usize).ok_or("cut short")?
        }
        _ => (&[][..], rest),
    };
    let numbers = (each as usize).checked_sub(4);
    let numbers = numbers.filter(|n| *n <= MOST_NUMBERS);
    let numbers = numbers.ok_or("this many numbers for a pixel")?;
    let (stage, rest) = match magic {
        WITH_VERTICES => {
            let (stage, rest) = Stated::read(rest, numbers)?;
            (Some(stage), rest)
        }
        _ => (None, rest),
    };
    let more = stage.as_ref().map_or(&[][..], |s| s.sizes);
    if sizes.len() + more.len() > MOST_BUFFERS
        || sizes
            .iter()
            .chain(more)
            .any(|&n| n as usize > MOST_UNIFORMS)
    {
        return Err("this many uniform numbers");
    }
    let more: usize = more.iter().map(|&n| n as usize).sum();
    let uniforms: usize = sizes.iter().map(|&n| n as usize).sum();
    let pixels = size(width, height)?;
    let (program, each, corners) = (program as usize, each as usize, corners as usize);
    if program == 0
        || program > MOST_PROGRAM
        || corners == 0
        || corners > MOST_CORNERS
        || uniforms + more > MOST_UNIFORMS
        || rest.len()
            != program
                + corners
                + uniforms
                + stage.as_ref().map_or(0, |s| s.program + s.order + more)
        || match &stage {
            Some(s) => corners % (s.stride as usize / 4) != 0 || corners + s.order > MOST_CORNERS,
            None => corners % (3 * each) != 0,
        }
    {
        return Err("an order that does not add up");
    }
    let picture = picture as usize * PAGE;
    if picture < words.len() || picture.checked_add(pixels).is_none_or(|end| end > memory) {
        return Err("a picture outside its memory");
    }
    if part.is_some_and(|p| !p.fits(width, height)) {
        return Err("a view of this size");
    }
    let part = part.filter(|p| *p != Part::all(width, height));
    let mut textures = Vec::with_capacity(MOST_TEXTURES);
    for t in list.chunks_exact(each_texture) {
        // Of the older versions, each has one level.
        let more = t.get(EACH_TEXTURE).copied().unwrap_or(1);
        let t = Stored::unpack([t[0], t[1], t[2], more])?;
        let end = t.at.checked_add(t.words());
        if t.at < words.len() || end.is_none_or(|end| end > memory) {
            return Err("a texture outside its memory");
        }
        // The card would read what it is writing. The last page of the
        // picture is all its own.
        let after = (picture + pixels).next_multiple_of(PAGE);
        if t.at < after && t.at + t.words() > picture {
            return Err("a texture in the picture");
        }
        textures.push(t);
    }
    let (program, rest) = rest.split_at(program);
    let (corners, mut rest) = rest.split_at(corners);
    let uniforms = sizes.iter().map(|&n| {
        let (own, others) = rest.split_at(n as usize);
        rest = others;
        own
    });
    let uniforms = uniforms.collect();
    let cleared = f32::from_bits(cleared);
    let odd = |v: &u32| !f32::from_bits(*v).is_finite();
    if !(0.0..=1.0).contains(&cleared) || stage.is_none() && corners.iter().any(odd) {
        return Err("a number that is none");
    }
    let vertices = stage.map(|s| s.with(rest, corners)).transpose()?;
    Ok(Order {
        width,
        height,
        state: unpack([flags, depth, color, alpha])?,
        cleared,
        program,
        each,
        corners,
        vertices,
        picture,
        part,
        textures,
        uniforms,
    })
}

/// What an order says of its vertices before they come.
struct Stated<'a> {
    program: usize,
    stride: u32,
    order: usize,
    attributes: Vec<Attribute>,
    links: Vec<usize>,
    sizes: &'a [u32],
}
impl<'a> Stated<'a> {
    fn read(words: &'a [u32], links: usize) -> Result<(Self, &'a [u32]), &'static str> {
        let (head, rest) = words.split_first_chunk::<STAGE>().ok_or("cut short")?;
        let [program, stride, order, attributes, buffers] = *head;
        let [program, order, attributes, buffers] =
            [program, order, attributes, buffers].map(|n| n as usize);
        if program == 0
            || program > MOST_PROGRAM
            || !(4..=MOST_STRIDE).contains(&stride)
            || stride % 4 != 0
            || order == 0
            || order > MOST_CORNERS
            || order % 3 != 0
            || attributes > MOST_ATTRIBUTES
            || buffers > MOST_BUFFERS
        {
            return Err("vertices like these");
        }
        let (all, rest) = rest.split_at_checked(attributes * 2).ok_or("cut short")?;
        let (links, rest) = rest.split_at_checked(links).ok_or("cut short")?;
        let (sizes, rest) = rest.split_at_checked(buffers).ok_or("cut short")?;
        let all = all.as_chunks::<2>().0.iter();
        let attributes: Result<_, _> = all.map(|a| unpack_attribute(*a, stride)).collect();
        let stated = Self {
            program,
            stride,
            order,
            attributes: attributes?,
            links: links.iter().map(|&n| n as usize).collect(),
            sizes,
        };
        Ok((stated, rest))
    }
    /// `rest`: as long as was said.
    fn with(self, rest: &'a [u32], corners: &[u32]) -> Result<Vertices<'a>, &'static str> {
        let (program, rest) = rest.split_at_checked(self.program).ok_or("cut short")?;
        let (order, mut rest) = rest.split_at_checked(self.order).ok_or("cut short")?;
        let there = corners.len() / (self.stride as usize / 4);
        if order.iter().any(|&n| n as usize >= there) {
            return Err("a vertex that is not there");
        }
        let mut uniforms = Vec::with_capacity(self.sizes.len());
        for &n in self.sizes {
            let (own, others) = rest.split_at_checked(n as usize).ok_or("cut short")?;
            uniforms.push(own);
            rest = others;
        }
        Ok(Vertices {
            program,
            stride: self.stride,
            attributes: self.attributes,
            links: self.links,
            order,
            uniforms,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Not this draw.
    Refused,
    /// No draw any more.
    Gone,
}

fn triangles(d: &Draw) -> u32 {
    match d.topology {
        Topology::Triangles => d.count / 3,
        _ => d.count.saturating_sub(2),
    }
}

type Run<'a> = dyn FnMut(&mut [u32], usize) -> Result<(), Fail> + 'a;

/// Draws with the card where a driver does it, and with [`Reference`] what
/// it does not do. Either way the picture is right.
pub struct Far<'a> {
    memory: &'a mut [u32],
    run: Box<Run<'a>>,
    gone: bool,
    by_card: bool,
    /// Draws the card did, and those it did not.
    pub drew: [u64; 2],
    /// Draws whose vertex program the card ran too.
    pub whole: u64,
    /// Pictures of several draws that were one order.
    pub at_once: u64,
    forget: bool,
    raw: bool,
    together: bool,
    /// So many pixels in all of its draws had the smallest such order that
    /// was refused, and how often one was.
    apart: (u64, u8),
    /// Vertex programs the driver took finished corners of and nothing
    /// else, by a number made from their words, and how often.
    finished: Vec<(u32, u8)>,
}
/// So many of those are remembered.
const MOST_FINISHED: usize = 32;
/// After so many times a program is not asked for again. Once may only mean
/// that the driver had too much to do.
const REFUSALS: u8 = 3;

impl<'a> Far<'a> {
    /// `run` has the driver carry out the order in the memory (so many
    /// words) and returns when it is done.
    pub fn new(
        memory: &'a mut [u32],
        run: impl FnMut(&mut [u32], usize) -> Result<(), Fail> + 'a,
    ) -> Self {
        Self {
            memory,
            run: Box::new(run),
            gone: false,
            by_card: false,
            drew: [0; 2],
            whole: 0,
            at_once: 0,
            forget: false,
            raw: true,
            together: false,
            apart: (u64::MAX, 0),
            finished: Vec::new(),
        }
    }

    /// Never ask the card to run a vertex program.
    pub fn finished_corners(mut self) -> Self {
        self.raw = false;
        self
    }

    /// All of [`Renderer::several`] in one order, where the driver takes
    /// that. The memory has to hold all their textures at once.
    pub fn together(mut self) -> Self {
        self.together = true;
        self
    }

    /// The depths are of no use after each draw, or after all of several.
    /// The card keeps them to
    /// itself: without this, draws that write depths are the processor's.
    pub fn forget_depths(mut self) -> Self {
        self.forget = true;
        self
    }

    /// Did the card do the last draw?
    pub fn by_card(&self) -> bool {
        self.by_card
    }

    fn far(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, Fail> {
        if p.state.depth.is_some_and(|d| d.write) && !self.forget {
            return Err(Fail::Refused);
        }
        let mut asked = false;
        if self.may_be_raw(p)
            && let Ok(order) = put_as(self.memory, p, d, to, true)
        {
            asked = true;
            let triangles = triangles(d);
            match self.carry_out(order, triangles, to) {
                Err(Fail::Refused) => (),
                done => {
                    self.whole += u64::from(done.is_ok());
                    return done;
                }
            }
        }
        let order = put(self.memory, p, d, to).map_err(|_| Fail::Refused)?;
        let triangles = self.memory[5] / self.memory[4] / 3;
        let done = self.carry_out(order, triangles, to);
        // Only then was it the vertices, and not the picture or the rest.
        if asked && done.is_ok() {
            self.not_raw(p);
        }
        done
    }

    fn may_be_raw(&self, p: &Pipeline) -> bool {
        self.raw && !self.finished.contains(&(name(p), REFUSALS))
    }
    fn not_raw(&mut self, p: &Pipeline) {
        let name = name(p);
        match self.finished.iter().position(|f| f.0 == name) {
            Some(n) => self.finished[n].1 = (self.finished[n].1 + 1).min(REFUSALS),
            None if self.finished.len() < MOST_FINISHED => self.finished.push((name, 1)),
            None => (),
        }
    }

    /// All in one order.
    fn far_all(&mut self, all: &[Step], to: &mut Target) -> Result<Drawn, Fail> {
        let writes = |s: &Step| s.pipeline.state.depth.is_some_and(|d| d.write);
        let pixels = u64::from(to.width) * u64::from(to.height) * all.len() as u64;
        if !self.together
            || all.len() < 2
            || all.iter().any(writes) && !self.forget
            || self.apart.1 >= REFUSALS && pixels >= self.apart.0
        {
            return Err(Fail::Refused);
        }
        let triangles = all.iter().map(|s| triangles(&s.draw)).sum();
        let mut raw: Vec<bool> = (all.iter())
            .map(|s| self.may_be_raw(s.pipeline) && Work::new(s.pipeline, &s.draw).is_ok())
            .collect();
        let order = put_several(self.memory, all, to, &raw).map_err(|_| Fail::Refused)?;
        let mut done = self.carry_out(order, triangles, to);
        if done == Err(Fail::Refused) && raw.contains(&true) {
            let asked = core::mem::replace(&mut raw, alloc::vec![false; all.len()]);
            let order = put_several(self.memory, all, to, &raw).map_err(|_| Fail::Refused)?;
            done = self.carry_out(order, triangles, to);
            if done.is_ok() {
                let asked = all.iter().zip(asked).filter(|a| a.1);
                asked.for_each(|(s, _)| self.not_raw(s.pipeline));
            }
        }
        match done {
            Ok(_) => self.whole += raw.iter().filter(|r| **r).count() as u64,
            Err(Fail::Refused) => {
                self.apart = (self.apart.0.min(pixels), (self.apart.1 + 1).min(REFUSALS));
            }
            Err(Fail::Gone) => (),
        }
        done
    }

    fn carry_out(
        &mut self,
        (words, at): (usize, usize),
        triangles: u32,
        to: &mut Target,
    ) -> Result<Drawn, Fail> {
        (self.run)(self.memory, words)?;
        let wide = to.width as usize;
        let from = self.memory[at..].chunks(wide).take(to.height as usize);
        for (line, from) in to.color.chunks_mut(to.pitch as usize).zip(from) {
            line[..wide].copy_from_slice(from);
        }
        Ok(Drawn {
            triangles,
            pixels: 0,
        })
    }
}

/// A number made from the words of its vertex program.
fn name(p: &Pipeline) -> u32 {
    p.vertex_words.iter().fold(0x811c_9dc5u32, |h, v| {
        (h ^ v).wrapping_mul(0x0100_0193).rotate_left(5)
    })
}

/// Whether one of them tests with depths another one wrote.
fn hang_together(all: &[Step]) -> bool {
    let mut written = false;
    all.iter().any(|s| {
        written &= s.clear.is_none();
        let depth = s.pipeline.state.depth;
        let needs = written && depth.is_some();
        written |= depth.is_some_and(|d| d.write);
        needs
    })
}

impl Renderer for Far<'_> {
    fn name(&self) -> &str {
        if self.by_card {
            "the card"
        } else {
            Reference.name()
        }
    }

    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
        self.by_card = false;
        if !self.gone {
            match self.far(p, d, to) {
                Ok(drawn) => {
                    self.by_card = true;
                    self.drew[0] += 1;
                    return Ok(drawn);
                }
                Err(why) => self.gone = why == Fail::Gone,
            }
        }
        self.drew[1] += 1;
        Reference.draw(p, d, to)
    }

    fn several(&mut self, all: &[Step], to: &mut Target) -> Result<Drawn, &'static str> {
        self.by_card = false;
        if !self.gone {
            match self.far_all(all, to) {
                Ok(drawn) => {
                    self.by_card = true;
                    self.drew[0] += all.len() as u64;
                    self.at_once += 1;
                    return Ok(drawn);
                }
                Err(why) => self.gone = why == Fail::Gone,
            }
        }
        // The card would not hand on the depths from one to the next.
        if self.forget && hang_together(all) {
            self.drew[1] += all.len() as u64;
            return Reference.several(all, to);
        }
        one_by_one(self, all, to)
    }
}

/// The other end, for a driver whose card does not draw: carry out `order`
/// on the picture with the processor. `texels`: the words of each texture.
pub fn by_reference(
    order: &Order,
    picture: &mut [u32],
    texels: &[Vec<u32>],
) -> Result<Drawn, &'static str> {
    by_reference_on(order, picture, texels, &mut Vec::new(), false)
}

/// The same with the depths of the draws before, for the next one.
pub fn by_reference_on(
    order: &Order,
    picture: &mut [u32],
    texels: &[Vec<u32>],
    depths: &mut Vec<f32>,
    keep: bool,
) -> Result<Drawn, &'static str> {
    // Finished corners are vertices already: hand them through.
    let ports = |n: usize| shader::Port {
        location: n as u32 / 4,
        component: n as u32 % 4,
        reg: n as u32,
        flat: false,
    };
    let through = || Program {
        stage: Stage::Vertex,
        blocks: alloc::vec![shader::Block {
            ops: Vec::new(),
            end: shader::End::Done,
        }],
        registers: order.each as u32,
        constants: Vec::new(),
        initial: Vec::new(),
        inputs: (0..order.each).map(ports).collect(),
        outputs: (0..order.each).map(ports).collect(),
        special_in: Vec::new(),
        special_out: alloc::vec![(shader::Special::Position, 0)],
        buffers: Vec::new(),
        textures: Vec::new(),
        cubes: 0,
        kills: false,
    };
    let pixel = Program::new(order.program, Stage::Fragment)?;
    if pixel.inputs.len() != order.each - 4
        || pixel.buffers.len() != order.uniforms.len()
        || pixel.textures.len() != order.textures.len()
        || (order.textures.iter().enumerate()).any(|(n, t)| t.cube != (pixel.cubes >> n & 1 != 0))
    {
        return Err("a program that asks for something else");
    }
    let textures: Vec<(u32, Texture)> = (order.textures.iter().zip(texels))
        .zip(&pixel.textures)
        .map(|((t, texels), &binding)| {
            let texture = Texture {
                width: t.width,
                height: t.height,
                pitch: t.pitch(),
                texels,
                look: t.look,
                levels: t.levels,
                cube: t.cube,
            };
            (binding, texture)
        })
        .collect();
    let bytes = |words: &&[u32]| words.iter().flat_map(|v| v.to_le_bytes()).collect();
    let numbers: Vec<Vec<u8>> = order.uniforms.iter().map(bytes).collect();
    let uniforms = pixel.buffers.iter().copied();
    let mut uniforms: Vec<(u32, &[u8])> = uniforms.zip(numbers.iter().map(|n| &n[..])).collect();
    let attributes = (0..order.each.div_ceil(4) as u32).map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float((order.each as u32 - n * 4).min(4)),
    });
    let own = order.vertices.as_ref();
    let vertex = match own {
        Some(v) => Program::new(v.program, Stage::Vertex)?,
        None => through(),
    };
    let more: Vec<Vec<u8>> = own.map_or(Vec::new(), |v| v.uniforms.iter().map(bytes).collect());
    if vertex.buffers.len() != more.len()
        || own.is_some_and(|v| v.links.iter().any(|&n| n >= vertex.outputs.len()))
    {
        return Err("a program that asks for something else");
    }
    // Where both programs have the same buffer it is there twice.
    uniforms.extend(
        vertex
            .buffers
            .iter()
            .copied()
            .zip(more.iter().map(|n| &n[..])),
    );
    let p = Pipeline {
        vertex,
        links: own.map_or((4..order.each).collect(), |v| v.links.clone()),
        pixel,
        vertex_words: Vec::new(),
        pixel_words: Vec::new(),
        stride: own.map_or(order.each as u32 * 4, |v| v.stride),
        attributes: own.map_or(attributes.collect(), |v| v.attributes.clone()),
        state: order.state,
    };
    let bytes: Vec<u8> = order.corners.iter().flat_map(|v| v.to_le_bytes()).collect();
    let d = Draw {
        topology: Topology::Triangles,
        vertices: &bytes,
        indices: own.map_or(Indices::None { first: 0 }, |v| Indices::U32(v.order)),
        count: own.map_or(order.corners.len() / order.each, |v| v.order.len()) as u32,
        uniforms: &uniforms,
        textures: &textures,
        viewport: order
            .part
            .map_or((0, 0, order.width, order.height), |p| p.view),
        scissor: order.part.map(|p| {
            let ([left, right], [top, bottom]) = (p.columns, p.lines);
            let size = (right - left + 1, bottom - top + 1);
            (left as i32, top as i32, size.0, size.1)
        }),
        live: super::Live::default(),
    };
    let pixels = (order.width * order.height) as usize;
    if !keep || depths.len() != pixels {
        depths.clear();
        depths.resize(pixels, order.cleared);
    }
    let mut to = Target {
        width: order.width,
        height: order.height,
        pitch: order.width,
        color: picture,
        depth: Some(depths),
        stencil: None,
    };
    Reference.draw(&p, &d, &mut to)
}
