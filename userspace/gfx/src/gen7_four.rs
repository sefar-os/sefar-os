// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Four samples a pixel (docs/browser-gpu-plan.md, version 0.71): smooth
//! edges for pages. Tried last of all when the driver starts, and the way a
//! page asks for it (`gen7_shared.rs`), so that what else is right stays so
//! whatever comes out here. What comes out wrong is not used.
//!
//! In which order the depths of the samples lie is what the manuals leave
//! open; that is found out here, and told to whoever draws.
use super::*;
use core::cell::Cell;
use sefar_3d::{Cover, shared::Near, together};

/// How both cards are told where the samples of a pixel are: across and down
/// in 1/16, the first in the lowest byte.
pub const PLACES: u32 = {
    let [a, b, c, d] = sefar_3d::FOUR;
    u32::from_be_bytes([
        d[0] << 4 | d[1],
        c[0] << 4 | c[1],
        b[0] << 4 | b[1],
        a[0] << 4 | a[1],
    ])
};

/// Not a whole number of tiles in either direction, and an odd width.
const WIDE: u32 = 149;
const HIGH: u32 = 101;
const EACH: usize = (WIDE * HIGH) as usize;

/// In which order their depths lie, and which of [`NAMES`] are right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Four {
    pub order: u8,
    pub right: [bool; ROWS],
}
impl Four {
    /// What programs are told: the order, if edges come out right and the
    /// card can make one picture of the samples. All else is refused draw
    /// by draw.
    pub fn told(&self) -> Option<u8> {
        (self.right[EDGES] && self.right[TOGETHER]).then_some(self.order)
    }
}
pub const ROWS: usize = 7;
pub const EDGES: usize = 0;
pub const TOGETHER: usize = 1;
pub const HOLES: usize = 2;
pub const MOVED: usize = 3;
pub const STENCILS: usize = 4;
pub const LINES: usize = 5;
pub const POINTS: usize = 6;
pub const NAMES: [&str; ROWS] = [
    "four samples a pixel",
    "samples put together",
    "holes with four samples",
    "moved depths with four samples",
    "stencils with four samples",
    "lines with four samples",
    "points with four samples",
];

/// What of these a draw needs right.
pub fn needs(w: &sefar_3d::shared::Work) -> [bool; ROWS] {
    let mut all = [false; ROWS];
    all[EDGES] = true;
    all[MOVED] = w.state.depth.is_some() && w.live.offset != Offset::default();
    all[STENCILS] = w.state.stencil.is_some();
    all[LINES] = matches!(w.topology, Topology::Lines | Topology::LineStrip);
    all[POINTS] = w.topology == Topology::Points;
    all
}

/// Pictures with four samples: so many pictures below each other.
#[derive(Clone)]
struct Samples {
    color: Vec<u32>,
    depth: Vec<f32>,
    stencil: Vec<u8>,
}
impl Samples {
    /// Another ground in each sample.
    fn new() -> Self {
        let all = (0..EACH as u32 * 4).map(|n| GROUND ^ (n / EACH as u32 * 0x0011_0700));
        Self {
            color: all.collect(),
            depth: vec![1.0; EACH * 4],
            stencil: vec![0; EACH * 4],
        }
    }
    fn draw(&mut self, by: &mut dyn Renderer, t: &Test, marks: bool) -> Done {
        let mut to = Target {
            width: WIDE,
            height: HIGH,
            pitch: WIDE,
            color: &mut self.color,
            depth: Some(&mut self.depth),
            stencil: marks.then_some(&mut self.stencil),
        };
        t.draw_on(by, &mut to).map(drop)
    }
    /// All of it as colors, for [`Match`].
    fn seen(&self) -> Vec<u32> {
        let depths = self.depth.iter().map(|v| {
            let v = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            v * 0x0101_0101
        });
        let marks = self.stencil.iter().map(|v| u32::from(v.wrapping_mul(37)));
        let all = self.color.iter().copied();
        all.chain(depths).chain(marks).collect()
    }
    /// Exactly the same but for the last bits.
    fn same(&self, o: &Self) -> bool {
        let depths = self.depth.iter().zip(&o.depth);
        apart(&self.color, &o.color).0 <= CLOSE
            && depths.into_iter().all(|(a, b)| (a - b).abs() < 1e-4)
    }
}

/// The reference, with these samples.
struct Slow(Cover);
impl Renderer for Slow {
    fn name(&self) -> &str {
        "the CPU"
    }
    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
        sefar_3d::four(p, d, to, self.0)
    }
}
/// A driver, with these samples, whose depths lie in this order.
struct Quick<'a, 'b>(&'a mut Near<'b>, u8, Cover);
impl Renderer for Quick<'_, '_> {
    fn name(&self) -> &str {
        "a driver"
    }
    fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
        self.0.draw_with(p, d, to, Some((self.1, self.2)))
    }
}

/// A draw, and which samples it may change.
type One = (Test, u8);
fn with(mask: u8) -> Cover {
    Cover {
        mask,
        ..Cover::default()
    }
}

/// Each sample alone, all over the picture: another color, another depth.
fn alone() -> Vec<One> {
    let colors = [RED, GREEN, BLUE, WHITE];
    let one = |(n, color): (usize, [f32; 4])| {
        let z = 0.15 + 0.2 * n as f32;
        let far = [
            [-1.1, -1.2, 1.0],
            [1.3, -1.2, 1.0],
            [-1.1, 1.4, 1.0],
            [1.3, 1.4, 1.0],
        ];
        let mut t = plain(
            "",
            leaning(far, [z, z + 0.1, z + 0.05, z + 0.15], [color; 4]),
        );
        t.state.depth = always(Compare::Always, true);
        (t, 1 << n)
    };
    colors.into_iter().enumerate().map(one).collect()
}

/// Triangles that lean and go through each other; then some samples only,
/// mixed with what is there, in a part of the picture; and one that writes
/// not all of its colors. Each has one color, so that an edge one sample
/// further is known as that ([`Match::moved`]). The last one's change, but
/// slowly.
fn edges() -> Vec<One> {
    let mut all = alone();
    let mut corners = Corners::new();
    for n in 0..5 {
        let (s, c) = sefar_3d::sin_cos(0.37 + n as f32 * 1.31);
        let at = |a: f32, b: f32, z: f32, [r, g, b2, o]: [f32; 4]| {
            let (x, y) = (a * c - b * s, a * s + b * c);
            [x * 0.83 + 0.013, y * 0.91 - 0.017, z, 1.0, r, g, b2, o]
        };
        let color = [RED, GREEN, BLUE, WHITE, [0.3, 0.5, 0.1, 0.6]][n];
        corners.extend([
            at(-0.93, -0.11, 0.05 + 0.03 * n as f32, color),
            at(0.87, -0.07, 0.21, color),
            at(0.03, 0.29, 0.37 - 0.05 * n as f32, color),
        ]);
    }
    let mut leans = plain("", corners);
    leans.state.depth = always(Compare::Less, true);
    all.push((leans, 15));
    let mut mixed = plain(
        "",
        leaning(cell(1, 2, 2), [0.1; 4], [[0.7, 0.2, 0.9, 0.4]; 4]),
    );
    let way = (Factor::SourceAlpha, Sum::Add, Factor::LessSourceAlpha);
    mixed.state.blend = Some(Blend {
        color: way,
        alpha: way,
    });
    mixed.scissor = Some((61, 3, 71, 47));
    all.push((mixed, 0b0110));
    let mut some = plain("", one(cell(2, 2, 2), 0.02, WHITE));
    some.state.write = [true, false, true, false];
    all.push((some, 0b1011));
    let corner = |x: f32, y: f32, r: f32, b: f32| [x, y, 0.5, 1.0, r, 0.4, b, 0.9];
    let slow = vec![
        corner(0.213, 0.117, 0.3, 0.6),
        corner(0.931, 0.273, 0.5, 0.7),
        corner(0.371, 0.913, 0.4, 0.8),
    ];
    all.push((plain("", slow), 15));
    all
}

fn holes() -> Done<Vec<One>> {
    let words = sefar_3d::test_programs();
    let words = words.into_iter().find(|p| p.0 == "holes");
    let words = words.ok_or("no program with holes")?.1;
    let sheet = |z: f32, last: f32, e: f32| {
        let at = |(x, y): (f32, f32)| {
            let part = |v: f32| 0.0031 + 0.9917 * (v + e) / (2.0 * e);
            [x, y, z, 1.0, part(x), part(y), 0.5, last]
        };
        [(-e, -e), (e, -e), (e, e), (-e, -e), (e, e), (-e, e)].map(at)
    };
    let mut corners: Corners = sheet(0.5, 1.0, 0.913).into();
    corners.extend(sheet(0.7, 0.0, 0.807));
    let mut t = plain("", corners);
    t.pixel = Program::new(&words, Stage::Fragment)?;
    t.words[1] = words;
    t.state.depth = always(Compare::Less, true);
    Ok(vec![(t, 15)])
}

fn marks() -> Vec<One> {
    use {Change::*, Compare::*};
    let replace = Stencil {
        pass: Replace,
        ..KEEP
    };
    let mut draws = Vec::new();
    for (n, v) in (0..).zip([3u8, 90, 200, 17]) {
        let t = marking([replace; 2], [all(v); 2], one(cell(0, 1, 1), 0.5, RED));
        draws.push((t, 1 << n));
    }
    // Which of them pass, with edges that lean, and what becomes of them.
    let lean = |z, color, turn: usize| {
        let at = cell(0, 1, 1);
        let mut at = [0, 1, 2, 3].map(|n| at[n ^ turn]);
        at[1][1] += 0.4131;
        at[2][0] += 0.3717;
        leaning(at, [z, z, z + 0.3, z + 0.3], [color; 4])
    };
    for (test, fail, pass, turn) in [
        (Less, Invert, Up, 0),
        (NotEqual, Keep, DownAround, 3),
        (GreaterEqual, Zero, Invert, 1),
    ] {
        let how = Stencil {
            test,
            fail,
            pass,
            behind: Down,
        };
        let mut t = marking([how; 2], [all(90); 2], lean(0.2, GREEN, turn));
        t.state.depth = always(Compare::LessEqual, true);
        draws.push((t, 15));
    }
    draws
}

/// The pictures of a row, for this size.
fn row(n: usize) -> Done<Vec<One>> {
    let whole = |all: Vec<Test>| all.into_iter().map(|t| (t, 15)).collect();
    let mut all: Vec<One> = match n {
        EDGES => edges(),
        HOLES => holes()?,
        MOVED => whole(super::moved(WIDE as f32 / 4.0 * 0.914)),
        STENCILS => marks(),
        LINES => {
            // Colors that change slowly, as in `edges`.
            let mut all = super::lines();
            let each = all.iter_mut().flat_map(|t| &mut t.corners);
            each.flat_map(|c| &mut c[4..])
                .for_each(|v| *v = 0.4 + 0.2 * *v);
            whole(all)
        }
        POINTS => whole(super::points(SQUARES)?),
        _ => Vec::new(),
    };
    let [vertex, pixel, _] = sefar_3d::plain_programs();
    for (t, _) in &mut all {
        for (words, plain) in t.words.iter_mut().zip([&vertex, &pixel]) {
            if words.is_empty() {
                words.clone_from(plain);
            }
        }
        t.view = (0, 0, WIDE, HIGH);
        if let Some((_, _, w, h)) = &mut t.scissor {
            (*w, *h) = ((*w).min(101), (*h).min(79));
        }
    }
    Ok(all)
}

/// What draws `row` on new pictures.
fn drawn(
    row: &[One],
    marks: bool,
    mut by: impl FnMut(&Test, Cover, &mut Samples, bool) -> Done,
) -> Done<Samples> {
    let mut to = Samples::new();
    for (t, mask) in row {
        by(t, with(*mask), &mut to, marks)?;
    }
    Ok(to)
}
fn slowly(t: &Test, c: Cover, to: &mut Samples, marks: bool) -> Done {
    to.draw(&mut Slow(c), t, marks)
}

/// Four pictures over each other, one after the other, into one: as
/// `card::over` of the browser's Vulkan asks for it.
fn put_together(by: &mut dyn Renderer, from: &Samples) -> Done<Vec<u32>> {
    let words = together(4);
    let at = |x: f32, y: f32| {
        let part = |v: f32| (v + 1.0) / 2.0;
        [x, y, 0.5, 1.0, part(x), part(y), 0.0, 1.0]
    };
    let mut t = plain("", vec![at(-1.0, -1.0), at(3.0, -1.0), at(-1.0, 3.0)]);
    let [vertex, ..] = sefar_3d::plain_programs();
    t.pixel = Program::new(&words, Stage::Fragment)?;
    t.words = [vertex, words];
    t.view = (0, 0, WIDE, HIGH);
    let near = look(false, [Wrap::Clamp; 2]);
    let sample = |all: &[u32]| one_level(WIDE, HIGH, all.to_vec(), near);
    t.textures = from.color.chunks(EACH).map(sample).collect();
    let mut color = vec![GROUND; EACH];
    let mut to = Target {
        width: WIDE,
        height: HIGH,
        pitch: WIDE,
        color: &mut color,
        depth: None,
        stencil: None,
    };
    t.draw_on(by, &mut to)?;
    Ok(color)
}

/// What the driver at the other end of a [`Near`] is to take for right, and
/// whether one of its draws did not end.
#[derive(Default)]
pub struct Told {
    pub takes: Cell<Four>,
    pub stuck: Cell<bool>,
}

/// All of it. An error: a draw did not end.
pub fn try_all(near: &mut Near, told: &Told, say: &mut dyn FnMut(Arguments)) -> Done<Four> {
    let mut four = Four {
        order: 0,
        right: [true; ROWS],
    };
    // Whole pictures of each sample: a wrong order leaves no doubt.
    let mut first = alone();
    let [vertex, pixel, _] = sefar_3d::plain_programs();
    for (t, _) in &mut first {
        t.words = [vertex.clone(), pixel.clone()];
        t.view = (0, 0, WIDE, HIGH);
    }
    let want = drawn(&first, false, slowly)?;
    let mut fits = Vec::new();
    for order in 0..tiles::ORDERS {
        four.order = order;
        told.takes.set(four);
        let got = drawn(&first, false, |t, c, to, marks| {
            to.draw(&mut Quick(near, order, c), t, marks)
        });
        let got = match got {
            Ok(got) => got,
            Err(why) => {
                say(format_args!("four samples: FAILED, {why}: {}", near.why));
                let ended = !told.stuck.get();
                return ended.then(Four::default).ok_or("it did not end");
            }
        };
        if got.same(&want) {
            fits.push(order);
        } else if order == 0 {
            // Colors have only one order; without them it is of no use.
            let (most, many) = apart(&got.color, &want.color);
            if most > CLOSE {
                say(format_args!(
                    "four samples: colors WRONG, by up to {most} in {many} of {}",
                    want.color.len()
                ));
                return Ok(Four::default());
            }
        }
    }
    let &[order] = &fits[..] else {
        say(format_args!(
            "four samples: depths lie in no known order: {fits:?}"
        ));
        return Ok(Four::default());
    };
    four.order = order;
    told.takes.set(four);
    for (n, name) in NAMES.into_iter().enumerate() {
        near.rgba = n % 2 == 0;
        let marks = n == STENCILS;
        let done = match n {
            TOGETHER => {
                let from = drawn(&row(EDGES)?, false, slowly)?;
                near.tiled = true;
                let got = put_together(near, &from);
                near.tiled = false;
                let want = put_together(&mut Reference, &from)?;
                got.map(|got| Match::new(&got, &want, WIDE as usize))
            }
            _ => {
                let all = row(n)?;
                let want = drawn(&all, marks, slowly)?;
                let got = drawn(&all, marks, |t, c, to, marks| {
                    to.draw(&mut Quick(near, order, c), t, marks)
                });
                got.map(|got| Match::new(&got.seen(), &want.seen(), WIDE as usize))
            }
        };
        four.right[n] = matches!(&done, Ok(m) if m.good());
        match done {
            Ok(m) => say(format_args!(
                "four {}/{ROWS} {name}: {} (worst {}, moved {}, wrong {} {:x?})",
                n + 1,
                if m.good() { "right" } else { "WRONG" },
                m.worst,
                m.moved,
                m.wrong,
                m.first
            )),
            Err(why) => {
                say(format_args!(
                    "four {}/{ROWS} {name}: FAILED, {why}: {}",
                    n + 1,
                    near.why
                ));
                if told.stuck.get() {
                    return Err("it did not end");
                }
            }
        }
    }
    say(format_args!(
        "four samples: {} of {ROWS} right, depths in order {order}",
        four.right.iter().filter(|r| **r).count()
    ));
    Ok(four)
}
