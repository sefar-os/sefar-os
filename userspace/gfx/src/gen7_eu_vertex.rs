// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Vertex programs for the same units (docs/gpu-3d-plan.md, step C4).
//!
//! On this card a thread works on two vertices, the first in a register's
//! numbers 0 to 3, the second in 4 to 7 (PRM volume 2 part 1, 3.3). Here
//! each number of a program fills its half of a register, so that all the
//! steps of a pixel program serve unchanged. Only what comes in and what
//! goes out has x, y, z and w beside each other.
//!
//! A program with several ways gets one vertex at a time: its steps do not
//! follow the card's own mask (see the parent), and then nothing else says
//! that a second vertex is not there.
use super::*;

/// The first of the thread's registers with what was fetched for it.
const GIVEN: u8 = 1;
/// The message with the corners: its header, then the four numbers in front
/// of every corner, its place and its groups of four. A thread's last one
/// comes from here on (volume 4 part 3, SEND).
const MESSAGE: u8 = 112;
/// Things of a vertex that are fetched, four numbers each.
pub const MOST_FETCHED: usize = 8;
/// Four numbers and the place in front of `MOST_INPUTS`: as much as there
/// is room for in the card's memory for vertices, where a corner takes the
/// place of what was fetched.
const _: () = assert!(2 + MOST_INPUTS / 4 <= MOST_FETCHED);

const VERTICES: u32 = 6;

pub struct Corners {
    /// `groups`: of numbers for the pixel program.
    pub kernel: Kernel,
    /// Which attribute goes into each of the registers it is given.
    pub fetched: Vec<u32>,
    /// It takes one vertex at a time.
    pub alone: bool,
}

/// Number `part` of both corners in a register of the message.
fn spread(to: u8, part: u32, from: From) -> Done<[u32; 4]> {
    let (file, a, b) = match from {
        // The first and the fifth.
        From::Whole(r, PLAIN) => (1, 0x60_0000 | u32::from(r) << 5, 0),
        From::Bits(v) => (3, 0, v),
        _ => return Err("a number of another shape"),
    };
    Ok([
        MOV | NO_MASK | 1 << 21,
        1 | BITS << 2 | file << 5 | (part * 4) << 16 | u32::from(to) << 21 | 3 << 29,
        a,
        b,
    ])
}

/// The header for both corners or the first `alone`, and the end:
/// `count` registers after the header go to where the card wants them.
/// `wide`: how wide a point is, the last of the four numbers in front.
fn finish(words: &mut Vec<u32>, count: u32, alone: bool, wide: Option<[u32; 4]>) {
    let mut all = Step {
        op: MOV | NO_MASK,
        ask: 0,
        only: 0,
        kinds: [BITS; 3],
        to: MESSAGE,
        a: From::Whole(0, PLAIN),
        b: From::Nothing,
    };
    words.extend(all.words());
    // Which numbers are written: bits 15 to 8, together with the mask of
    // the thread. What was there says where scratch memory would be.
    let which = if alone { 0x0f00 } else { 0xff00 };
    words.extend(one_word(AND, (MESSAGE, 5), (0, 5), 0xff));
    words.extend(one_word(OR, (MESSAGE, 5), (MESSAGE, 5), which));
    (all.to, all.a) = (MESSAGE + 1, From::Bits(0));
    words.extend(all.words());
    if let Some(wide) = wide {
        words.extend(wide);
    }
    let mask = if alone { NO_MASK } else { 0 };
    words.extend([
        SEND | 3 << 21 | VERTICES << 24 | mask,
        0x2000_1fa8,
        0x8d_0000 | u32::from(MESSAGE) << 5,
        1 << 31 | (1 + count) << 25 | 1 << 19 | 1 << 14,
    ]);
}

/// What `links` names of the program's outputs goes on to the pixels.
pub fn compile(p: &Program, links: &[usize]) -> Done<Corners> {
    compile_for(p, links, false, 0)
}
/// `points`: they are as wide as the program says. `groups`: so many come
/// out of it at least, the last ones empty, for what the card fills in.
pub fn compile_for(p: &Program, links: &[usize], points: bool, groups: u32) -> Done<Corners> {
    if !p.textures.is_empty() {
        return Err("a texture for corners");
    }
    if p.kills || p.asks_neighbours() {
        return Err("something only pixels have");
    }
    if links.len() > MOST_INPUTS {
        return Err("too many numbers from the corners");
    }
    let mut p = p.clone();
    let (mut place, mut wide) = (None, None);
    for &(s, r) in &p.special_out {
        match s {
            Special::Position => place = Some(r),
            // How wide a point is counts for points alone.
            Special::PointSize => wide = points.then_some(r),
            Special::Unused => (),
            _ => return Err("something else of a corner"),
        }
    }
    let place = place.ok_or("a vertex program without a position")?;
    for &(s, r) in &p.special_in {
        match s {
            // There is one of each thing.
            Special::InstanceIndex => p.initial.push((r, 0)),
            Special::Unused => (),
            _ => return Err("the number of a vertex"),
        }
    }
    let mut out: Vec<Reg> = (place..place + 4).collect();
    for &n in links {
        out.push(p.outputs.get(n).ok_or("an output that is not there")?.reg);
    }
    let count = out.len();
    out.extend(wide);
    let ports = (0u32..).zip(&out).map(|(n, &reg)| Port {
        location: n / 4,
        component: n % 4,
        reg,
        flat: false,
    });
    p.outputs = ports.collect();
    let shape = Shape::new(&p)?;

    let wanted = p.inputs.iter().filter(|i| shape.wants(&p, i.reg));
    let mut fetched: Vec<u32> = wanted.clone().map(|i| i.location).collect();
    fetched.sort_unstable();
    fetched.dedup();
    if fetched.len() > MOST_FETCHED {
        return Err("too many things of a vertex");
    }
    let start = GIVEN + fetched.len().next_multiple_of(2).max(2) as u8;
    let mut end = MESSAGE;
    let ways = shape.several.then(|| {
        end -= 3;
        [end, end + 1, end + 2]
    });
    let mut given: Vec<Reg> = wanted.clone().map(|i| i.reg).collect();
    given.extend(shape.initial.iter().map(|i| i.0));
    let mut room = Room::new(&p, &shape, &given, ways, start..end)?;
    let w = &mut room.writer;
    if let Some([place, ..]) = ways {
        w.all_started(place);
    }
    for i in wanted {
        let n = fetched.binary_search(&i.location).map_err(|_| "no input")?;
        let to = w.home(i.reg)?;
        let from = From::Square(GIVEN + n as u8, i.component, PLAIN);
        w.put(MOV, 0, BITS, to, from, From::Nothing);
    }
    let mut w = room.carry_out(&p, &shape)?;
    let groups = (links.len().div_ceil(4).max(1) as u32).max(groups);
    if groups > MOST_INPUTS as u32 / 4 {
        return Err("too many numbers from the corners");
    }
    // Always an even number of registers: the memory is written by twos.
    let registers = (2 + groups).next_multiple_of(2);
    for n in 0..(registers - 1) * 4 {
        let from = match out[..count].get(n as usize) {
            Some(&r) => w.from(r)?,
            None => From::Bits(0),
        };
        w.words
            .extend(spread(MESSAGE + 2 + (n / 4) as u8, n % 4, from)?);
    }
    let wide = match wide {
        Some(r) => w.from(r)?,
        None => From::Bits(1f32.to_bits()),
    };
    let wide = spread(MESSAGE + 1, 3, wide)?;
    finish(
        &mut w.words,
        registers,
        ways.is_some(),
        points.then_some(wide),
    );
    Ok(Corners {
        kernel: Kernel {
            words: w.words,
            textures: 0,
            cubes: 0,
            sizes: w.sizes,
            buffers: p.buffers.len() as u32,
            groups,
            sprite: None,
            numbers: GIVEN.into(),
            deep: false,
            kills: false,
            uses: Uses {
                ways: ways.is_some(),
                whole: w.whole,
                functions: w.functions,
                uniforms: !w.views.is_empty(),
                ..Uses::default()
            },
            views: w.views,
        },
        fetched,
        alone: ways.is_some(),
    })
}

/// For corners that are worked out already, `groups` of numbers each: hands
/// the place and those through. If a card gets this wrong it is the stage,
/// not a program.
pub fn hand_through(groups: u32) -> Corners {
    let (fetched, count) = (1 + groups, (2 + groups).next_multiple_of(2));
    let mut words = Vec::new();
    for n in 0..count - 1 {
        let (to, from) = (MESSAGE + 2 + n as u8, From::Whole(GIVEN + n as u8, PLAIN));
        let step = Step {
            op: MOV | NO_MASK,
            ask: 0,
            only: 0,
            kinds: [BITS; 3],
            to,
            a: if n < fetched { from } else { From::Bits(0) },
            b: From::Nothing,
        };
        words.extend(step.words());
    }
    finish(&mut words, count, false, None);
    Corners {
        kernel: Kernel {
            words,
            textures: 0,
            cubes: 0,
            sizes: Vec::new(),
            buffers: 0,
            views: Vec::new(),
            groups,
            sprite: None,
            numbers: GIVEN.into(),
            deep: false,
            kills: false,
            uses: Uses::default(),
        },
        fetched: (0..fetched).collect(),
        alone: false,
    }
}
