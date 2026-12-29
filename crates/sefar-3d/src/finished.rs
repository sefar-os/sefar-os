// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Corners that the processor has worked out, for a card that then only
//! draws them: a vertex program that looks at pictures, which no driver
//! takes, is run here, and the card gets one that hands on what it is given.
use super::{Attribute, Draw, Format, Pipeline, Topology, raster};
use alloc::vec::Vec;

/// A draw whose vertex program is done.
pub struct Finished {
    /// Hands on what it is given: SPIR-V.
    pub program: Vec<u32>,
    pub stride: u32,
    pub attributes: Vec<Attribute>,
    /// For the pixel program as it was.
    pub links: Vec<usize>,
    pub vertices: Vec<u32>,
    pub order: Vec<u32>,
}

/// The vertex program's work, its textures and uniforms in `d`.
pub fn finish(p: &Pipeline, d: &Draw) -> Result<Finished, &'static str> {
    // What a pixel asks for beyond its inputs comes from the card itself.
    let groups = p.links.len().div_ceil(4) as u32;
    let points = d.topology == Topology::Points;
    let (order, corners) = raster::finished(p, d)?;
    let each = 4 + groups as usize * 4 + if points { 4 } else { 0 };
    let mut vertices = Vec::with_capacity(corners.len() * each);
    for c in &corners {
        let from = vertices.len();
        vertices.extend(c[..4].iter().map(|v| v.to_bits()));
        vertices.extend(p.links.iter().map(|link| c[4 + link].to_bits()));
        if points {
            vertices.resize(from + 4 + groups as usize * 4, 0);
            vertices.push(c[4 + p.vertex.outputs.len()].to_bits());
        }
        vertices.resize(from + each, 0);
    }
    let all = 0..each as u32 / 4;
    Ok(Finished {
        program: passing(groups, points),
        stride: each as u32 * 4,
        attributes: all
            .map(|n| Attribute {
                location: n,
                offset: n * 16,
                format: Format::Float(4),
            })
            .collect(),
        links: (0..p.links.len()).collect(),
        vertices,
        order,
    })
}

/// Four numbers at each location from 0 on: the place, then `groups` that
/// go out at the locations from 0 on, then, for points, how wide it is.
fn passing(groups: u32, points: bool) -> Vec<u32> {
    // Names: types first, then the variables, then what is read.
    const VOID: u32 = 1;
    const NOTHING: u32 = 2; // a function of nothing
    const FLOAT: u32 = 3;
    const FOUR: u32 = 4;
    const IN: u32 = 5;
    const OUT: u32 = 6;
    const OUT_ONE: u32 = 7;
    const MAIN: u32 = 8;
    const START: u32 = 9;
    const WIDE: u32 = 10;
    const WIDTH: u32 = 11;
    const FIRST: u32 = 12;
    let inputs = 1 + groups + u32::from(points);
    let given = |n: u32| FIRST + n;
    // The place, then the groups.
    let taken = |n: u32| FIRST + inputs + n;
    let read = |n: u32| FIRST + inputs + 1 + groups + n;

    let mut all = Vec::new();
    all.extend([0x0723_0203, 0x0001_0000, 0, read(inputs), 0]);
    let mut say = |op: u32, words: &[u32]| {
        all.push((words.len() as u32 + 1) << 16 | op);
        all.extend(words);
    };
    say(17, &[1]); // Shader
    say(14, &[0, 1]); // logical addresses, GLSL's memory
    let mut entry: Vec<u32> = [0, MAIN, u32::from_le_bytes(*b"main"), 0].into();
    entry.extend((0..inputs).map(given));
    entry.extend((0..=groups).map(taken));
    entry.extend(points.then_some(WIDE));
    say(15, &entry);
    for n in 0..inputs {
        say(71, &[given(n), 30, n]); // its location
    }
    say(71, &[taken(0), 11, 0]); // gl_Position
    for n in 0..groups {
        say(71, &[taken(1 + n), 30, n]);
    }
    if points {
        say(71, &[WIDE, 11, 1]); // gl_PointSize
    }
    say(19, &[VOID]);
    say(33, &[NOTHING, VOID]);
    say(22, &[FLOAT, 32]);
    say(23, &[FOUR, FLOAT, 4]);
    say(32, &[IN, 1, FOUR]);
    say(32, &[OUT, 3, FOUR]);
    say(32, &[OUT_ONE, 3, FLOAT]);
    for n in 0..inputs {
        say(59, &[IN, given(n), 1]);
    }
    for n in 0..=groups {
        say(59, &[OUT, taken(n), 3]);
    }
    if points {
        say(59, &[OUT_ONE, WIDE, 3]);
    }
    say(54, &[VOID, MAIN, 0, NOTHING]);
    say(248, &[START]);
    for n in 0..inputs {
        say(61, &[FOUR, read(n), given(n)]);
    }
    for n in 0..=groups {
        say(62, &[taken(n), read(n)]);
    }
    if points {
        say(81, &[FLOAT, WIDTH, read(inputs - 1), 0]);
        say(62, &[WIDE, WIDTH]);
    }
    say(253, &[]);
    say(56, &[]);
    all
}

/// A pixel program that puts `count` pictures together, each as much as the
/// next: what they have in common at the place that comes in first at
/// location 0. For samples that become one picture, and for plain copies.
pub fn together(count: u32) -> Vec<u32> {
    const VOID: u32 = 1;
    const NOTHING: u32 = 2; // a function of nothing
    const FLOAT: u32 = 3;
    const TWO: u32 = 4;
    const FOUR: u32 = 5;
    const PICTURE: u32 = 6;
    const LOOKED: u32 = 7;
    const GIVEN: u32 = 8;
    const IN: u32 = 9;
    const OUT: u32 = 10;
    const PART: u32 = 11;
    const MAIN: u32 = 12;
    const START: u32 = 13;
    const FROM: u32 = 14;
    const TO: u32 = 15;
    const PLACE: u32 = 16;
    const WHERE: u32 = 17;
    const FIRST: u32 = 18;
    let picture = |n: u32| FIRST + n;
    let (held, texel, sum) = (
        |n: u32| FIRST + count + n,
        |n: u32| FIRST + 2 * count + n,
        |n: u32| FIRST + 3 * count + n,
    );
    let end = FIRST + 4 * count;

    let mut all = Vec::new();
    all.extend([0x0723_0203, 0x0001_0000, 0, end + 1, 0]);
    let mut say = |op: u32, words: &[u32]| {
        all.push((words.len() as u32 + 1) << 16 | op);
        all.extend(words);
    };
    say(17, &[1]); // Shader
    say(14, &[0, 1]); // logical addresses, GLSL's memory
    let name = u32::from_le_bytes(*b"main");
    say(15, &[4, MAIN, name, 0, FROM, TO]);
    say(16, &[MAIN, 7]); // counted from above
    say(71, &[FROM, 30, 0]);
    say(71, &[TO, 30, 0]);
    for n in 0..count {
        say(71, &[picture(n), 34, 0]); // set, and binding in it
        say(71, &[picture(n), 33, n]);
    }
    say(19, &[VOID]);
    say(33, &[NOTHING, VOID]);
    say(22, &[FLOAT, 32]);
    say(23, &[TWO, FLOAT, 2]);
    say(23, &[FOUR, FLOAT, 4]);
    say(25, &[PICTURE, FLOAT, 1, 0, 0, 0, 1, 0]); // 2D, looked at
    say(27, &[LOOKED, PICTURE]);
    say(32, &[GIVEN, 0, LOOKED]);
    say(32, &[IN, 1, FOUR]);
    say(32, &[OUT, 3, FOUR]);
    say(43, &[FLOAT, PART, (1.0 / count as f32).to_bits()]);
    say(59, &[IN, FROM, 1]);
    say(59, &[OUT, TO, 3]);
    for n in 0..count {
        say(59, &[GIVEN, picture(n), 0]);
    }
    say(54, &[VOID, MAIN, 0, NOTHING]);
    say(248, &[START]);
    say(61, &[FOUR, PLACE, FROM]);
    say(79, &[TWO, WHERE, PLACE, PLACE, 0, 1]);
    for n in 0..count {
        say(61, &[LOOKED, held(n), picture(n)]);
        say(87, &[FOUR, texel(n), held(n), WHERE]);
    }
    let mut now = texel(0);
    for n in 1..count {
        say(129, &[FOUR, sum(n), now, texel(n)]);
        now = sum(n);
    }
    if count > 1 {
        say(142, &[FOUR, end, now, PART]);
        now = end;
    }
    say(62, &[TO, now]);
    say(253, &[]);
    say(56, &[]);
    all
}
