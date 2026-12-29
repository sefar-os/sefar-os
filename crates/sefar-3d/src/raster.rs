// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The reference: triangles, lines and points into pixels, on the processor.
//!
//! The rules are those Vulkan and WebGL share: corners snapped to 1/256 of
//! a pixel, a pixel is inside when its middle is, and one on the edge
//! between two triangles belongs to exactly one of them (the top-left
//! rule). Numbers between corners follow perspective.
//!
//! A line is one pixel wide: along the way it goes further one pixel for
//! each step, the one it comes nearest to. The pixel it ends in is left to
//! the next line, unless this one leaves it again (Vulkan's Bresenham
//! lines, the diamond rule). A point is a square.
use super::{
    Area, Blend, Change, Compare, Cull, Draw, Drawn, Factor, Format, Indices, Live, MOST_POINT,
    Pipeline, Renderer, Sum, Target, Topology,
    lanes::{self, Lanes, N, splat},
    run::Machine,
    shader::{End, Special},
};
use alloc::{vec, vec::Vec};

const LARGEST: u32 = 8192;
const MOST_VERTICES: u32 = 1 << 24;

pub struct Reference;

/// A corner: place, then the vertex program's outputs in their order. A
/// point has its size last.
pub(crate) type Corner = Vec<f32>;

impl Renderer for Reference {
    fn name(&self) -> &str {
        "CPU reference"
    }

    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
        paint(p, d, to, None)
    }
}

/// Where in a pixel its four samples are, in 1/16 from the left and from
/// above: Vulkan's standard places.
pub const FOUR: [[u8; 2]; 4] = [[6, 2], [14, 6], [2, 10], [10, 14]];

/// Which of the four samples a draw may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cover {
    /// Bit by bit.
    pub mask: u8,
    /// Of those the more the more opaque a pixel is.
    pub by_opacity: bool,
    /// What is written is wholly opaque, whatever the program says.
    pub opaque: bool,
}
impl Default for Cover {
    fn default() -> Self {
        Self {
            mask: 15,
            by_opacity: false,
            opaque: false,
        }
    }
}

/// The same with four samples a pixel: covered, compared and kept each for
/// itself, and a color for all of them together. `to` has four pictures one
/// after the other, of colors as of depths and stencils, each `height` lines.
pub fn four(p: &Pipeline, d: &Draw, to: &mut Target, c: Cover) -> Result<Drawn, &'static str> {
    paint(p, d, to, Some(c))
}

fn paint(
    p: &Pipeline,
    d: &Draw,
    to: &mut Target,
    cover: Option<Cover>,
) -> Result<Drawn, &'static str> {
    let (w, h) = (to.width, to.height);
    let before = if cover.is_some() { 3 } else { 0 };
    let lines = u64::from(h) * before + u64::from(h.saturating_sub(1));
    let last = lines * u64::from(to.pitch) + u64::from(w);
    let each = u64::from(w) * u64::from(h) * (before + 1);
    if !(1..=LARGEST).contains(&w)
        || !(1..=LARGEST).contains(&h)
        || to.pitch < w
        || last > to.color.len() as u64
        || (to.depth.as_ref()).is_some_and(|z| (z.len() as u64) < each)
        || (to.stencil.as_ref()).is_some_and(|s| (s.len() as u64) < each)
    {
        return Err("a picture of this size");
    }
    let (x, y, vw, vh) = d.viewport;
    let far = LARGEST as i32;
    if !(-far..=far).contains(&x) || !(-far..=far).contains(&y) || vw.max(vh) > LARGEST {
        return Err("a viewport out of range");
    }
    if d.live.depths.iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err("depths out of range");
    }
    let shape = Shape::new(p, d)?;
    // What a texture's level would be is not worked out where there
    // is only one.
    let pixel = p.pixel.with_levels(p.pixel.small_ones(d.textures));
    let mut drawn = Drawn::default();
    let mut painter = Painter {
        p,
        view: d.viewport,
        limits: match d.topology {
            // A point near the view's end reaches over it.
            Topology::Points => limits(
                &Draw {
                    viewport: (0, 0, w, h),
                    ..*d
                },
                w,
                h,
            ),
            _ => limits(d, w, h),
        },
        squares: pixel.asks_neighbours(),
        machine: Machine::new(&pixel, d.uniforms, d.textures),
        live: &d.live,
        plain: d.live.depths == [0.0, 1.0],
        kills: (pixel.blocks.iter()).any(|b| b.end == End::Kill),
        spots: match cover {
            Some(_) => &SPOTS,
            None => &MIDDLE,
        },
        cover: cover.unwrap_or_default(),
        to,
    };
    for n in 0..shape.pieces() {
        let mut count = |pixels: Option<u64>| {
            drawn.triangles += u32::from(pixels.is_some());
            drawn.pixels += pixels.unwrap_or(0);
        };
        match d.topology.corners() {
            1 => count(painter.point(shape.piece::<1>(n)?[0])?),
            2 => {
                let [a, b] = shape.piece(n)?;
                if let Some(part) = shorten([a, b]) {
                    count(painter.line(&part, a)?);
                }
            }
            _ => {
                let [a, b, c] = shape.piece(n)?;
                for part in clip([a, b, c]) {
                    count(painter.triangle(&part, a)?);
                }
            }
        }
    }
    Ok(drawn)
}

/// The corners of a draw, worked out.
struct Shape {
    topology: Topology,
    list: Vec<u32>,
    known: Vec<u32>,
    corners: Vec<Corner>,
}

impl Shape {
    fn new(p: &Pipeline, d: &Draw) -> Result<Self, &'static str> {
        if d.count > MOST_VERTICES {
            return Err("too many vertices at once");
        }
        if !d.textures.iter().all(|t| t.1.fits()) {
            return Err("a texture outside its memory");
        }
        let list = indices(d)?;
        let (known, corners) = vertices(p, d, &list)?;
        Ok(Self {
            topology: d.topology,
            list,
            known,
            corners,
        })
    }
    fn pieces(&self) -> usize {
        pieces(self.topology, self.list.len())
    }
    /// The `K` corners of one.
    fn piece<const K: usize>(&self, n: usize) -> Result<[&Corner; K], &'static str> {
        let unknown = "a vertex that was not worked out";
        let mut all = [self.corners.first().ok_or(unknown)?; K];
        for (to, at) in all.iter_mut().zip(piece(self.topology, n)) {
            let known = self.known.binary_search(&self.list[at]);
            let corner = known.ok().and_then(|at| self.corners.get(at));
            *to = corner.ok_or(unknown)?;
        }
        Ok(all)
    }
}

/// How many points, lines or triangles so many vertices make.
fn pieces(t: Topology, count: usize) -> usize {
    match t {
        Topology::Triangles => count / 3,
        Topology::Points => count,
        Topology::Lines => count / 2,
        Topology::LineStrip => count.saturating_sub(1),
        Topology::Strip | Topology::Fan => count.saturating_sub(2),
    }
}
/// Which of the list make piece `n`: the first [`Topology::corners`].
fn piece(t: Topology, n: usize) -> [usize; 3] {
    match t {
        Topology::Triangles => [n * 3, n * 3 + 1, n * 3 + 2],
        // Every other one is turned, so that all face one way.
        Topology::Strip => [n, n + 1 + n % 2, n + 2 - n % 2],
        Topology::Fan => [n + 1, n + 2, 0],
        Topology::Points => [n; 3],
        Topology::Lines => [n * 2, n * 2 + 1, 0],
        Topology::LineStrip => [n, n + 1, 0],
    }
}

impl Topology {
    /// The same without neighbours: points, lines or triangles each with
    /// corners of their own, and which of `count` vertices those are.
    pub fn alone(self, count: usize) -> (Self, Vec<u32>) {
        let each = self.corners();
        let all = (0..pieces(self, count)).flat_map(|n| piece(self, n).into_iter().take(each));
        let all = all.map(|n| n as u32).collect();
        match each {
            1 => (Topology::Points, all),
            2 => (Topology::Lines, all),
            _ => (Topology::Triangles, all),
        }
    }
}

/// The vertices of a draw as they are, for a card that runs the vertex
/// program: the words of those from the first to the last in use, whole
/// ones, and those of each triangle, line or point, counted from that first.
pub struct Raw {
    pub vertices: Vec<u32>,
    pub order: Vec<u32>,
}

pub fn raw_corners(p: &Pipeline, d: &Draw) -> Result<Raw, &'static str> {
    if d.count > MOST_VERTICES {
        return Err("too many vertices at once");
    }
    if !d.textures.iter().all(|t| t.1.fits()) {
        return Err("a texture outside its memory");
    }
    if p.stride == 0 || p.stride % 4 != 0 {
        return Err("vertices between two words");
    }
    let list = indices(d)?;
    let (Some(&first), Some(&last)) = (list.iter().min(), list.iter().max()) else {
        return Err("no vertices");
    };
    let at = |n: u32| usize::try_from(u64::from(n) * u64::from(p.stride)).ok();
    let own = at(first).and_then(|from| d.vertices.get(from..));
    let own = own.ok_or("a vertex outside its buffer")?;
    // The last one may lack what no attribute reads; as an attribute ends
    // within its vertex, that is all that may be missing.
    let used = |a: &&super::Attribute| {
        let mut inputs = p.vertex.inputs.iter();
        inputs.any(|i| i.location == a.location)
    };
    let end = |a: &super::Attribute| match a.format {
        Format::Float(n) => a.offset + n * 4,
        Format::Unorm8(n) => a.offset + n,
    };
    let ends = p.attributes.iter().filter(used).map(end);
    let all = at(last - first).and_then(|n| n.checked_add(p.stride as usize));
    let all = all.ok_or("a vertex outside its buffer")?;
    if all - p.stride as usize + ends.max().unwrap_or(0) as usize > own.len() {
        return Err("a vertex outside its buffer");
    }
    let bytes = own.iter().copied().chain(core::iter::repeat(0)).take(all);
    let bytes: Vec<u8> = bytes.collect();
    let all = 0..pieces(d.topology, list.len());
    let each = d.topology.corners();
    Ok(Raw {
        vertices: super::words(&bytes),
        order: all
            .flat_map(|n| piece(d.topology, n).into_iter().take(each))
            .map(|n| list[n] - first)
            .collect(),
    })
}

/// The vertex program's work, for a card that is given finished corners:
/// for each corner of each triangle its place (x, y, z, w), then the
/// numbers for the pixel program's inputs, in their order.
pub fn corners(p: &Pipeline, d: &Draw) -> Result<Vec<f32>, &'static str> {
    if d.topology.corners() != 3 {
        return Err("points or lines that are worked out already");
    }
    let shape = Shape::new(p, d)?;
    let mut all = Vec::new();
    for n in 0..shape.pieces() {
        for c in shape.piece::<3>(n)? {
            all.extend_from_slice(&c[..4]);
            all.extend(p.links.iter().map(|link| c[4 + link]));
        }
    }
    Ok(all)
}

/// The same once for each vertex: which of them each number of the draw is,
/// and all they put out.
pub(crate) fn finished(p: &Pipeline, d: &Draw) -> Result<(Vec<u32>, Vec<Corner>), &'static str> {
    let shape = Shape::new(p, d)?;
    let at = |v: &u32| shape.known.binary_search(v).unwrap_or(0) as u32;
    Ok((shape.list.iter().map(at).collect(), shape.corners))
}

/// The part of the picture that may change: left, top, right, bottom.
pub(crate) fn limits(d: &Draw, w: u32, h: u32) -> [i32; 4] {
    let mut r = [0, 0, w as i32, h as i32];
    for (x, y, w, h) in [Some(d.viewport), d.scissor].into_iter().flatten() {
        let end = |a: i32, n: u32| a.saturating_add(n.min(i32::MAX as u32) as i32);
        r = [
            r[0].max(x),
            r[1].max(y),
            r[2].min(end(x, w)),
            r[3].min(end(y, h)),
        ];
    }
    r
}

fn indices(d: &Draw) -> Result<Vec<u32>, &'static str> {
    let n = d.count as usize;
    let short = "fewer indices than asked for";
    Ok(match d.indices {
        Indices::None { first } => {
            let end = first.checked_add(d.count).ok_or("a vertex out of range")?;
            (first..end).collect()
        }
        Indices::U16(v) => v.get(..n).ok_or(short)?.iter().map(|&i| i.into()).collect(),
        Indices::U32(v) => v.get(..n).ok_or(short)?.to_vec(),
    })
}

/// Run the vertex program once for each vertex in use.
fn vertices(p: &Pipeline, d: &Draw, list: &[u32]) -> Result<(Vec<u32>, Vec<Corner>), &'static str> {
    let mut known = list.to_vec();
    known.sort_unstable();
    known.dedup();
    let mut m = Machine::new(&p.vertex, d.uniforms, d.textures);
    let mut corners = Vec::with_capacity(known.len());
    for some in known.chunks(N) {
        for i in &p.vertex.inputs {
            m.regs[i.reg as usize] = [0; N];
            let Some(a) = p.attributes.iter().find(|a| a.location == i.location) else {
                // Not given: 0, 0, 0, 1.
                m.regs[i.reg as usize] = splat(if i.component == 3 { 1.0 } else { 0.0 });
                continue;
            };
            for (lane, &v) in some.iter().enumerate() {
                let at = u64::from(v) * u64::from(p.stride) + u64::from(a.offset);
                let bytes = usize::try_from(at).ok().and_then(|at| d.vertices.get(at..));
                let bytes = bytes.ok_or("a vertex outside its buffer")?;
                m.regs[i.reg as usize][lane] = number(bytes, a.format, i.component as usize)?;
            }
        }
        for &(s, r) in &p.vertex.special_in {
            let mut v = [0; N];
            if s == Special::VertexIndex {
                v[..some.len()].copy_from_slice(some);
            }
            m.regs[r as usize] = v;
        }
        m.run((u32::MAX >> (32 - some.len())) as u16)?;
        let place = p
            .vertex
            .special_out
            .iter()
            .find(|s| s.0 == Special::Position);
        let place = place.ok_or("a vertex program without a position")?.1;
        let mut special = p.vertex.special_out.iter();
        let size = special.find(|s| s.0 == Special::PointSize).map(|s| s.1);
        for (lane, _) in some.iter().enumerate() {
            let get = |r: u32| f32::from_bits(m.regs[r as usize][lane]);
            let mut c: Corner = (place..place + 4).map(get).collect();
            c.extend(p.vertex.outputs.iter().map(|o| get(o.reg)));
            if d.topology == Topology::Points {
                c.push(size.map_or(1.0, get));
            }
            corners.push(c);
        }
    }
    Ok((known, corners))
}

fn number(bytes: &[u8], f: Format, component: usize) -> Result<u32, &'static str> {
    let short = "a vertex outside its buffer";
    let missing = if component == 3 { 1.0f32 } else { 0.0 };
    Ok(match f {
        Format::Float(n) if component < n as usize => {
            let b = bytes.get(component * 4..).and_then(|b| b.first_chunk());
            u32::from_le_bytes(*b.ok_or(short)?)
        }
        Format::Unorm8(n) if component < n as usize => {
            let b = *bytes.get(component).ok_or(short)?;
            (f32::from(b) / 255.0).to_bits()
        }
        _ => missing.to_bits(),
    })
}

/// Not below 0: on the right side of the near, the far, the left, the right,
/// the upper and the lower end of what can be seen.
const SIDES: [fn(&[f32]) -> f32; 6] = [
    |c| c[2],
    |c| c[3] - c[2],
    |c| c[3] + c[0],
    |c| c[3] - c[0],
    |c| c[3] + c[1],
    |c| c[3] - c[1],
];

/// Cut a triangle at the six sides of what can be seen. What is left goes
/// into triangles again.
fn clip(t: [&Corner; 3]) -> Vec<[Corner; 3]> {
    let sides = SIDES;
    // Corners that are no numbers draw nothing.
    if t.iter().any(|c| c[..4].iter().any(|v| !v.is_finite())) {
        return Vec::new();
    }
    if sides.iter().all(|s| t.iter().all(|c| s(c) >= 0.0)) {
        return vec![t.map(Clone::clone)];
    }
    let mut shape: Vec<Corner> = t.map(Clone::clone).into();
    for side in sides {
        let mut next: Vec<Corner> = Vec::with_capacity(shape.len() + 1);
        for (n, a) in shape.iter().enumerate() {
            let b = &shape[(n + 1) % shape.len()];
            let (da, db) = (side(a), side(b));
            if da >= 0.0 {
                next.push(a.clone());
            }
            if (da >= 0.0) != (db >= 0.0) {
                // Always from the inside out, so that two triangles that
                // share this side get the same corner.
                let (a, b, da, db) = if da >= 0.0 {
                    (a, b, da, db)
                } else {
                    (b, a, db, da)
                };
                let t = da / (da - db);
                next.push(a.iter().zip(b).map(|(a, b)| a + (b - a) * t).collect());
            }
        }
        shape = next;
    }
    let mut all = Vec::new();
    for n in 2..shape.len() {
        all.push([shape[0].clone(), shape[n - 1].clone(), shape[n].clone()]);
    }
    all
}

/// The part of a line that can be seen.
fn shorten([a, b]: [&Corner; 2]) -> Option<[Corner; 2]> {
    if [a, b].iter().any(|c| c[..4].iter().any(|v| !v.is_finite())) {
        return None;
    }
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for side in SIDES {
        let (da, db) = (side(a), side(b));
        match (da >= 0.0, db >= 0.0) {
            (true, true) => {}
            (false, false) => return None,
            (true, false) => to = to.min(da / (da - db)),
            (false, true) => from = from.max(da / (da - db)),
        }
    }
    let at = |t: f32| -> Corner { a.iter().zip(b).map(|(a, b)| a + (b - a) * t).collect() };
    let end = |t: f32, own: &Corner| {
        if t == 0.0 || t == 1.0 {
            own.clone()
        } else {
            at(t)
        }
    };
    (from < to || a == b).then(|| [end(from, a), end(to, b)])
}

struct Painter<'a, 'b, 'c> {
    p: &'a Pipeline,
    view: Area,
    limits: [i32; 4],
    machine: Machine<'a>,
    /// Pixels need their neighbours, also where nothing is drawn.
    squares: bool,
    live: &'a Live,
    /// Depths stay as they are.
    plain: bool,
    /// The pixel program may leave some out.
    kills: bool,
    /// Where a pixel is asked whether it is covered: once or four times.
    spots: &'static [[i64; 2]],
    cover: Cover,
    to: &'b mut Target<'c>,
}
/// In 1/256 of a pixel.
const MIDDLE: [[i64; 2]; 1] = [[128; 2]];
const SPOTS: [[i64; 2]; 4] = {
    let mut all = [[0; 2]; 4];
    let mut n = 0;
    while n < 4 {
        all[n] = [FOUR[n][0] as i64 * 16, FOUR[n][1] as i64 * 16];
        n += 1;
    }
    all
};
/// For each of a pixel's samples, or its one middle.
type Each<T> = [T; 4];

/// A number over the triangle: at the first corner, and how much of the
/// way to the second and the third.
#[derive(Clone, Copy)]
struct Slope(f32, f32, f32);
impl Slope {
    fn new(v: [f32; 3]) -> Self {
        Self(v[0], v[1] - v[0], v[2] - v[0])
    }
    fn at(self, second: &Lanes, third: &Lanes) -> Lanes {
        let v = lanes::add(&splat(self.0), &lanes::mul(second, &splat(self.1)));
        lanes::add(&v, &lanes::mul(third, &splat(self.2)))
    }
}

/// To the nearest 1/256.
fn snap(v: f32) -> i64 {
    let v = v * 256.0 + 0.5;
    let t = v as i64;
    t - i64::from(t as f32 > v)
}

impl Painter<'_, '_, '_> {
    /// In 1/256 of a pixel.
    fn on_screen(&self, c: &Corner) -> [i64; 2] {
        let (x, y, w, h) = self.view;
        let place =
            |v: f32, from: i32, size: u32| snap(from as f32 + (v / c[3] + 1.0) * 0.5 * size as f32);
        [place(c[0], x, w), place(c[1], y, h)]
    }

    /// From 0 to 1 over what can be seen to where the depths lie.
    fn depth(&self, z: f32) -> f32 {
        let [near, far] = self.live.depths;
        if self.plain {
            z
        } else {
            near + z * (far - near)
        }
    }

    /// How far the depths of a triangle are moved: `deep` at its corners,
    /// and what they change by from pixel to pixel.
    fn offset(&self, deep: [f32; 3], across: f32, down: f32) -> f32 {
        let o = self.live.offset;
        if o == Default::default() {
            return 0.0;
        }
        // The smallest step there is at its largest depth, for depths that
        // are kept as `f32`.
        let most = deep.into_iter().fold(0.0, f32::max).to_bits() >> 23;
        let step = f32::from_bits(most.saturating_sub(23).max(1) << 23).max(o.least);
        let size = |v: f32| if v < 0.0 { -v } else { v };
        o.slope * size(across).max(size(down)) + o.steps * step
    }

    /// Which pixels of a tile have which samples where `good` says, within
    /// left, top, right and bottom.
    fn covered(
        &self,
        (tx, ty): (i32, i32),
        [left, top, right, bottom]: [i32; 4],
        good: impl Fn([i64; 2]) -> bool,
    ) -> Each<u16> {
        let mut all = [0; 4];
        for i in 0..N {
            let (x, y) = in_tile(tx, ty, i);
            if x < left || x >= right || y < top || y >= bottom {
                continue;
            }
            for (to, spot) in all.iter_mut().zip(self.spots) {
                let at = [i64::from(x) * 256 + spot[0], i64::from(y) * 256 + spot[1]];
                *to |= u16::from(good(at)) << i;
            }
        }
        all
    }

    /// Depths at the samples: what they are in the middles, and how they
    /// change across and down.
    fn depths(&self, middle: &Lanes, across: f32, down: f32) -> Each<Lanes> {
        let mut all = [*middle; 4];
        for (to, spot) in all.iter_mut().zip(self.spots) {
            if self.spots.len() > 1 {
                let [x, y] = spot.map(|v| (v - 128) as f32 / 256.0);
                *to = lanes::add(to, &splat(x * across + y * down));
            }
            *to = lanes::min(&lanes::max(to, &[0; N]), &splat(1.0));
        }
        all
    }

    fn point(&mut self, c: &Corner) -> Result<Option<u64>, &'static str> {
        // Only the near and the far end cut points; a square that begins
        // outside is still seen.
        let bad = c[..4].iter().any(|v| !v.is_finite()) || c[3] <= 0.0;
        let size = c.last().copied().unwrap_or(1.0);
        if bad || c[2] < 0.0 || c[2] > c[3] || size.is_nan() {
            return Ok(None);
        }
        let size = size.clamp(1.0, MOST_POINT);
        let half = i64::from((size * 128.0) as u32);
        let middle = self.on_screen(c);
        // The pixels it reaches.
        let ends = |n: usize| {
            let first = |v: i64| (v >> 8).clamp(-(1 << 20), 1 << 20) as i32;
            (
                self.limits[n].max(first(middle[n] - half)),
                self.limits[n + 2].min(first(middle[n] + half) + 1),
            )
        };
        let ((left, right), (top, bottom)) = (ends(0), ends(1));
        let depth = splat(self.depth(c[2] / c[3]));
        let deep = [depth; 4];
        let inputs = self.flat_inputs(c);
        let mut pixels = 0;
        for ty in (top & !3..bottom).step_by(4) {
            for tx in (left & !3..right).step_by(4) {
                // The left and the upper edge with it.
                let inside = self.covered((tx, ty), [left, top, right, bottom], |at| {
                    let n = [0, 1].map(|n| at[n] - middle[n]);
                    n.iter().all(|v| (-half..half).contains(v))
                });
                let [x, y] = middles(tx, ty);
                let within = |v: &Lanes, n: usize| {
                    let from = lanes::sub(v, &splat(middle[n] as f32 / 256.0));
                    lanes::add(&lanes::div(&from, &splat(size)), &splat(0.5))
                };
                let within = [within(&x, 0), within(&y, 1)];
                let place = [x, y, depth, splat(1.0 / c[3])];
                pixels += u64::from(self.pixels(
                    (tx, ty),
                    inside,
                    (place, &deep),
                    true,
                    &inputs,
                    (&within[0], &within[1]),
                )?);
            }
        }
        Ok(Some(pixels))
    }

    /// `first`: whose numbers count where they are not blended.
    fn line(&mut self, t: &[Corner; 2], first: &Corner) -> Result<Option<u64>, &'static str> {
        if t.iter().any(|c| c[3] <= 0.0) {
            return Ok(None);
        }
        let [a, b] = [self.on_screen(&t[0]), self.on_screen(&t[1])];
        let way = [b[0] - a[0], b[1] - a[1]];
        if way == [0, 0] {
            return Ok(None);
        }
        // The direction it goes further in, and the other.
        let (along, other) = if way[0].abs() >= way[1].abs() {
            (0, 1)
        } else {
            (1, 0)
        };
        let two = |v: [f32; 2]| Slope(v[0], v[1] - v[0], 0.0);
        let q = two([0, 1].map(|n| 1.0 / t[n][3]));
        let z = two([0, 1].map(|n| self.depth(t[n][2] / t[n][3])));
        let mut inputs = self.flat_inputs(first);
        for (i, &link) in inputs.iter_mut().zip(&self.p.links) {
            if !i.1 {
                i.2 = two([0, 1].map(|n| t[n][4 + link] / t[n][3]));
            }
        }
        let (start, long) = (a.map(|v| v as f32 / 256.0), way.map(|v| v as f32 / 256.0));
        if self.spots.len() > 1 {
            return self.broad_line([a, b], (q, z), &inputs);
        }
        let whole = long[0] * long[0] + long[1] * long[1];
        let share = long.map(|v| v / whole);

        // From the first pixel to the last, limited to what may change.
        let ends = [a[along] >> 8, b[along] >> 8];
        let step = way[along].signum();
        let (low, high) = (
            i64::from(self.limits[along]),
            i64::from(self.limits[along + 2]) - 1,
        );
        let (from, to) = match step {
            1 => (ends[0].max(low), ends[1].min(high)),
            _ => (ends[0].min(high), ends[1].max(low)),
        };
        let count = ((to - from) * step + 1).max(0);
        let mut pixels = 0;
        let mut tile: Option<((i32, i32), u16)> = None;
        for n in 0..=count {
            // The pixel, or none; after the last what is left is drawn.
            let pixel = (n < count).then(|| {
                let n = from + n * step;
                on_the_way(a, b, along, n)
                    .filter(|m| {
                        let limits = self.limits[other]..self.limits[other + 2];
                        i32::try_from(*m).is_ok_and(|m| limits.contains(&m))
                    })
                    .map(|m| {
                        if along == 0 {
                            (n as i32, m as i32)
                        } else {
                            (m as i32, n as i32)
                        }
                    })
            });
            if pixel == Some(None) {
                continue;
            }
            let pixel = pixel.flatten();
            let place = pixel.map(|(x, y)| (x & !3, y & !3));
            if let Some((at, inside)) = tile.filter(|t| Some(t.0) != place) {
                let [x, y] = middles(at.0, at.1);
                let part = |v: &Lanes, n: usize| {
                    lanes::mul(&lanes::sub(v, &splat(start[n])), &splat(share[n]))
                };
                let second = lanes::add(&part(&x, 0), &part(&y, 1));
                let depth = z.at(&second, &[0; N]);
                let depth = lanes::min(&lanes::max(&depth, &[0; N]), &splat(1.0));
                pixels += u64::from(self.pixels(
                    at,
                    [inside, 0, 0, 0],
                    ([x, y, depth, q.at(&second, &[0; N])], &[depth; 4]),
                    true,
                    &inputs,
                    (&second, &[0; N]),
                )?);
                tile = None;
            }
            if let (Some((x, y)), Some(at)) = (pixel, place) {
                let bit = 1 << ((y & 3) * 4 + (x & 3));
                tile = Some((at, tile.map_or(0, |t| t.1) | bit));
            }
        }
        Ok(Some(pixels))
    }

    /// With several samples a line is a rectangle around the way from one
    /// end to the other, as wide as a pixel. Its corners do not lie on the
    /// grid of all others.
    fn broad_line(
        &mut self,
        [a, b]: [[i64; 2]; 2],
        (q, z): (Slope, Slope),
        inputs: &[(u32, bool, Slope)],
    ) -> Result<Option<u64>, &'static str> {
        let way = [b[0] - a[0], b[1] - a[1]];
        let whole = way[0] * way[0] + way[1] * way[1];
        // How far along a place lies, times the line's length: from the
        // first end on, up to the last. And how far beside, times the same:
        // both squares are of 1/256 of a pixel, half a pixel is 128. The
        // upper side belongs to it, or the left one of a line straight down.
        let up = way[0] > 0 || way[0] == 0 && way[1] < 0;
        let inside = |at: [i64; 2]| {
            let from = [at[0] - a[0], at[1] - a[1]];
            let along = from[0] * way[0] + from[1] * way[1];
            let beside = way[0] * from[1] - way[1] * from[0];
            let far = i128::from(beside) * i128::from(beside);
            let edge = i128::from(whole) * (128 * 128);
            let on = far == edge && (beside < 0) == up;
            (0..whole).contains(&along) && (far < edge || on)
        };
        // No further than half a pixel from its ends.
        let ends = |n: usize| {
            let (low, high) = (a[n].min(b[n]) - 128, a[n].max(b[n]) + 128);
            (
                self.limits[n].max((low >> 8) as i32),
                self.limits[n + 2].min((high >> 8) as i32 + 1),
            )
        };
        let ((left, right), (top, bottom)) = (ends(0), ends(1));
        let start = a.map(|v| v as f32 / 256.0);
        let long = way.map(|v| v as f32 / 256.0);
        let square = long[0] * long[0] + long[1] * long[1];
        let share = long.map(|v| v / square);
        let mut pixels = 0;
        for ty in (top & !3..bottom).step_by(4) {
            for tx in (left & !3..right).step_by(4) {
                let limits = [left, top, right, bottom];
                let inside = self.covered((tx, ty), limits, inside);
                if inside == [0; 4] {
                    continue;
                }
                let [x, y] = middles(tx, ty);
                let part = |v: &Lanes, n: usize| {
                    lanes::mul(&lanes::sub(v, &splat(start[n])), &splat(share[n]))
                };
                let second = lanes::add(&part(&x, 0), &part(&y, 1));
                let deep = z.at(&second, &[0; N]);
                let middle = lanes::min(&lanes::max(&deep, &[0; N]), &splat(1.0));
                let deep = self.depths(&deep, z.1 * share[0], z.1 * share[1]);
                pixels += u64::from(self.pixels(
                    (tx, ty),
                    inside,
                    ([x, y, middle, q.at(&second, &[0; N])], &deep),
                    true,
                    inputs,
                    (&second, &[0; N]),
                )?);
            }
        }
        Ok(Some(pixels))
    }

    /// The pixel program's inputs, all of one corner: register, whether it
    /// is not blended, and the number.
    fn flat_inputs(&self, c: &Corner) -> Vec<(u32, bool, Slope)> {
        let all = self.p.pixel.inputs.iter().zip(&self.p.links);
        let points = c.len() > 4 + self.p.vertex.outputs.len();
        all.map(|(i, &link)| (i.reg, i.flat || points, Slope(c[4 + link], 0.0, 0.0)))
            .collect()
    }

    /// The pixels drawn, or nothing for a triangle that faces away or has
    /// no area. `first`: whose numbers count for the whole triangle.
    fn triangle(&mut self, t: &[Corner; 3], first: &Corner) -> Result<Option<u64>, &'static str> {
        if t.iter().any(|c| c[3] <= 0.0) {
            return Ok(None);
        }
        let mut t = [&t[0], &t[1], &t[2]];
        let mut s = t.map(|c| self.on_screen(c));
        let cross = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let mut area = cross(s[0], s[1], s[2]);
        if area == 0 {
            return Ok(None);
        }
        // y goes down: a positive area turns with the clock.
        let front = (area < 0) == self.p.state.front_against_clock;
        let cull = self.p.state.cull;
        if cull == Cull::Both || cull == (if front { Cull::Front } else { Cull::Back }) {
            return Ok(None);
        }
        if area < 0 {
            t.swap(1, 2);
            s.swap(1, 2);
            area = -area;
        }
        let ends = |n: usize| {
            let v = s.map(|c| c[n]);
            let low = v.into_iter().min().unwrap_or(0) >> 8;
            let high = v.into_iter().max().unwrap_or(0) >> 8;
            (
                self.limits[n].max(low as i32),
                self.limits[n + 2].min(high as i32 + 1),
            )
        };
        let ((left, right), (top, bottom)) = (ends(0), ends(1));
        // Each side: its value at a pixel's middle is over 0 inside; on
        // the side itself only for a top or a left one.
        let sides = [(1, 2), (2, 0), (0, 1)].map(|(a, b)| side(s[a], s[b]));
        // The way to the second and the third corner, along x and y.
        let whole = area as f32 / 256.0;
        let way = |n: usize| {
            let (_, dx, dy, _) = sides[n];
            (-dy as f32 / whole, dx as f32 / whole)
        };
        let (second, third) = (way(1), way(2));
        let q = Slope::new(t.map(|c| 1.0 / c[3]));
        let deep = t.map(|c| self.depth(c[2] / c[3]));
        let z = Slope::new(deep);
        let (across, down) = (
            z.1 * second.0 + z.2 * third.0,
            z.1 * second.1 + z.2 * third.1,
        );
        let moved = self.offset(deep, across, down);
        let inputs: Vec<(u32, bool, Slope)> = (self.p.pixel.inputs.iter())
            .zip(&self.p.links)
            .map(|(i, &link)| {
                let slope = Slope::new(t.map(|c| c[4 + link] / c[3]));
                (
                    i.reg,
                    i.flat,
                    if i.flat {
                        Slope(first[4 + link], 0.0, 0.0)
                    } else {
                        slope
                    },
                )
            })
            .collect();
        let start = s[0].map(|v| v as f32 / 256.0);
        let mut pixels = 0;
        for ty in (top & !3..bottom).step_by(4) {
            for tx in (left & !3..right).step_by(4) {
                let limits = [left, top, right, bottom];
                let inside = self.covered((tx, ty), limits, |at| {
                    sides.iter().all(|side| within(side, at))
                });
                if inside == [0; 4] {
                    continue;
                }
                let [x, y] = middles(tx, ty);
                let dx = lanes::sub(&x, &splat(start[0]));
                let dy = lanes::sub(&y, &splat(start[1]));
                let share = |(a, b): (f32, f32)| {
                    lanes::add(&lanes::mul(&dx, &splat(a)), &lanes::mul(&dy, &splat(b)))
                };
                let (second, third) = (share(second), share(third));
                let mut depth = z.at(&second, &third);
                if moved != 0.0 {
                    depth = lanes::add(&depth, &splat(moved));
                }
                let deep = self.depths(&depth, across, down);
                let depth = lanes::min(&lanes::max(&depth, &[0; N]), &splat(1.0));
                pixels += u64::from(self.pixels(
                    (tx, ty),
                    inside,
                    ([x, y, depth, q.at(&second, &third)], &deep),
                    front,
                    &inputs,
                    (&second, &third),
                )?);
            }
        }
        Ok(Some(pixels))
    }

    fn pixels(
        &mut self,
        (tx, ty): (i32, i32),
        inside: Each<u16>,
        (place, deep): ([Lanes; 4], &Each<Lanes>),
        front: bool,
        inputs: &[(u32, bool, Slope)],
        (second, third): (&Lanes, &Lanes),
    ) -> Result<u32, &'static str> {
        let samples = self.spots.len();
        let mut left = inside;
        if samples > 1 {
            let asked = |s: usize| self.cover.mask >> s & 1 != 0;
            (0..samples)
                .filter(|s| !asked(*s))
                .for_each(|s| left[s] = 0);
        }
        if left == [0; 4] {
            return Ok(0);
        }
        let program = &self.p.pixel;
        let own = program
            .special_out
            .iter()
            .find(|s| s.0 == Special::FragDepth);
        // What a program leaves out changes no stencil.
        let marks = self.p.state.stencil.is_some() && self.to.stencil.is_some();
        let early = own.is_none() && !(marks && self.kills) && !self.cover.by_opacity;
        // As if before the program, which then need not run.
        if early {
            for s in 0..samples {
                left[s] &= self.passes(tx, ty, s, left[s], &deep[s], front);
            }
            if left == [0; 4] {
                return Ok(0);
            }
        }
        for &(reg, flat, slope) in inputs {
            self.machine.regs[reg as usize] = if flat {
                splat(slope.0)
            } else {
                lanes::div(&slope.at(second, third), &place[3])
            };
        }
        for &(s, r) in &program.special_in {
            let r = r as usize;
            match s {
                Special::FragCoord => self.machine.regs[r..r + 4].copy_from_slice(&place),
                Special::PointCoord => {
                    self.machine.regs[r] = *second;
                    self.machine.regs[r + 1] = *third;
                }
                Special::FrontFacing => {
                    self.machine.regs[r] = [if front { u32::MAX } else { 0 }; N];
                }
                _ => self.machine.regs[r] = [0; N],
            }
        }
        let any = left.iter().fold(0, |all, one| all | one);
        let run = match self.squares {
            true => squares(any),
            false => any,
        };
        let alive = self.machine.run(run)?;
        left.iter_mut().for_each(|one| *one &= alive);
        let mut deep = *deep;
        if let Some(own) = own {
            let v = self.machine.regs[own.1 as usize];
            deep = [lanes::min(&lanes::max(&v, &[0; N]), &splat(1.0)); 4];
        }
        let mut color = [splat(0.0); 4];
        for o in program.outputs.iter().filter(|o| o.location == 0) {
            let v = &self.machine.regs[o.reg as usize];
            let v = lanes::max(v, &[0; N]);
            color[o.component as usize] = lanes::min(&v, &splat(1.0));
        }
        if self.cover.by_opacity {
            // 0 to 4 of them, from the first on.
            let many = lanes::add(&lanes::mul(&color[3], &splat(4.0)), &splat(0.5));
            let many = lanes::to_int(&many);
            for (s, left) in left.iter_mut().enumerate() {
                *left &= (0..N).fold(0, |all, i| all | u16::from(many[i] > s as u32) << i);
            }
        }
        if self.cover.opaque {
            color[3] = splat(1.0);
        }
        if !early {
            for s in 0..samples {
                left[s] &= self.passes(tx, ty, s, left[s], &deep[s], front);
            }
        }
        for s in (0..samples).filter(|s| left[*s] != 0) {
            self.write((tx, ty, s), left[s], &color, &deep[s]);
        }
        Ok(left.iter().map(|one| one.count_ones()).sum())
    }

    /// The colors and depths of a tile's sample, of those in `left`.
    fn write(
        &mut self,
        (tx, ty, sample): (i32, i32, usize),
        left: u16,
        color: &[Lanes; 4],
        depth: &Lanes,
    ) {
        let mut color = *color;
        let above = sample * self.to.height as usize;
        let at = |i: usize| {
            let (x, y) = (tx as usize + (i & 3), above + ty as usize + (i >> 2));
            (
                y * self.to.pitch as usize + x,
                y * self.to.width as usize + x,
            )
        };
        let lanes = (0..N).filter(|i| left >> i & 1 == 1);
        let mut old = [0; N];
        lanes.clone().for_each(|i| old[i] = self.to.color[at(i).0]);
        // Red, green, blue, opacity.
        const SHIFTS: [u32; 4] = [16, 8, 0, 24];
        if let Some(b) = &self.p.state.blend {
            let there = SHIFTS.map(|s| {
                let v = lanes::from_int(&old.map(|v| v >> s & 255));
                lanes::div(&v, &splat(255.0))
            });
            color = blend(b, &color, &there, &self.live.mix);
        }
        let bytes = color.map(|c| {
            let v = lanes::add(&lanes::mul(&c, &splat(255.0)), &splat(0.5));
            lanes::to_int(&v)
        });
        for i in lanes {
            let mut v = old[i];
            for n in (0..4).filter(|&n| self.p.state.write[n]) {
                v = v & !(255 << SHIFTS[n]) | (bytes[n][i] & 255) << SHIFTS[n];
            }
            let (c, z) = at(i);
            self.to.color[c] = v;
            if let (Some(d), Some(to)) = (self.p.state.depth, self.to.depth.as_mut())
                && d.write
            {
                to[z] = f32::from_bits(depth[i]);
            }
        }
    }

    /// Which of `lanes` pass the stencil's and the depth's test. Stencils
    /// are changed here.
    fn passes(
        &mut self,
        tx: i32,
        ty: i32,
        sample: usize,
        lanes: u16,
        depth: &Lanes,
        front: bool,
    ) -> u16 {
        // The sample's picture begins where that of the one before ends.
        let ty = ty + sample as i32 * self.to.height as i32;
        let face = usize::from(!front);
        let rule = self.p.state.stencil.map(|s| s[face]);
        let (Some(rule), true) = (rule, self.to.stencil.is_some()) else {
            return self.nearer(tx, ty, lanes, depth);
        };
        let marks = self.live.marks[face];
        let width = self.to.width as usize;
        let at = |i: usize| (ty as usize + (i >> 2)) * width + tx as usize + (i & 3);
        let own = (0..N).filter(|i| lanes >> i & 1 == 1);
        let there = self.to.stencil.as_deref().unwrap_or(&[]);
        let good = own.clone().fold(0u16, |all, i| {
            let (new, old) = (marks.value & marks.read, there[at(i)] & marks.read);
            let pass = match rule.test {
                Compare::Never => false,
                Compare::Less => new < old,
                Compare::Equal => new == old,
                Compare::LessEqual => new <= old,
                Compare::Greater => new > old,
                Compare::NotEqual => new != old,
                Compare::GreaterEqual => new >= old,
                Compare::Always => true,
            };
            all | u16::from(pass) << i
        });
        let near = self.nearer(tx, ty, good, depth);
        let Some(to) = self.to.stencil.as_deref_mut() else {
            return near;
        };
        for i in own {
            let change = match (good >> i & 1, near >> i & 1) {
                (0, _) => rule.fail,
                (_, 0) => rule.behind,
                _ => rule.pass,
            };
            let old = to[at(i)];
            let new = match change {
                Change::Keep => old,
                Change::Zero => 0,
                Change::Replace => marks.value,
                Change::Up => old.saturating_add(1),
                Change::Down => old.saturating_sub(1),
                Change::Invert => !old,
                Change::UpAround => old.wrapping_add(1),
                Change::DownAround => old.wrapping_sub(1),
            };
            to[at(i)] = old & !marks.write | new & marks.write;
        }
        near
    }

    /// Which of `lanes` pass the depth test.
    fn nearer(&self, tx: i32, ty: i32, lanes: u16, depth: &Lanes) -> u16 {
        let (Some(d), Some(old)) = (self.p.state.depth, self.to.depth.as_ref()) else {
            return lanes;
        };
        let mut there = [0; N];
        for i in (0..N).filter(|i| lanes >> i & 1 == 1) {
            let (x, y) = (tx as usize + (i & 3), ty as usize + (i >> 2));
            there[i] = old[y * self.to.width as usize + x].to_bits();
        }
        let pass = match d.test {
            Compare::Never => [0; N],
            Compare::Less => lanes::lt(depth, &there),
            Compare::Equal => lanes::eq(depth, &there),
            Compare::LessEqual => lanes::le(depth, &there),
            Compare::Greater => lanes::lt(&there, depth),
            Compare::NotEqual => lanes::not(&lanes::eq(depth, &there)),
            Compare::GreaterEqual => lanes::le(&there, depth),
            Compare::Always => [u32::MAX; N],
        };
        (0..N).fold(0, |all, i| all | u16::from(pass[i] != 0) << i)
    }
}

/// A side of what is drawn, its corners given with the clock: where it
/// begins, its way across and down, and the least of [`within`]'s number that
/// is inside. On the side itself only a top or a left one is.
type Side = ([i64; 2], i64, i64, i64);
fn side(a: [i64; 2], b: [i64; 2]) -> Side {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let mine = dy < 0 || dy == 0 && dx > 0;
    (a, dx, dy, i64::from(!mine))
}
fn within(&(a, dx, dy, more): &Side, at: [i64; 2]) -> bool {
    dx * (at[1] - a[1]) - dy * (at[0] - a[0]) >= more
}

/// Pixel `i` of the four by four from there on.
fn in_tile(tx: i32, ty: i32, i: usize) -> (i32, i32) {
    (tx + (i & 3) as i32, ty + (i >> 2) as i32)
}
/// Where the middles of those are, across and down.
fn middles(tx: i32, ty: i32) -> [Lanes; 2] {
    let half = splat(0.5);
    let x: Lanes = core::array::from_fn(|i| in_tile(tx, ty, i).0 as u32);
    let y: Lanes = core::array::from_fn(|i| in_tile(tx, ty, i).1 as u32);
    [x, y].map(|v| lanes::add(&lanes::from_int(&v), &half))
}

/// Which pixel of column `n` (of line `n`, for `along` 1) the line from `a`
/// to `b` draws, all in 1/256 of a pixel. Around the middle of each pixel
/// there is a diamond with its corners at the middles of the sides: a line
/// draws the pixels whose diamond it leaves. Vulkan has both ends moved to
/// the left by next to nothing, and up by still less: that decides where an
/// end or the line lies on a side.
fn on_the_way(a: [i64; 2], b: [i64; 2], along: usize, n: i64) -> Option<i64> {
    let other = 1 - along;
    let (long, wide) = (b[along] - a[along], b[other] - a[other]);
    let middle = n * 256 + 128;
    // Where it passes the middle of the column, as a part of `long`; one
    // that comes to lie between two pixels belongs to the one before.
    let across = (a[other] * long + wide * (middle - a[along])) * long.signum();
    let size = 256 * long.abs();
    let pixel = (across - 1).div_euclid(size);
    // Its distance from an end to the middle of that pixel, both ways
    // together: below half a pixel an end is in the diamond.
    let inside = |p: [i64; 2]| {
        let from = [p[along] - middle, p[other] - (pixel * 256 + 128)];
        match from[0].abs() + from[1].abs() {
            128 => from[along] > 0,
            n => n < 128,
        }
    };
    // Before it begins: only the diamond it begins in.
    let ahead = (middle - a[along]) * long.signum() >= 0;
    if !ahead && !inside(a) {
        return None;
    }
    // After it ends, or in the diamond it ends in: the next line's.
    let past = (b[along] - middle) * long.signum() >= 0;
    if !past || inside(b) {
        return None;
    }
    Some(pixel)
}

/// All of each two by two pixels of which there is one.
fn squares(lanes: u16) -> u16 {
    let any = lanes | lanes >> 1 | lanes >> 4 | lanes >> 5;
    let first = any & 0x0505;
    first | first << 1 | first << 4 | first << 5
}

fn blend(b: &Blend, new: &[Lanes; 4], old: &[Lanes; 4], mix: &[f32; 4]) -> [Lanes; 4] {
    let one = splat(1.0);
    let factor = |f: Factor, n: usize| match f {
        Factor::Zero => [0; N],
        Factor::One => one,
        Factor::Source => new[n],
        Factor::LessSource => lanes::sub(&one, &new[n]),
        Factor::SourceAlpha => new[3],
        Factor::LessSourceAlpha => lanes::sub(&one, &new[3]),
        Factor::Target => old[n],
        Factor::LessTarget => lanes::sub(&one, &old[n]),
        Factor::TargetAlpha => old[3],
        Factor::LessTargetAlpha => lanes::sub(&one, &old[3]),
        Factor::Given => splat(mix[n]),
        Factor::LessGiven => splat(1.0 - mix[n]),
        Factor::GivenAlpha => splat(mix[3]),
        Factor::LessGivenAlpha => splat(1.0 - mix[3]),
        Factor::Room if n < 3 => lanes::min(&new[3], &lanes::sub(&one, &old[3])),
        Factor::Room => one,
    };
    core::array::from_fn(|n| {
        let (from, sum, to) = if n < 3 { b.color } else { b.alpha };
        let from = lanes::mul(&new[n], &factor(from, n));
        let to = lanes::mul(&old[n], &factor(to, n));
        let v = match sum {
            Sum::Add => lanes::add(&from, &to),
            Sum::Subtract => lanes::sub(&from, &to),
            Sum::ReverseSubtract => lanes::sub(&to, &from),
        };
        lanes::min(&lanes::max(&v, &[0; N]), &one)
    })
}
