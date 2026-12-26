// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The card works the corners out itself (docs/gpu-3d-plan.md, step C4):
//! what a draw needs for that, and a row of pictures when the driver
//! starts, each with one more thing. The first two hand finished corners
//! through, so that a stage that is told wrong is not taken for a program
//! that is wrong. All of it only in a build with SEFAR_GEN7_VERTICES set.
use super::*;
use alloc::boxed::Box;
use sefar_3d::raw_corners;

pub(in super::super) const VERTICES: bool =
    cfg!(test) || option_env!("SEFAR_GEN7_VERTICES").is_some();

/// Who works the corners of a test picture out.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum How {
    /// The CPU, and the card's stage for that is off.
    Finished,
    /// The CPU; a program of the card hands them on.
    Through,
    /// The same, and they lie the other way round: their numbers say which
    /// is which.
    Turned,
    /// The card.
    Own,
}

/// What the card is given beside the pixels' things.
pub(super) struct Work {
    program: eu::vertex::Corners,
    elements: Vec<[u32; 2]>,
    stride: u32,
    pub words: Vec<u32>,
    order: Option<Vec<u32>>,
    uniforms: Vec<Vec<u32>>,
}

/// How the card fetches what `program` is given.
pub(in super::super) fn elements(
    program: &eu::vertex::Corners,
    attributes: &[Attribute],
) -> Vec<[u32; 2]> {
    let given = |l: &u32| attributes.iter().find(|a| a.location == *l);
    let mut all: Vec<_> = program.fetched.iter().map(|l| element(given(l))).collect();
    if all.is_empty() {
        // One there has to be, and the thread has room for it: zeros.
        all.push(element(None));
    }
    all
}

/// The words of a program's uniform buffers.
pub(super) fn numbers(p: &Program, d: &Draw) -> Vec<Vec<u32>> {
    let all = p.buffers.iter().map(|b| {
        let given = d.uniforms.iter().find(|u| u.0 == *b);
        let bytes = given.map_or(&[][..], |u| u.1).as_chunks::<4>().0;
        bytes.iter().map(|b| u32::from_le_bytes(*b)).collect()
    });
    all.collect()
}

impl Work {
    /// Everything as it comes: strips stay strips.
    pub fn as_it_is(p: &Pipeline, d: &Draw, groups: u32) -> Done<Self> {
        let points = d.topology == Topology::Points;
        let program = eu::vertex::compile_for(&p.vertex, &p.links, points, groups)?;
        let words = sefar_3d::words(d.vertices);
        let each = p.stride as usize / 4;
        let own = |from: usize, n: usize| words.get(from * each..(from + n) * each);
        let (words, order) = match d.indices {
            Indices::None { first } => (own(first as usize, d.count as usize), None),
            Indices::U16(all) => {
                let all = all.iter().take(d.count as usize);
                (Some(&words[..]), Some(all.map(|&n| n.into()).collect()))
            }
            Indices::U32(all) => {
                let all = all.iter().take(d.count as usize);
                (Some(&words[..]), Some(all.copied().collect()))
            }
        };
        Ok(Self {
            elements: elements(&program, &p.attributes),
            program,
            stride: p.stride,
            words: words.ok_or("a vertex outside its buffer")?.to_vec(),
            order,
            uniforms: numbers(&p.vertex, d),
        })
    }
    pub fn own(p: &Pipeline, d: &Draw) -> Done<Self> {
        let program = eu::vertex::compile(&p.vertex, &p.links)?;
        let raw = raw_corners(p, d)?;
        Ok(Self {
            elements: elements(&program, &p.attributes),
            program,
            stride: p.stride,
            words: raw.vertices,
            order: Some(raw.order),
            uniforms: numbers(&p.vertex, d),
        })
    }
    /// `corners`: `each` numbers, for a pixel program with `groups`.
    pub fn through(corners: &[u32], each: usize, groups: u32, turned: bool) -> Self {
        let stride = 4 + groups as usize * 4;
        let count = corners.len() / each;
        let place = |n: usize| if turned { count - 1 - n } else { n };
        let words = (0..count).flat_map(|n| {
            let own = &corners[place(n) * each..][..each];
            let own = own.iter().copied().chain(core::iter::repeat(0));
            own.take(stride)
        });
        let four = |n: u32| Attribute {
            location: n,
            offset: n * 16,
            format: Format::Float(4),
        };
        let attributes: Vec<_> = (0..=groups).map(four).collect();
        let program = eu::vertex::hand_through(groups);
        Self {
            elements: elements(&program, &attributes),
            program,
            stride: stride as u32 * 4,
            words: words.collect(),
            order: turned.then(|| (0..count).map(|n| place(n) as u32).collect()),
            uniforms: Vec::new(),
        }
    }
    pub fn uniforms(&self) -> Vec<&[u32]> {
        self.uniforms.iter().map(|n| &n[..]).collect()
    }
    pub fn vertices<'a>(&'a self, uniforms: &'a [&'a [u32]]) -> Vertices<'a> {
        Vertices {
            program: &self.program,
            elements: &self.elements,
            stride: self.stride,
            order: self.order.as_deref(),
            uniforms,
            there: None,
        }
    }
}

/// A vertex program of a test, and vertices that several triangles share.
pub(super) struct Shape {
    pub vertex: Program,
    pub attributes: Vec<Attribute>,
    pub order: Vec<u32>,
}

/// A pixel program for corners: what it works out is a corner's color, and
/// the place comes with the corner.
fn for_corners(p: &Program) -> Program {
    let (mut p, place) = (p.clone(), p.registers);
    p.registers += 4;
    p.inputs.extend((0..4).map(|n| Port {
        location: 1,
        component: n,
        reg: place + n,
        flat: false,
    }));
    p.stage = Stage::Vertex;
    p.special_out = vec![(Special::Position, place)];
    p
}
pub(super) fn attribute(location: u32, offset: u32, format: Format) -> Attribute {
    Attribute {
        location,
        offset,
        format,
    }
}

/// A net over the picture whose corners are worked out by `vertex`, most of
/// them for six triangles.
fn net(name: &'static str, vertex: &Program) -> Test {
    const CELLS: u32 = 12;
    let line = CELLS + 1;
    let corner = |n: u32| {
        let [x, y] = [n % line, n / line].map(|v| v as f32 / CELLS as f32);
        // As with pixels: none may lie just where a program decides.
        let part = |v: f32| 0.0031 + 0.9917 * v;
        let at = |v: f32| (v * 2.0 - 1.0) * 0.913;
        [at(x), at(y), 0.5, 1.0, part(x), part(y), 0.5, 1.0]
    };
    let cell = |n: u32| {
        let n = n / CELLS * line + n % CELLS;
        [n, n + 1, n + line + 1, n, n + line + 1, n + line]
    };
    Test {
        shape: Some(Shape {
            vertex: for_corners(vertex),
            attributes: vec![
                attribute(0, 16, Format::Float(4)),
                attribute(1, 0, Format::Float(4)),
            ],
            order: (0..CELLS * CELLS).flat_map(cell).collect(),
        }),
        uniforms: test_numbers().into(),
        ..plain(name, (0..line * line).map(corner).collect())
    }
}

/// Every way an attribute may come, eight squares.
fn kinds() -> Vec<Test> {
    let four = [Format::Float, Format::Unorm8];
    let all = four.into_iter().flat_map(|f| (1..=4).map(f));
    let square = |(n, format): (u32, Format)| {
        let places = cell(n, 4, 2);
        let corner = |k: usize| {
            let [x, y, _] = places[k];
            let mut c = [x, y, 0.5, 1.0, 0.0, 0.0, 0.0, 0.0];
            for (i, v) in c[4..].iter_mut().enumerate() {
                let any = (n * 16 + k as u32 * 4 + i as u32 + 1).wrapping_mul(0x9e37_79b9);
                *v = match format {
                    Format::Float(_) => (any >> 16) as f32 / 65536.0,
                    // Four bytes, and always a number.
                    Format::Unorm8(_) => f32::from_bits(any & !(1 << 30)),
                };
            }
            c
        };
        let place = if n % 2 == 0 { 3 } else { 4 };
        Test {
            shape: Some(Shape {
                vertex: program(Stage::Vertex, 8, Vec::new(), 8, 4),
                attributes: vec![
                    attribute(0, 0, Format::Float(place)),
                    attribute(1, 16, format),
                ],
                order: vec![0, 1, 2, 2, 1, 3],
            }),
            ..plain("a kind", (0..4).map(corner).collect())
        }
    };
    (0..).zip(all).map(square).collect()
}

/// Between two good triangles some with `odd` for a place.
fn odd_corners(name: &'static str, odd: f32) -> Test {
    let triangle = |x: f32, c: [f32; 4]| {
        [(-0.21, -0.72), (0.23, -0.53), (-0.03, 0.86)]
            .map(|(dx, y)| [x + dx, y, 0.5, 1.0, c[0], c[1], c[2], c[3]])
    };
    let mut all = [
        triangle(-0.71, RED),
        triangle(-0.13, WHITE),
        triangle(0.17, WHITE),
        triangle(0.63, BLUE),
    ];
    (all[1][2][0], all[2][0][3]) = (odd, odd);
    plain(name, all.as_flattened().into())
}

type Draws = Box<dyn Fn(&mut dyn Renderer) -> Result<Vec<u32>, &'static str>>;
struct Row {
    name: &'static str,
    how: How,
    /// Without this one nothing of the rest counts.
    first: bool,
    uses: eu::Uses,
    draw: Draws,
}

fn rows() -> Done<Vec<Row>> {
    let one = |name, how, test: Test| Row {
        name,
        how,
        first: true,
        uses: eu::Uses::default(),
        draw: Box::new(move |by| test.draw(by)),
    };
    let find = |name| {
        let mut all = tests().into_iter();
        all.find(|t| t.name == name).ok_or("no such picture")
    };
    let squares = Set {
        name: "",
        draws: kinds(),
        about: More::default(),
    };
    let mut all = vec![
        one("corners go through", How::Through, find("distance")?),
        one(
            "and by their numbers",
            How::Turned,
            find("what hides what")?,
        ),
        one("a program that copies", How::Own, find("what hides what")?),
        Row {
            draw: Box::new(move |by| squares.draw(by)),
            ..one("what a corner is made of", How::Own, find("distance")?)
        },
        one(
            "a corner that is no number",
            How::Own,
            odd_corners("no number", f32::NAN),
        ),
    ];
    let programs = test_programs();
    for (which, name) in [
        ("sums", "functions of corners"),
        ("whole", "whole numbers of corners"),
        ("ways", "loops and lists of corners"),
        ("given", "uniform numbers of corners"),
    ] {
        let words = programs.iter().find(|p| p.0 == which);
        let words = &words.ok_or("no such program")?.1;
        let p = Program::new(words, Stage::Fragment)?;
        let test = net(name, &p);
        let shape = test.shape.as_ref().ok_or("no shape")?;
        let uses = eu::vertex::compile(&shape.vertex, &[0, 1, 2, 3])?
            .kernel
            .uses;
        all.push(Row {
            first: false,
            uses,
            ..one(name, How::Own, test)
        });
    }
    let [vertex, _] = cube_programs();
    let p = Program::new(&vertex, Stage::Vertex)?;
    let links: Vec<usize> = (0..p.outputs.len()).collect();
    // It needs several ways and uniform numbers, the last one all.
    let cube = Row {
        name: "the cube with its own corners",
        how: How::Own,
        first: false,
        uses: eu::vertex::compile(&p, &links)?.kernel.uses,
        draw: Box::new(|by| cube(by, cube_programs())),
    };
    all.insert(all.len() - 1, cube);
    Ok(all)
}

impl Engine {
    /// Whether the card runs vertex programs right, and what they may use.
    /// None: not at all.
    pub(super) fn corners<D: Io>(
        &mut self,
        io: &mut D,
        say: &mut dyn FnMut(Arguments),
    ) -> Done<Option<eu::Uses>> {
        let none = eu::Uses::default();
        let (mut right, mut wrong, mut stops) = (none, none, none);
        let (rows, mut good) = (rows()?, 0);
        let all = rows.len();
        for (n, row) in (1..).zip(&rows) {
            let (name, uses) = (row.name, row.uses);
            if let Some(what) = uses.beyond(stops.not()) {
                say(format_args!(
                    "corners {n}/{all} {name}: not tried, it has {what}"
                ));
                continue;
            }
            let start = io.now();
            let cpu = (row.draw)(&mut Reference)?;
            let slow = io.now().wrapping_sub(start);
            let done = self.corners_of(io, row.how, &*row.draw);
            let m = match done {
                Ok((card, us)) => {
                    let m = Match::new(&card, &cpu, SIDE as usize);
                    say(format_args!(
                        "corners {n}/{all} {name}: {} (worst {}, moved {}, wrong {} {:x?}), card {us} us, CPU {slow} us",
                        if m.good() { "right" } else { "WRONG" },
                        m.worst,
                        m.moved,
                        m.wrong,
                        m.first
                    ));
                    m.good()
                }
                Err(why) => {
                    say(format_args!("corners {n}/{all} {name}: FAILED, {why}"));
                    self.start_again(io)?;
                    if row.first {
                        return Ok(None);
                    }
                    stops = uses.blame(right, stops);
                    wrong = wrong.either(stops);
                    continue;
                }
            };
            good += usize::from(m);
            match m {
                true => right = right.either(uses),
                false if row.first => return Ok(None),
                false => wrong = uses.blame(right, wrong),
            }
        }
        // What the card makes of such a corner is its own business, as long
        // as it goes on.
        let far = odd_corners("no end", f32::INFINITY);
        let cpu = far.draw(&mut Reference)?;
        match self.corners_of(io, How::Own, &|by| far.draw(by)) {
            Ok((card, _)) => {
                let m = Match::new(&card, &cpu, SIDE as usize);
                say(format_args!(
                    "corners, only told: one without end: {} pixels of others",
                    m.wrong + m.moved
                ));
            }
            Err(why) => {
                say(format_args!("corners: one without end: FAILED, {why}"));
                self.start_again(io)?;
                return Ok(None);
            }
        }
        say(format_args!("corners: {good} of {all} right"));
        Ok(Some(right.both(wrong.not())))
    }

    fn corners_of<D: Io>(&mut self, io: &mut D, how: How, draw: &Drawing) -> Done<(Vec<u32>, u64)> {
        let near = self.near;
        let mut by = Trial {
            engine: self,
            io,
            flat: false,
            near,
            turned: false,
            all_stay: false,
            closer: 0,
            how,
            kept: None,
            drew: 0,
        };
        draw(&mut by).map(|card| (card, by.drew))
    }

    /// As in `programs`: not the desktop's fault.
    pub(super) fn start_again(&mut self, io: &mut impl Io) -> Done {
        let before = self.restarts;
        self.recover(io, DRAW)?;
        self.restarts = before;
        Ok(())
    }
}
