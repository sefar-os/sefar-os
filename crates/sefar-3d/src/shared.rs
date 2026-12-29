// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Draws on pictures that stay in the memory a program shares with a
//! driver: the seventh version of an order (docs/webgl-card-plan.md, step
//! D-3). Colors, depths and stencils lie where the program says, from one
//! order to the next, so that it can draw on them itself in between. An
//! order names places; the program has written its caches back before, and
//! forgets what it had read of the pictures after.
//!
//! The driver answers in the first words of the memory how many of the
//! draws, from the first on, are done, and why the next one is not.
use super::{
    tiles,
    wire::{self, Part, Stored, nth, number, pack_attribute, unpack_attribute},
    *,
};

pub const SHARED: u32 = 0x5333_4407;
pub const ANSWER: u32 = 0x5333_4507;
/// Words of an answer: what it is, draws done, how depths lie, the most
/// pixels of a picture, then the reason, in bytes.
pub const REPLY: usize = 16;
/// Words of an order, and draws in it.
pub const MOST_LETTER: usize = 1 << 16;
pub const MOST_DRAWS: usize = 256;
const MOST_PROGRAMS: usize = 128;
const MOST_COUNT: u32 = 1 << 24;
const HEAD: usize = 12;
/// Samples, where there are more than one.
const FOUR: u32 = 4;
/// Where a page starts.
const PAGE: usize = 1024;

/// What is drawn into. Places are words of the memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub color: usize,
    /// Texels from line to line.
    pub pitch: u32,
    /// Red comes first, as in WebGL's textures.
    pub rgba: bool,
    /// Both begin with a page and lie as [`tiles`] says.
    pub depth: Option<usize>,
    pub stencil: Option<usize>,
    /// Bit 6 of what lies in tiles is changed.
    pub turned: bool,
    /// Four samples a pixel, and in which order their depths lie
    /// ([`tiles::sample_at`]). Colors then begin with a page too, and are in
    /// tiles, as told there.
    pub four: Option<u8>,
}
impl Canvas {
    /// Bytes from line to line of the tiles of depths and stencils, and how
    /// many lines.
    pub fn depths(&self) -> (u32, u32) {
        match self.four {
            Some(_) => tiles::four_depths(self.width, self.height),
            None => tiles::depths(self.width, self.height),
        }
    }
    pub fn stencils(&self) -> (u32, u32) {
        match self.four {
            Some(_) => tiles::four_stencils(self.width, self.height),
            None => tiles::stencils(self.width, self.height),
        }
    }
    /// Words of all colors.
    pub fn color_words(&self) -> usize {
        match self.four {
            Some(_) => {
                let (pitch, lines) = tiles::depths(self.width, self.height);
                (pitch * lines) as usize
            }
            None => self.pitch as usize * self.height as usize,
        }
    }
    /// Of a sample's color, among all words; of its depth, among theirs;
    /// of its stencil, among their bytes.
    pub fn color_at(&self, x: u32, y: u32, sample: u32) -> usize {
        match self.four {
            Some(_) => {
                let (pitch, lines) = tiles::depths(self.width, self.height);
                let before = (pitch * lines / 4 * sample) as usize;
                self.color + before + tiles::depth_at(x, y, pitch, self.turned)
            }
            None => self.color + (y * self.pitch + x) as usize,
        }
    }
    pub fn depth_at(&self, x: u32, y: u32, sample: u32) -> usize {
        let (x, y) = self.sample(x, y, sample);
        tiles::depth_at(x, y, self.depths().0, self.turned)
    }
    pub fn stencil_at(&self, x: u32, y: u32, sample: u32) -> usize {
        let (x, y) = self.sample(x, y, sample);
        tiles::stencil_at(x, y, self.stencils().0, self.turned)
    }
    fn sample(&self, x: u32, y: u32, n: u32) -> (u32, u32) {
        self.four
            .map_or((x, y), |order| tiles::sample_at(x, y, n, order))
    }
    /// Samples a pixel.
    pub fn samples(&self) -> u32 {
        if self.four.is_some() { 4 } else { 1 }
    }
}

/// One draw.
#[derive(Clone, Debug)]
pub struct Work<'a> {
    pub state: State,
    pub live: Live,
    pub topology: Topology,
    /// For a canvas with four samples.
    pub cover: Cover,
    pub part: Part,
    /// SPIR-V, vertices and pixels.
    pub programs: [&'a [u32]; 2],
    /// For each input of the pixel program: which output.
    pub links: Vec<usize>,
    /// Bytes, whole words.
    pub stride: u32,
    pub attributes: Vec<Attribute>,
    /// Where the vertices are, and how many words.
    pub vertices: (usize, usize),
    /// Where their numbers are, 32 bits each. Whatever they are, nothing
    /// past the vertices is read.
    pub order: Option<usize>,
    pub count: u32,
    /// In the order of the pixel program's own, and where red, green, blue
    /// and opacity come from ([`Program::swizzled`]).
    pub textures: Vec<(Stored, [u8; 4])>,
    /// For the pixel program, then for that of the vertices.
    pub uniforms: [Vec<&'a [u32]>; 2],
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
const CULL: [Cull; 4] = [Cull::None, Cull::Front, Cull::Back, Cull::Both];
const FACTOR: [Factor; 15] = [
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
    Factor::Given,
    Factor::LessGiven,
    Factor::GivenAlpha,
    Factor::LessGivenAlpha,
    Factor::Room,
];
const SUM: [Sum; 3] = [Sum::Add, Sum::Subtract, Sum::ReverseSubtract];
const CHANGE: [Change; 8] = [
    Change::Keep,
    Change::Zero,
    Change::Replace,
    Change::Up,
    Change::Down,
    Change::UpAround,
    Change::DownAround,
    Change::Invert,
];
const TOPOLOGY: [Topology; 6] = [
    Topology::Triangles,
    Topology::Strip,
    Topology::Fan,
    Topology::Points,
    Topology::Lines,
    Topology::LineStrip,
];

/// Words of the state and all that goes with it.
const STATE: usize = 17;
fn pack_state(s: &State, l: &Live, t: Topology, c: &Cover) -> [u32; STATE] {
    let mix = |(a, how, b): (Factor, Sum, Factor)| {
        number(&FACTOR, a) | number(&SUM, how) << 4 | number(&FACTOR, b) << 8
    };
    let write = s.write.iter().rev().fold(0, |v, &w| v << 1 | u32::from(w));
    let depth = s.depth.map_or(0, |d| {
        1 | u32::from(d.write) << 1 | number(&COMPARE, d.test) << 2
    });
    let faces = s.stencil.map_or([0; 2], |both| {
        both.map(|f| {
            1 | number(&COMPARE, f.test) << 1
                | number(&CHANGE, f.fail) << 4
                | number(&CHANGE, f.behind) << 7
                | number(&CHANGE, f.pass) << 10
        })
    });
    let blend = s
        .blend
        .map_or(0, |b| 1 << 31 | mix(b.color) | mix(b.alpha) << 16);
    let marks = l
        .marks
        .map(|m| u32::from(m.read) | u32::from(m.write) << 8 | u32::from(m.value) << 16);
    let numbers = [
        l.depths[0],
        l.depths[1],
        l.offset.steps,
        l.offset.slope,
        l.offset.least,
        l.mix[0],
        l.mix[1],
        l.mix[2],
        l.mix[3],
    ]
    .map(f32::to_bits);
    let mut all = [0; STATE];
    all[0] = u32::from(s.front_against_clock)
        | number(&CULL, s.cull) << 1
        | write << 4
        | number(&TOPOLOGY, t) << 8;
    all[1] = depth;
    all[2..4].copy_from_slice(&faces);
    all[4] = blend;
    all[5..7].copy_from_slice(&marks);
    all[7..16].copy_from_slice(&numbers);
    // Nothing where it says nothing, as before there was any.
    all[16] = u32::from(c.mask ^ 15) | u32::from(c.by_opacity) << 4 | u32::from(c.opaque) << 5;
    all
}
fn unpack_state(w: &[u32; STATE]) -> Result<(State, Live, Topology, Cover), &'static str> {
    let odd = w[0] >> 11 != 0
        || w[0] & 8 != 0
        || w[1] >> 5 != 0
        || w[2] >> 13 != 0
        || w[3] >> 13 != 0
        || w[4] & 0x7000_f000 != 0
        || w[5] >> 24 != 0
        || w[6] >> 24 != 0
        || w[16] >> 6 != 0
        || (w[2] ^ w[3]) & 1 != 0;
    if odd {
        return Err("a choice that does not exist");
    }
    let unmix = |v: u32| {
        Ok::<_, &'static str>((
            nth(&FACTOR, v & 15)?,
            nth(&SUM, v >> 4 & 15)?,
            nth(&FACTOR, v >> 8 & 15)?,
        ))
    };
    let face = |v: u32| {
        Ok::<_, &'static str>(Stencil {
            test: nth(&COMPARE, v >> 1 & 7)?,
            fail: nth(&CHANGE, v >> 4 & 7)?,
            behind: nth(&CHANGE, v >> 7 & 7)?,
            pass: nth(&CHANGE, v >> 10 & 7)?,
        })
    };
    let mark = |v: u32| Marks {
        read: v as u8,
        write: (v >> 8) as u8,
        value: (v >> 16) as u8,
    };
    let state = State {
        cull: nth(&CULL, w[0] >> 1 & 3)?,
        front_against_clock: w[0] & 1 != 0,
        write: core::array::from_fn(|n| w[0] >> (4 + n) & 1 != 0),
        depth: match w[1] & 1 {
            0 => None,
            _ => Some(Depth {
                write: w[1] & 2 != 0,
                test: nth(&COMPARE, w[1] >> 2)?,
            }),
        },
        stencil: match w[2] & 1 {
            0 => None,
            _ => Some([face(w[2])?, face(w[3])?]),
        },
        blend: match w[4] >> 31 {
            0 => None,
            _ => Some(Blend {
                color: unmix(w[4] & 0xffff)?,
                alpha: unmix(w[4] >> 16 & 0x7fff)?,
            }),
        },
    };
    let n: [f32; 9] = core::array::from_fn(|n| f32::from_bits(w[7 + n]));
    if n.iter().any(|v| !v.is_finite()) || n[..2].iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err("a number that is none");
    }
    let live = Live {
        depths: [n[0], n[1]],
        offset: Offset {
            steps: n[2],
            slope: n[3],
            least: n[4],
        },
        mix: [n[5], n[6], n[7], n[8]],
        marks: [mark(w[5]), mark(w[6])],
    };
    let cover = Cover {
        mask: w[16] as u8 & 15 ^ 15,
        by_opacity: w[16] & 16 != 0,
        opaque: w[16] & 32 != 0,
    };
    Ok((state, live, nth(&TOPOLOGY, w[0] >> 8 & 7)?, cover))
}

/// An order while it is written.
pub struct Letter {
    canvas: Canvas,
    /// Each as its length and its words.
    programs: Vec<u32>,
    known: Vec<(usize, usize)>,
    draws: Vec<u32>,
    count: usize,
}

impl Letter {
    pub fn new(canvas: Canvas) -> Self {
        Self {
            canvas,
            programs: Vec::new(),
            known: Vec::new(),
            draws: Vec::new(),
            count: 0,
        }
    }
    /// How many draws it has.
    pub fn count(&self) -> usize {
        self.count
    }
    fn program(&mut self, words: &[u32]) -> Result<u32, &'static str> {
        if words.is_empty() || words.len() > wire::MOST_PROGRAM {
            return Err("a program of this length");
        }
        let same = |k: &(usize, usize)| self.programs[k.0..k.0 + k.1] == *words;
        if let Some(n) = self.known.iter().position(same) {
            return Ok(n as u32);
        }
        if self.known.len() == MOST_PROGRAMS {
            return Err(FULL);
        }
        self.programs.push(words.len() as u32);
        self.known.push((self.programs.len(), words.len()));
        self.programs.extend(words);
        Ok(self.known.len() as u32 - 1)
    }
    /// One draw more. An error that is [`FULL`]: in the next one.
    pub fn add(&mut self, w: &Work) -> Result<(), &'static str> {
        if self.count == MOST_DRAWS {
            return Err(FULL);
        }
        let before = (self.programs.len(), self.known.len(), self.draws.len());
        let done = self.write(w);
        let words = HEAD + self.programs.len() + self.draws.len();
        let done = done.and_then(|()| (words <= MOST_LETTER).then_some(()).ok_or(FULL));
        match done {
            Ok(()) => self.count += 1,
            Err(_) => {
                self.programs.truncate(before.0);
                self.known.truncate(before.1);
                self.draws.truncate(before.2);
            }
        }
        done
    }
    fn write(&mut self, w: &Work) -> Result<(), &'static str> {
        let [vertex, pixel] = [self.program(w.programs[0])?, self.program(w.programs[1])?];
        let all = w.uniforms.iter().flatten();
        let numbers: usize = all.clone().map(|u| u.len()).sum();
        if w.links.len() > wire::MOST_NUMBERS
            || w.attributes.len() > wire::MOST_ATTRIBUTES
            || w.textures.len() > MOST_TEXTURES
            || all.count() > wire::MOST_BUFFERS
            || numbers > wire::MOST_UNIFORMS
        {
            return Err("more than an order can say");
        }
        let to = &mut self.draws;
        let start = to.len();
        to.push(0);
        to.extend(pack_state(&w.state, &w.live, w.topology, &w.cover));
        to.extend(w.part.pack());
        to.extend([
            vertex,
            pixel,
            w.links.len() as u32
                | (w.attributes.len() as u32) << 8
                | (w.textures.len() as u32) << 16,
            w.stride,
            w.vertices.0 as u32,
            w.vertices.1 as u32,
            w.order.map_or(0, |at| at as u32),
            w.count,
            w.uniforms[0].len() as u32 | (w.uniforms[1].len() as u32) << 8,
        ]);
        to.extend(w.links.iter().map(|&n| n as u32));
        w.attributes
            .iter()
            .for_each(|a| to.extend(pack_attribute(a)));
        for (t, order) in &w.textures {
            to.extend(t.pack());
            let order = order.iter().rev().fold(0, |v, &n| v << 4 | u32::from(n));
            to.push(order | u32::from(t.look.depth) << 31 | u32::from(t.tiled) << 30);
        }
        to.extend(w.uniforms.iter().flatten().map(|u| u.len() as u32));
        w.uniforms
            .iter()
            .flatten()
            .for_each(|u| to.extend(u.iter().copied()));
        to[start] = (to.len() - start) as u32;
        Ok(())
    }
    /// The words, to go to the start of the memory.
    pub fn words(&self) -> impl Iterator<Item = u32> {
        let c = &self.canvas;
        let page = |at: Option<usize>| at.map_or(0, |at| at as u32 / PAGE as u32);
        let head = [
            SHARED,
            (HEAD + self.programs.len() + self.draws.len()) as u32,
            c.width | c.height << 16,
            c.pitch | u32::from(c.rgba) << 30 | u32::from(c.turned) << 31,
            c.color as u32,
            page(c.depth),
            page(c.stencil),
            self.known.len() as u32,
            self.count as u32,
            c.four.map_or(0, |order| FOUR | u32::from(order) << 4),
            0,
            0,
        ];
        let all = [&self.programs, &self.draws].into_iter().flatten().copied();
        head.into_iter().chain(all)
    }
}
/// What [`Letter::add`] says if only the order is full.
pub const FULL: &str = "a full order";

/// An order to draw nothing: only for its answer.
pub fn greeting() -> [u32; HEAD] {
    let mut all = [0; HEAD];
    (all[0], all[1]) = (SHARED, HEAD as u32);
    all
}

/// Words one after the other.
struct Rest<'a>(&'a [u32]);
impl<'a> Rest<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u32], &'static str> {
        let (own, rest) = self.0.split_at_checked(n).ok_or("cut short")?;
        self.0 = rest;
        Ok(own)
    }
    fn some<const N: usize>(&mut self) -> Result<&'a [u32; N], &'static str> {
        let (own, rest) = self.0.split_first_chunk().ok_or("cut short")?;
        self.0 = rest;
        Ok(own)
    }
}

/// `None`: a greeting. `memory`: words there are.
type Read<'a> = Option<(Canvas, Vec<Work<'a>>)>;
pub fn read(words: &[u32], memory: usize) -> Result<Read<'_>, &'static str> {
    let mut rest = Rest(words);
    let h: &[u32; HEAD] = rest.some()?;
    if h[0] != SHARED || h[1] as usize != words.len() || words.len() > MOST_LETTER {
        return Err("an order of another version");
    }
    if words == greeting() {
        return Ok(None);
    }
    let (width, height) = (h[2] & 0xffff, h[2] >> 16);
    wire::size(width, height)?;
    let page = |v: u32| (v != 0).then_some(v as usize * PAGE);
    let c = Canvas {
        width,
        height,
        color: h[4] as usize,
        pitch: h[3] & 0xffff,
        rgba: h[3] >> 30 & 1 != 0,
        depth: page(h[5]),
        stencil: page(h[6]),
        turned: h[3] >> 31 != 0,
        four: match h[9] {
            0 => None,
            v if v & 15 == FOUR && v >> 4 < tiles::ORDERS.into() => Some((v >> 4) as u8),
            _ => return Err("this many samples"),
        },
    };
    if h[3] & 0x3fff_0000 != 0 || !(width..=2 * MOST_SIDE).contains(&c.pitch) {
        return Err("a picture of this size");
    }
    // Where nothing else may be, whole pages: the card reads and writes
    // whole tiles.
    let mut own: Vec<(usize, usize)> = Vec::with_capacity(3);
    let tiled = |(pitch, lines): (u32, u32)| (pitch * lines) as usize / 4;
    let color = match c.four {
        None => c.pitch as usize * (height as usize - 1) + width as usize,
        Some(_) => {
            let own = tiles::depths(width, height);
            if !c.color.is_multiple_of(PAGE) || c.pitch * 4 != own.0 {
                return Err("a picture of this size");
            }
            tiled(own) * 4
        }
    };
    let deep = c.depth.map(|at| (at, tiled(c.depths())));
    let marks = c.stencil.map(|at| (at, tiled(c.stencils())));
    for (at, words) in [Some((c.color, color)), deep, marks].into_iter().flatten() {
        let end = at.checked_add(words).filter(|end| *end <= memory);
        let end = end.ok_or("a picture outside its memory")?;
        if at < REPLY || own.iter().any(|o| at < o.1 && o.0 < end) {
            return Err("two pictures in one place");
        }
        own.push((at, end));
    }
    let (programs, draws) = (h[7] as usize, h[8] as usize);
    if programs > MOST_PROGRAMS || draws > MOST_DRAWS || h[10..] != [0; 2] {
        return Err("an order that does not add up");
    }
    let mut known = Vec::with_capacity(programs);
    for _ in 0..programs {
        let [n] = *rest.some()?;
        if n == 0 || n as usize > wire::MOST_PROGRAM {
            return Err("a program of this length");
        }
        known.push(rest.take(n as usize)?);
    }
    let mut all = Vec::with_capacity(draws);
    for _ in 0..draws {
        let n = *rest.0.first().ok_or("cut short")?;
        let mut one = Rest(rest.take(n as usize)?);
        one.take(1)?;
        let w = one_draw(&mut one, &c, &own, &known, memory)?;
        if !one.0.is_empty() {
            return Err("an order that does not add up");
        }
        all.push(w);
    }
    match rest.0.is_empty() {
        true => Ok(Some((c, all))),
        false => Err("an order that does not add up"),
    }
}

fn one_draw<'a>(
    rest: &mut Rest<'a>,
    c: &Canvas,
    own: &[(usize, usize)],
    known: &[&'a [u32]],
    memory: usize,
) -> Result<Work<'a>, &'static str> {
    let (state, live, topology, cover) = unpack_state(rest.some()?)?;
    if c.four.is_none() && cover != Cover::default() {
        return Err("samples that are not there");
    }
    let part = Part::unpack(*rest.some()?);
    let fits = match topology {
        // They may reach past the view.
        Topology::Points => part.reaches(c.width, c.height),
        _ => part.fits(c.width, c.height),
    };
    if !fits {
        return Err("a view of this size");
    }
    if state.depth.is_some() && c.depth.is_none() || state.stencil.is_some() && c.stencil.is_none()
    {
        return Err("depths that are not there");
    }
    let [
        vertex,
        pixel,
        counts,
        stride,
        vertices,
        words,
        order,
        count,
        buffers,
    ] = *rest.some()?;
    let program = |n: u32| known.get(n as usize).copied().ok_or("no such program");
    let [links, attributes, textures, more] = counts.to_le_bytes().map(usize::from);
    let [pixels, corners, a, b] = buffers.to_le_bytes().map(usize::from);
    if links > wire::MOST_NUMBERS
        || attributes > wire::MOST_ATTRIBUTES
        || textures > MOST_TEXTURES
        || pixels + corners > wire::MOST_BUFFERS
        || [more, a, b] != [0; 3]
        || stride % 4 != 0
        || !(4..=wire::MOST_STRIDE).contains(&stride)
        || count == 0
        || count > MOST_COUNT
        || topology.whole(count) != count
    {
        return Err("vertices like these");
    }
    let inside = |at: u32, words: u32| {
        let end = at as usize + words as usize;
        at as usize >= REPLY && words != 0 && end <= memory
    };
    if !inside(vertices, words) || order != 0 && !inside(order, count) {
        return Err("vertices outside their memory");
    }
    if order == 0 && u64::from(count) * u64::from(stride) > u64::from(words) * 4 {
        return Err("a vertex that is not there");
    }
    let links = rest.take(links)?.iter().map(|&n| n as usize).collect();
    let attributes = rest.take(attributes * 2)?.as_chunks().0.iter();
    let attributes: Result<Vec<_>, _> = attributes.map(|a| unpack_attribute(*a, stride)).collect();
    let mut looks = Vec::with_capacity(textures);
    for t in rest.take(textures * 5)?.as_chunks::<5>().0 {
        let [a, b, look, more, order] = *t;
        let mut t = Stored::unpack([a, b, look, more])?;
        t.look.depth = order >> 31 != 0;
        let from: [u8; 4] = core::array::from_fn(|n| (order >> (n * 4) & 15) as u8);
        t.tiled = order >> 30 & 1 != 0;
        if order >> 16 & 0x3fff != 0 || from.iter().any(|n| *n > 5) {
            return Err("a choice that does not exist");
        }
        if (t.look.depth || t.tiled) && !t.plain() {
            return Err("levels of depths");
        }
        let words = match t.look.depth || t.tiled {
            true => {
                let (pitch, lines) = tiles::depths(t.width, t.height);
                (pitch * lines) as usize / 4
            }
            false => t.words(),
        };
        let end = t.at.checked_add(words).filter(|end| *end <= memory);
        let end = end.ok_or("a texture outside its memory")?;
        // The card would read what it is writing.
        if t.at == 0 || own.iter().any(|o| t.at < o.1 && o.0 < end) {
            return Err("a texture in the picture");
        }
        looks.push((t, from));
    }
    let sizes = rest.take(pixels + corners)?;
    let numbers: u64 = sizes.iter().map(|&n| u64::from(n)).sum();
    if numbers > wire::MOST_UNIFORMS as u64 {
        return Err("this many uniform numbers");
    }
    let mut uniforms = [Vec::with_capacity(pixels), Vec::with_capacity(corners)];
    for (n, &words) in sizes.iter().enumerate() {
        uniforms[usize::from(n >= pixels)].push(rest.take(words as usize)?);
    }
    Ok(Work {
        state,
        live,
        topology,
        cover,
        part,
        programs: [program(vertex)?, program(pixel)?],
        links,
        stride,
        attributes: attributes?,
        vertices: (vertices as usize, words as usize),
        order: (order != 0).then_some(order as usize),
        count,
        textures: looks,
        uniforms,
    })
}

/// What the driver says to an order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub done: usize,
    pub turned: bool,
    /// It draws with four samples too, whose depths lie in this order.
    pub four: Option<u8>,
    pub most_pixels: u32,
    /// Why the next draw is not done; nothing if all are.
    pub why: alloc::string::String,
}
pub fn reply(
    done: usize,
    turned: bool,
    four: Option<u8>,
    most_pixels: u32,
    why: &str,
) -> [u32; REPLY] {
    let mut all = [0; REPLY];
    (all[0], all[1]) = (ANSWER, done as u32);
    let four = four.map_or(0, |order| 2 | u32::from(order) << 2);
    (all[2], all[3]) = (u32::from(turned) | four, most_pixels);
    for (n, b) in why.bytes().take((REPLY - 4) * 4).enumerate() {
        all[4 + n / 4] |= u32::from(b) << (n % 4 * 8);
    }
    all
}
pub fn hear(words: &[u32; REPLY]) -> Option<Reply> {
    let bytes = words[4..].iter().flat_map(|w| w.to_le_bytes());
    (words[0] == ANSWER).then(|| Reply {
        done: words[1] as usize,
        turned: words[2] & 1 != 0,
        four: (words[2] & 2 != 0).then_some((words[2] >> 2 & 3) as u8),
        most_pixels: words[3],
        why: bytes.take_while(|b| *b != 0).map(char::from).collect(),
    })
}

/// Draws with the driver, each draw an order of its own, on pictures that
/// come and go: for tests of all this.
pub struct Near<'a> {
    pub memory: &'a mut [u32],
    /// Has the driver carry out the order in the memory, of so many words.
    #[allow(clippy::type_complexity)] // said once, here
    pub run: Box<dyn FnMut(&mut [u32], usize) -> Result<(), &'static str> + 'a>,
    pub rgba: bool,
    pub turned: bool,
    /// Textures of one level lie in tiles, as the colors of four samples do.
    pub tiled: bool,
    pub why: alloc::string::String,
}
/// Red and blue change places.
fn other(v: u32) -> u32 {
    v & 0xff00_ff00 | v >> 16 & 255 | (v & 255) << 16
}
impl Renderer for Near<'_> {
    fn name(&self) -> &str {
        "a driver"
    }
    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
        self.draw_with(p, d, to, None)
    }
}
impl Near<'_> {
    /// As [`four`](super::four), if it is told in which order depths lie.
    pub fn draw_with(
        &mut self,
        p: &Pipeline,
        d: &Draw,
        to: &mut Target,
        four: Option<(u8, Cover)>,
    ) -> Result<Drawn, &'static str> {
        let (w, h) = (to.width, to.height);
        let Some(part) = wire::reach(d, w, h) else {
            return Ok(Drawn::default());
        };
        let turned = self.turned;
        let cover = four.map_or_else(Cover::default, |f| f.1);
        // First the order, then everything else page by page.
        let mut next = 16 * PAGE;
        let total = self.memory.len();
        let mut room = |words: usize| {
            let at = next;
            next = (at + words).next_multiple_of(PAGE);
            (next <= total).then_some(at).ok_or("no room")
        };
        let mut canvas = Canvas {
            width: w,
            height: h,
            color: 0,
            pitch: 0,
            rgba: self.rgba,
            depth: None,
            stencil: None,
            turned,
            four: four.map(|f| f.0),
        };
        match four {
            Some(_) => {
                let (pitch, lines) = tiles::depths(w, h);
                canvas.pitch = pitch / 4;
                canvas.color = room((pitch * lines) as usize)?;
            }
            // Off the start of a page, and lines apart.
            None => {
                canvas.pitch = w + 12;
                canvas.color = room((canvas.pitch * h) as usize + 4)? + 4;
            }
        }
        let bytes = |(pitch, lines): (u32, u32)| (pitch * lines) as usize / 4;
        if to.depth.is_some() {
            canvas.depth = Some(room(bytes(canvas.depths()))?);
        }
        if to.stencil.is_some() {
            canvas.stencil = Some(room(bytes(canvas.stencils()))?);
        }
        self.put(&canvas, to);
        let vertices = words(d.vertices);
        let first = match d.indices {
            Indices::None { first } => first as usize * p.stride as usize / 4,
            _ => 0,
        };
        let vertices = vertices.get(first..).ok_or("a vertex outside its buffer")?;
        let from = room(vertices.len())?;
        self.memory[from..from + vertices.len()].copy_from_slice(vertices);
        let list: Option<Vec<u32>> = match d.indices {
            Indices::None { .. } => None,
            Indices::U16(all) => Some(all.iter().map(|&n| n.into()).collect()),
            Indices::U32(all) => Some(all.to_vec()),
        };
        let mut order = None;
        if let Some(list) = &list {
            let at = room(list.len())?;
            self.memory[at..at + list.len()].copy_from_slice(list);
            order = Some(at);
        }
        let mut textures = Vec::new();
        for binding in &p.pixel.textures {
            let t = d.textures.iter().find(|t| t.0 == *binding);
            let t = t.ok_or("a texture that was not given")?.1;
            let (pitch, lines) = tiles::depths(t.width, t.height);
            let tiled = self.tiled && t.levels == 1 && !t.cube && !t.look.depth;
            let words = match t.look.depth || tiled {
                true => (pitch * lines) as usize / 4,
                false => Stored::new(&t, 0).words(),
            };
            let stored = Stored {
                tiled,
                ..Stored::new(&t, room(words)?)
            };
            for y in 0..t.layout().lines() {
                for x in 0..t.layout().wide() {
                    let at = match t.look.depth || tiled {
                        true => tiles::depth_at(x, y, pitch, turned),
                        false => (y * stored.pitch() + x) as usize,
                    };
                    self.memory[stored.at + at] = t.texels[(y * t.pitch + x) as usize];
                }
            }
            textures.push((stored, [0, 1, 2, 3]));
        }
        let given = [&p.pixel, &p.vertex].map(|p| -> Vec<Vec<u32>> {
            let one = |b: &u32| {
                d.uniforms
                    .iter()
                    .find(|u| u.0 == *b)
                    .map_or(&[][..], |u| u.1)
            };
            p.buffers.iter().map(|b| words(one(b))).collect()
        });
        let mut letter = Letter::new(canvas);
        letter.add(&Work {
            state: p.state,
            live: d.live,
            topology: d.topology,
            cover,
            part,
            programs: [&p.vertex_words, &p.pixel_words],
            links: p.links.clone(),
            stride: p.stride,
            attributes: p.attributes.clone(),
            vertices: (from, vertices.len()),
            order,
            count: d.count,
            textures,
            uniforms: given
                .each_ref()
                .map(|all| all.iter().map(|u| &u[..]).collect()),
        })?;
        let words: Vec<u32> = letter.words().collect();
        self.memory[..words.len()].copy_from_slice(&words);
        (self.run)(self.memory, words.len())?;
        let heard = self.memory.first_chunk().and_then(hear);
        let heard = heard.ok_or("no answer")?;
        self.why = heard.why;
        if heard.done != 1 {
            return Err("a draw that was refused");
        }
        lines_of(self.memory, &canvas, to);
        Ok(Drawn::default())
    }
    fn put(&mut self, c: &Canvas, from: &Target) {
        into_place(self.memory, c, from);
    }
}

/// Pixels of a canvas' samples, one sample after the other: across, down,
/// which sample, and which number that is, line by line.
fn places(c: &Canvas) -> impl Iterator<Item = ((u32, u32, u32), usize)> {
    let (w, h, samples) = (c.width, c.height, c.samples());
    let all = (0..samples).flat_map(move |s| (0..h).map(move |y| (s, y)));
    all.flat_map(move |(s, y)| (0..w).map(move |x| (x, y, s)))
        .zip(0..)
}
/// Out of the memory, into pictures that have a line after the other and a
/// sample after the other.
pub fn lines_of(memory: &[u32], c: &Canvas, to: &mut Target) {
    let swap = |v| if c.rgba { other(v) } else { v };
    let (pitch, lines) = (to.pitch as usize, c.height);
    for ((x, y, s), n) in places(c) {
        let line = (s * lines + y) as usize;
        to.color[line * pitch + x as usize] = swap(memory[c.color_at(x, y, s)]);
        if let (Some(at), Some(all)) = (c.depth, &mut to.depth) {
            all[n] = f32::from_bits(memory[at + c.depth_at(x, y, s)]);
        }
        if let (Some(at), Some(all)) = (c.stencil, &mut to.stencil) {
            let byte = c.stencil_at(x, y, s);
            all[n] = (memory[at + byte / 4] >> (byte % 4 * 8)) as u8;
        }
    }
}
/// And back.
pub fn into_place(memory: &mut [u32], c: &Canvas, from: &Target) {
    let swap = |v| if c.rgba { other(v) } else { v };
    let (pitch, lines) = (from.pitch as usize, c.height);
    for ((x, y, s), n) in places(c) {
        let line = (s * lines + y) as usize;
        memory[c.color_at(x, y, s)] = swap(from.color[line * pitch + x as usize]);
        if let (Some(at), Some(all)) = (c.depth, &from.depth) {
            memory[at + c.depth_at(x, y, s)] = all[n].to_bits();
        }
        if let (Some(at), Some(all)) = (c.stencil, &from.stencil) {
            let byte = c.stencil_at(x, y, s);
            let (word, shift) = (&mut memory[at + byte / 4], byte % 4 * 8);
            *word = *word & !(255 << shift) | u32::from(all[n]) << shift;
        }
    }
}

/// A driver without a card: carries out what is in the first `words` of
/// `memory` with the [`Reference`]. For the tests, and for the driver of
/// QEMU's card.
pub struct StandIn {
    known: Vec<(Vec<u32>, Stage, Program)>,
    turned: bool,
    /// It does no more draws of an order than this.
    pub most: usize,
    /// Nor one with more corners than this.
    pub longest: u32,
    /// Asked after each draw: the rest of the order is for another time.
    pub late: Option<Box<dyn FnMut() -> bool + Send>>,
    /// What it says of four samples.
    pub four: Option<u8>,
}
impl Default for StandIn {
    fn default() -> Self {
        Self::new(false)
    }
}
impl StandIn {
    const MOST_PIXELS: u32 = wire::MOST_PIXELS as u32;

    pub fn new(turned: bool) -> Self {
        Self {
            known: Vec::new(),
            turned,
            most: usize::MAX,
            longest: u32::MAX,
            late: None,
            four: Some(0),
        }
    }

    pub fn run(&mut self, memory: &mut [u32], words: usize) -> Reply {
        let mut done = 0;
        let why = match memory.get(..words).map(<[u32]>::to_vec) {
            None => Err("an order this long"),
            Some(order) => read(&order, memory.len()).and_then(|r| match r {
                None => Ok(()),
                Some((canvas, all)) => self.draws(memory, &canvas, &all, &mut done),
            }),
        };
        let answer = reply(
            done,
            self.turned,
            self.four,
            Self::MOST_PIXELS,
            why.err().unwrap_or(""),
        );
        memory[..REPLY].copy_from_slice(&answer);
        hear(&answer).unwrap_or_default()
    }

    fn program(&mut self, words: &[u32], stage: Stage) -> Result<Program, &'static str> {
        if let Some(k) = self.known.iter().find(|k| k.1 == stage && k.0 == words) {
            return Ok(k.2.clone());
        }
        let p = Program::new(words, stage)?;
        if self.known.len() == 64 {
            self.known.remove(0);
        }
        self.known.push((words.to_vec(), stage, p.clone()));
        Ok(p)
    }

    fn draws(
        &mut self,
        memory: &mut [u32],
        c: &Canvas,
        all: &[Work],
        done: &mut usize,
    ) -> Result<(), &'static str> {
        if c.turned != self.turned || c.four.is_some() && c.four != self.four {
            return Err("depths that lie another way");
        }
        let each = (c.width * c.height * c.samples()) as usize;
        let mut color = alloc::vec![0; each];
        let mut depth = c.depth.map(|_| alloc::vec![0.0; each]);
        let mut stencil = c.stencil.map(|_| alloc::vec![0; each]);
        let mut to = Target {
            width: c.width,
            height: c.height,
            pitch: c.width,
            color: &mut color,
            depth: depth.as_deref_mut(),
            stencil: stencil.as_deref_mut(),
        };
        lines_of(memory, c, &mut to);
        let mut why = Ok(());
        for one in all.iter().take(self.most) {
            why = self.one(memory, one, &mut to, c.four.is_some());
            if why.is_err() {
                break;
            }
            *done += 1;
            if self.late.as_mut().is_some_and(|late| late()) {
                break;
            }
        }
        into_place(memory, c, &to);
        why
    }

    fn one(
        &mut self,
        memory: &[u32],
        w: &Work,
        to: &mut Target,
        several: bool,
    ) -> Result<(), &'static str> {
        if w.count > self.longest {
            return Err("this many corners");
        }
        let orders: Vec<[u8; 4]> = w.textures.iter().map(|t| t.1).collect();
        let vertex = self.program(w.programs[0], Stage::Vertex)?;
        let pixel = self.program(w.programs[1], Stage::Fragment)?;
        let pixel = pixel.swizzled(&orders);
        if pixel.inputs.len() != w.links.len()
            || w.links.iter().any(|n| *n >= vertex.outputs.len())
            || pixel.textures.len() != w.textures.len()
            || pixel.buffers.len() != w.uniforms[0].len()
            || vertex.buffers.len() != w.uniforms[1].len()
        {
            return Err("other numbers than the programs take");
        }
        let bytes = |all: &[u32]| {
            all.iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        let mut uniforms: Vec<(u32, Vec<u8>)> = Vec::new();
        for (p, given) in [&pixel, &vertex].into_iter().zip(&w.uniforms) {
            for (binding, words) in p.buffers.iter().zip(given) {
                if !uniforms.iter().any(|u| u.0 == *binding) {
                    uniforms.push((*binding, bytes(words)));
                }
            }
        }
        let uniforms: Vec<(u32, &[u8])> = uniforms.iter().map(|u| (u.0, &u.1[..])).collect();
        // Depths lie in tiles; here they are wanted line by line.
        let texels: Vec<Vec<u32>> = w
            .textures
            .iter()
            .map(|(t, _)| {
                if !t.look.depth && !t.tiled {
                    return Vec::new();
                }
                let pitch = tiles::depths(t.width, t.height).0;
                let all = (0..t.height).flat_map(|y| (0..t.width).map(move |x| (x, y)));
                all.map(|(x, y)| memory[t.at + tiles::depth_at(x, y, pitch, self.turned)])
                    .collect()
            })
            .collect();
        let textures = w.textures.iter().zip(&texels).zip(&pixel.textures);
        let textures: Vec<(u32, Texture)> = textures
            .map(|(((t, _), own), binding)| {
                let (pitch, texels) = match t.look.depth || t.tiled {
                    true => (t.width, &own[..]),
                    false => (t.pitch(), &memory[t.at..t.at + t.words()]),
                };
                let texture = Texture {
                    width: t.width,
                    height: t.height,
                    pitch,
                    texels,
                    look: t.look,
                    levels: t.levels,
                    cube: t.cube,
                };
                (*binding, texture)
            })
            .collect();
        let vertices = bytes(&memory[w.vertices.0..][..w.vertices.1]);
        let order = w.order.map(|at| &memory[at..at + w.count as usize]);
        let ([a, b], [c, d]) = (w.part.columns, w.part.lines);
        let pipeline = Pipeline {
            vertex,
            pixel,
            vertex_words: Vec::new(),
            pixel_words: Vec::new(),
            stride: w.stride,
            attributes: w.attributes.clone(),
            state: w.state,
            links: w.links.clone(),
        };
        let draw = Draw {
            topology: w.topology,
            vertices: &vertices,
            indices: order.map_or(Indices::None { first: 0 }, Indices::U32),
            count: w.count,
            uniforms: &uniforms,
            textures: &textures,
            viewport: w.part.view,
            scissor: Some((a as i32, c as i32, b - a + 1, d - c + 1)),
            live: w.live,
        };
        match several {
            true => four(&pipeline, &draw, to, w.cover),
            false => Reference.draw(&pipeline, &draw, to),
        }
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    struct Luck(u32);
    impl Luck {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as usize % n
        }
        fn one<T: Copy>(&mut self, all: &[T]) -> T {
            all[self.below(all.len())]
        }
    }
    fn any_state(l: &mut Luck) -> (State, Live, Topology) {
        let mix = |l: &mut Luck| (l.one(&FACTOR), l.one(&SUM), l.one(&FACTOR));
        let face = |l: &mut Luck| Stencil {
            test: l.one(&COMPARE),
            fail: l.one(&CHANGE),
            behind: l.one(&CHANGE),
            pass: l.one(&CHANGE),
        };
        let mark = |l: &mut Luck| Marks {
            read: l.below(256) as u8,
            write: l.below(256) as u8,
            value: l.below(256) as u8,
        };
        let yes = |l: &mut Luck| l.below(2) == 1;
        let blend = Blend {
            color: mix(l),
            alpha: mix(l),
        };
        let depth = Depth {
            test: l.one(&COMPARE),
            write: yes(l),
        };
        let both = [face(l), face(l)];
        let state = State {
            cull: l.one(&CULL),
            front_against_clock: yes(l),
            write: [yes(l), yes(l), yes(l), yes(l)],
            depth: yes(l).then_some(depth),
            stencil: yes(l).then_some(both),
            blend: yes(l).then_some(blend),
        };
        let part = |l: &mut Luck| l.below(1001) as f32 / 1000.0;
        let live = Live {
            depths: [part(l), part(l)],
            offset: Offset {
                steps: part(l) - 0.5,
                slope: part(l),
                least: part(l),
            },
            mix: [part(l), part(l), part(l), part(l)],
            marks: [mark(l), mark(l)],
        };
        (state, live, l.one(&TOPOLOGY))
    }
    fn canvas() -> Canvas {
        Canvas {
            width: 100,
            height: 60,
            color: 5 * PAGE + 3,
            pitch: 112,
            rgba: true,
            depth: Some(20 * PAGE),
            stencil: Some(40 * PAGE),
            turned: true,
            four: None,
        }
    }
    /// The same with four samples a pixel.
    fn canvas_of_four(order: u8) -> Canvas {
        Canvas {
            color: 2 * PAGE,
            pitch: 128,
            depth: Some(34 * PAGE),
            stencil: Some(62 * PAGE),
            four: Some(order),
            ..canvas()
        }
    }

    #[test]
    fn an_order_is_read_as_it_was_written() {
        let mut l = Luck(5);
        let programs = [vec![1u32, 2, 3], vec![4, 5], vec![6; 90]];
        let numbers: Vec<u32> = (0..300).collect();
        for round in 0..300 {
            let own = match round % 2 {
                0 => canvas(),
                _ => canvas_of_four(l.below(4) as u8),
            };
            let mut letter = Letter::new(own);
            let mut all = Vec::new();
            for _ in 0..1 + l.below(5) {
                let (state, live, topology) = any_state(&mut l);
                let count = topology.whole(3 + l.below(60) as u32);
                let look = Look {
                    depth: round % 3 == 0,
                    ..Look::default()
                };
                let texture = Stored {
                    width: 30,
                    height: 20,
                    look,
                    at: 70 * PAGE,
                    levels: 1,
                    cube: false,
                    tiled: round % 5 == 0,
                };
                let cover = Cover {
                    mask: l.below(16) as u8,
                    by_opacity: l.below(2) == 1,
                    opaque: l.below(2) == 1,
                };
                let cover = own.four.map_or(Cover::default(), |_| cover);
                all.push(Work {
                    state,
                    live,
                    topology,
                    cover,
                    part: Part {
                        view: (3, 4, 50, 40),
                        columns: [3, 52],
                        lines: [4, 43],
                    },
                    programs: [&programs[l.below(3)], &programs[l.below(3)]],
                    links: (0..l.below(9)).collect(),
                    stride: 32,
                    attributes: vec![
                        Attribute {
                            location: 2,
                            offset: 16,
                            format: Format::Float(4),
                        };
                        l.below(3)
                    ],
                    vertices: (80 * PAGE + 7, 8 * 64),
                    order: (l.below(2) == 1).then_some(85 * PAGE + 1),
                    count,
                    textures: vec![(texture, [2, 4, 0, 5]); l.below(4)],
                    uniforms: [
                        vec![&numbers[..l.below(300)]; l.below(4)],
                        vec![&numbers[..l.below(300)]; l.below(4)],
                    ],
                });
                letter.add(all.last().unwrap()).unwrap();
            }
            let words: Vec<u32> = letter.words().collect();
            let (c, got) = read(&words, 100 * PAGE).unwrap().unwrap();
            assert_eq!((c, letter.count()), (own, all.len()));
            assert_eq!(std::format!("{got:?}"), std::format!("{all:?}"));
            // Cut short, or with a word changed: refused or read, no more.
            assert!(read(&words[..words.len() - 1], 100 * PAGE).is_err());
            for _ in 0..200 {
                let mut odd = words.clone();
                let at = l.below(words.len());
                odd[at] = match l.below(3) {
                    0 => odd[at] ^ 1 << l.below(32),
                    1 => u32::MAX,
                    _ => l.below(1 << 24) as u32,
                };
                let Ok(Some((c, all))) = read(&odd, 100 * PAGE) else {
                    continue;
                };
                let last = [c.width - 1, c.height - 1, c.samples() - 1];
                assert!(c.color_at(last[0], last[1], last[2]) < 100 * PAGE);
                if let Some(at) = c.depth {
                    assert!(at + c.depth_at(last[0], last[1], last[2]) < 100 * PAGE);
                }
                if let Some(at) = c.stencil {
                    let byte = c.stencil_at(last[0], last[1], last[2]);
                    assert!(at + byte / 4 < 100 * PAGE);
                }
                let plain = c.four.is_some() || all.iter().all(|w| w.cover == Cover::default());
                assert!(plain);
                for w in all {
                    assert!(w.vertices.0 + w.vertices.1 <= 100 * PAGE);
                    let end = w.order.map_or(0, |at| at + w.count as usize);
                    assert!(end <= 100 * PAGE);
                }
            }
        }
    }

    #[test]
    fn an_answer_is_heard_as_it_was_said() {
        for four in [None, Some(0), Some(3)] {
            let r = hear(&reply(7, false, four, 1, "")).unwrap();
            assert_eq!((r.turned, r.four), (false, four));
        }
        let r = hear(&reply(7, true, Some(2), 1 << 21, "a reason")).unwrap();
        let want = Reply {
            done: 7,
            turned: true,
            four: Some(2),
            most_pixels: 1 << 21,
            why: "a reason".into(),
        };
        assert_eq!(r, want);
        assert_eq!(hear(&[0; REPLY]), None);
        let long = reply(1, false, None, 1, &"a".repeat(200));
        assert_eq!(hear(&long).unwrap().why.len(), 48);
        assert!(matches!(read(&greeting(), 5000), Ok(None)));
    }
}
