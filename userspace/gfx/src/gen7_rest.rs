// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a page's WebGL has beside programs, textures and triangles
//! (docs/webgl-card-plan.md, step D-3): stencils, depths that stay from draw
//! to draw, are moved or looked at, strips, lines and points. Each with
//! pictures at the start, compared with the CPU's, colors, depths and
//! stencils alike; what comes out wrong is not used.
//!
//! Where depths and stencils lie in memory is as the manual says, but for
//! what it leaves open, and that is found out here.
use super::*;

#[path = "gen7_four.rs"]
pub mod four;

/// How they lie: what the manual does not say of this machine.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tiles {
    /// Bit 6 of an address changes with bit 9: the firmware's choice.
    pub turned: bool,
    /// The card wants to hear half of a line of stencils.
    pub half: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rest {
    pub tiles: Tiles,
    /// Which of [`NAMES`] are right.
    pub right: [bool; ROWS],
    /// With four samples a pixel.
    pub four: four::Four,
}
impl Rest {
    pub fn any(&self) -> bool {
        self.right.contains(&true)
    }
}
const ROWS: usize = 9;
pub const DEPTHS_STAY: usize = 0;
pub const STENCILS: usize = 1;
pub const RANGE: usize = 2;
pub const GIVEN_COLORS: usize = 3;
pub const MOVED: usize = 4;
pub const STRIPS: usize = 5;
pub const LINES: usize = 6;
pub const POINTS: usize = 7;
pub const LOOKS: usize = 8;
pub const NAMES: [&str; ROWS] = [
    "depths that stay",
    "stencils",
    "a range of depths",
    "a color that is given",
    "depths that are moved",
    "strips and fans",
    "lines",
    "points",
    "looking at depths",
];

impl<D: Io> Trial<'_, D> {
    pub(super) fn draw_kept(
        &mut self,
        p: &Pipeline,
        d: &Draw,
        to: &mut Target,
        kept: Tiles,
    ) -> Result<Drawn, &'static str> {
        if (to.width, to.height, to.pitch) != (SIDE, SIDE, SIDE) || to.color.len() < PIXELS {
            return Err("a picture of this size");
        }
        let Some(part) = wire::reach(d, SIDE, SIDE) else {
            return Ok(Drawn::default());
        };
        let mut kernel = eu::compile_for(&p.pixel, p.pixel.small_ones(d.textures))?;
        if d.topology != Topology::Points {
            // Nothing certain, but there.
            kernel.sprite = None;
        }
        let work = Work::as_it_is(p, d, kernel.groups)?;
        let mut textures = Vec::new();
        let mut page = 0;
        for binding in &p.pixel.textures {
            let given = d.textures.iter().find(|t| t.0 == *binding);
            let from = given.ok_or("a texture that was not given")?.1;
            let at = Stored::new(&from, (TEXELS + page) * 1024);
            let words = match from.look.depth {
                true => depths_in_tiles(&from, kept.turned),
                false => {
                    let line = |n: u32| {
                        let l = &from.texels[(n * from.pitch) as usize..];
                        let own = l[..at.layout().wide() as usize].iter().copied();
                        own.chain(core::iter::repeat(0)).take(at.pitch() as usize)
                    };
                    (0..at.layout().lines()).flat_map(line).collect()
                }
            };
            page += words.len().div_ceil(1024);
            if page > TEXEL_PAGES {
                return Err("textures this large");
            }
            fill(self.io, at.at / 1024, words.into_iter());
            textures.push((OWN + at.at as u32 * 4, at));
        }
        let given = numbers(&p.pixel, d);
        let uniforms: Vec<&[u32]> = given.iter().map(|n| &n[..]).collect();
        let more = work.uniforms();
        let (pitch, lines) = tiles::stencils(SIDE, SIDE);
        let told = if kept.half { pitch } else { pitch * 2 };
        let place = Place {
            stencils: Some((OWN + super::STENCILS as u32 * PAGE, told)),
            ..PLACE
        };
        let picture = Picture {
            place,
            state: &p.state,
            live: d.live,
            topology: d.topology,
            depth: p.state.depth.map(|d| (d, None)),
            kernel: &kernel,
            each: 4,
            corners: &work.words,
            vertices: Some(work.vertices(&more)),
            textures: &textures,
            uniforms: &uniforms,
            turned: false,
            flat: false,
            near: self.near,
            crew: Crew::FEW,
            part: Some(part),
        };
        let count = picture.prepare(self.io)?;
        fill(self.io, COLORS, to.color[..PIXELS].iter().copied());
        let depths = to.depth.as_deref_mut().ok_or("no depths")?;
        let stencils = to.stencil.as_deref_mut().ok_or("no stencils")?;
        let places = || (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
        let deep = tiles::depths(SIDE, SIDE).0;
        let depth_at = |(x, y)| tiles::depth_at(x, y, deep, kept.turned);
        let stencil_at = |(x, y)| tiles::stencil_at(x, y, pitch, kept.turned);
        let mut words = vec![0; deep as usize / 4 * (SIDE as usize).next_multiple_of(32)];
        for (at, v) in places().zip(depths.iter()) {
            words[depth_at(at)] = v.to_bits();
        }
        fill(self.io, DEPTHS, words.into_iter());
        let mut words = vec![0; (pitch * lines) as usize / 4];
        for (at, v) in places().zip(stencils.iter()) {
            let n = stencil_at(at);
            words[n / 4] |= u32::from(*v) << (n % 4 * 8);
        }
        fill(self.io, super::STENCILS, words.into_iter());

        let (serial, ahead) = (self.engine.next()?, self.engine.ahead);
        let start = self.io.now();
        awake(self.io, |io| {
            may_draw(io)?;
            let words = picture.put(io, ahead, serial);
            DRAW.run(io, words, serial, &mut Stages::default())
        })?;
        self.drew += self.io.now().wrapping_sub(start);
        let load = |first: usize, n: usize| self.io.load(first + n / 1024, n % 1024);
        for (n, v) in to.color[..PIXELS].iter_mut().enumerate() {
            *v = load(COLORS, n);
        }
        for (at, v) in places().zip(depths) {
            *v = f32::from_bits(load(DEPTHS, depth_at(at)));
        }
        for (at, v) in places().zip(stencils) {
            let n = stencil_at(at);
            *v = (load(super::STENCILS, n / 4) >> (n % 4 * 8)) as u8;
        }
        Ok(Drawn {
            triangles: count,
            pixels: 0,
        })
    }
}

fn depths_in_tiles(t: &Texture, turned: bool) -> Vec<u32> {
    let (pitch, lines) = tiles::depths(t.width, t.height);
    let mut words = vec![0; (pitch * lines / 4) as usize];
    for (x, y) in (0..t.height).flat_map(|y| (0..t.width).map(move |x| (x, y))) {
        words[tiles::depth_at(x, y, pitch, turned)] = t.texels[(y * t.pitch + x) as usize];
    }
    words
}

pub(in super::super) struct Row {
    pub draws: Vec<Test>,
    /// What it cannot do without.
    needs: &'static [usize],
}
impl Row {
    /// Three pictures one below the other: colors, depths, stencils.
    pub fn draw(&self, by: &mut dyn Renderer) -> Result<(Vec<u32>, Vec<f32>), &'static str> {
        let mut color = smooth(SIDE, SIDE);
        let (mut depth, mut stencil) = (vec![1.0; PIXELS], vec![0; PIXELS]);
        for t in &self.draws {
            let mut to = Target {
                width: SIDE,
                height: SIDE,
                pitch: SIDE,
                color: &mut color,
                depth: Some(&mut depth),
                stencil: Some(&mut stencil),
            };
            t.draw_on(by, &mut to)?;
        }
        color.extend(depth.iter().map(|v| {
            let v = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            v * 0x0101_0101
        }));
        // Neighbours far apart: none may be one off.
        color.extend(stencil.iter().map(|v| u32::from(v.wrapping_mul(37))));
        Ok((color, depth))
    }
}

/// Four corners with their depths and colors, two triangles.
fn leaning(at: [[f32; 3]; 4], z: [f32; 4], colors: [[f32; 4]; 4]) -> Corners {
    let corner = |n: usize| {
        let ([x, y, _], c) = (at[n], colors[n]);
        [x, y, z[n], 1.0, c[0], c[1], c[2], c[3]]
    };
    [0, 1, 2, 2, 1, 3].map(corner).into()
}
fn one(at: [[f32; 3]; 4], z: f32, color: [f32; 4]) -> Corners {
    leaning(at, [z; 4], [color; 4])
}
fn always(test: Compare, write: bool) -> Option<Depth> {
    Some(Depth { test, write })
}
const KEEP: Stencil = Stencil {
    test: Compare::Always,
    fail: Change::Keep,
    behind: Change::Keep,
    pass: Change::Keep,
};
fn marking(both: [Stencil; 2], marks: [Marks; 2], corners: Corners) -> Test {
    Test {
        state: State {
            stencil: Some(both),
            ..State::default()
        },
        live: Live {
            marks,
            ..Live::default()
        },
        ..plain("", corners)
    }
}
fn all(value: u8) -> Marks {
    Marks {
        read: 255,
        write: 255,
        value,
    }
}

fn stencils() -> Vec<Test> {
    use {Change::*, Compare::*};
    let mut draws = Vec::new();
    let replace = Stencil {
        pass: Replace,
        ..KEEP
    };
    // A value in each of eight columns, over all lines.
    let values = [0u8, 1, 5, 200, 255, 128, 7, 90];
    for (n, v) in (0..).zip(values) {
        draws.push(marking(
            [replace; 2],
            [all(v); 2],
            one(cell(n, 8, 1), 0.5, RED),
        ));
    }
    let row = |n: u32, z| {
        let (first, last) = (cell(n * 8, 8, 24), cell(n * 8 + 7, 8, 24));
        let at = [first[0], last[1], first[2], last[3]];
        move |c| one(at, z, c)
    };
    // What each change makes of them.
    let changes = [Keep, Zero, Replace, Up, Down, Invert, UpAround, DownAround];
    for (n, pass) in (0..).zip(changes) {
        let how = Stencil { pass, ..KEEP };
        draws.push(marking([how; 2], [all(77); 2], row(n, 0.5)(GREEN)));
    }
    // Which of them pass: the number given is on the left.
    let tests = [
        Never,
        Less,
        Equal,
        LessEqual,
        Greater,
        NotEqual,
        GreaterEqual,
        Always,
    ];
    for (n, test) in (8..).zip(tests) {
        let how = Stencil {
            test,
            fail: Invert,
            ..KEEP
        };
        draws.push(marking([how; 2], [all(90); 2], row(n, 0.5)(BLUE)));
    }
    // Some bits only.
    let some = Marks {
        read: 0x0f,
        write: 0x3c,
        value: 0xa5,
    };
    let how = Stencil {
        test: Equal,
        fail: Invert,
        ..replace
    };
    draws.push(marking([how; 2], [some; 2], row(16, 0.5)(WHITE)));
    // Behind what is there, and in front.
    let deep = |z, test, how: Stencil, line| {
        let mut t = marking([how; 2], [all(33); 2], row(line, z)(WHITE));
        t.state.depth = always(test, true);
        t
    };
    draws.push(deep(0.4, Always, KEEP, 17));
    let how = Stencil {
        behind: Up,
        pass: Invert,
        ..KEEP
    };
    draws.push(deep(0.6, Less, how, 17));
    draws.push(deep(0.3, Less, how, 18));
    // The two faces, each its own way: every second triangle is turned.
    let mut both = Corners::new();
    for n in 0..8 {
        let at = cell(19 * 8 + n, 8, 24);
        let mut c = one(at, 0.5, GREEN);
        if n % 2 == 0 {
            c.swap(1, 2);
            c.swap(4, 5);
        }
        both.extend(c);
    }
    let front = Stencil {
        test: Less,
        fail: Zero,
        ..replace
    };
    let back = Stencil {
        test: Greater,
        fail: Down,
        pass: UpAround,
        ..KEEP
    };
    let marks = [
        all(6),
        Marks {
            read: 0x7f,
            write: 0xf7,
            value: 100,
        },
    ];
    for (line, against) in [(0, true), (1, false)] {
        let down = 2.0 / 24.0 * line as f32;
        let mut c = both.clone();
        c.iter_mut().for_each(|c| c[1] += down);
        let mut t = marking([front, back], marks, c);
        t.state.front_against_clock = against;
        draws.push(t);
    }
    draws
}

fn stay() -> Vec<Test> {
    let shape = |z: [f32; 4], turn: usize, color, test, write| {
        let at = cell(0, 1, 1);
        let at = [0, 1, 2, 3].map(|n| at[n ^ turn]);
        Test {
            state: State {
                depth: always(test, write),
                ..State::default()
            },
            ..plain("", leaning(at, z, [color; 4]))
        }
    };
    vec![
        shape([0.1, 0.35, 0.6, 0.9], 0, RED, Compare::Always, true),
        shape([0.11, 0.37, 0.63, 0.83], 1, GREEN, Compare::Less, true),
        shape([0.2, 0.3, 0.55, 0.7], 3, BLUE, Compare::Greater, false),
        shape([0.4, 0.45, 0.43, 0.41], 0, WHITE, Compare::Less, true),
    ]
}

fn ranges() -> Vec<Test> {
    let ranges = [[0.25, 0.75], [0.8, 0.3], [0.0, 0.0], [0.5, 1.0]];
    let one = |(n, depths): (u32, [f32; 2])| {
        let mut t = plain(
            "",
            leaning(
                cell(n, 2, 2),
                [0.02, 0.4, 0.6, 0.97],
                [RED, GREEN, BLUE, WHITE],
            ),
        );
        t.state.depth = always(Compare::LessEqual, true);
        t.live.depths = depths;
        t
    };
    (0..).zip(ranges).map(one).collect()
}

fn given() -> Vec<Test> {
    use Factor::*;
    let ways = [
        (Given, LessGiven),
        (GivenAlpha, LessGivenAlpha),
        (LessGiven, GivenAlpha),
        (LessGivenAlpha, Given),
        (Room, One),
        (One, Given),
    ];
    let one = |(n, (a, b)): (u32, (Factor, Factor))| {
        let mut t = plain(
            "",
            leaning(cell(n, 3, 2), [0.5; 4], [RED, GREEN, BLUE, WHITE]),
        );
        let (color, alpha) = ((a, Sum::Add, b), (b, Sum::Add, a));
        t.state.blend = Some(Blend { color, alpha });
        t.live.mix = [0.3, 0.8, 0.1, 0.6];
        t
    };
    (0..).zip(ways).map(one).collect()
}

/// `across`: so many pixels wide is one of its walls.
fn moved(across: f32) -> Vec<Test> {
    // Over a wall another as far as told, which is seen if it is moved far
    // enough: steps alone, slopes alone, and larger steps.
    let ways = [
        (1000.0, 0.0, 0.0, 0.00003),
        (1000.0, 0.0, 0.0, 0.0001),
        (-600.0, 0.0, 0.0, -0.00002),
        (0.0, 1.5, 0.0, 0.0015),
        (0.0, 1.5, 0.0, 0.0005),
        (0.0, -2.0, 0.0, -0.001),
        (3.0, 0.0, 1.0 / 65536.0, 0.00003),
        (3.0, 0.0, 1.0 / 65536.0, 0.00006),
    ];
    let mut draws = Vec::new();
    for (n, (steps, slope, least, far)) in (0..).zip(ways) {
        let at = cell(n, 4, 2);
        // The depth goes on by 0.0008 from pixel to pixel.
        let rise = if slope == 0.0 { 0.0 } else { 0.0008 * across };
        let z = [0.6, 0.6 + rise, 0.6, 0.6 + rise];
        let mut wall = plain("", leaning(at, z, [RED; 4]));
        wall.state.depth = always(Compare::Always, true);
        let mut over = plain("", leaning(at, z.map(|z| z - far), [GREEN; 4]));
        over.state.depth = always(Compare::GreaterEqual, true);
        over.live.offset = Offset {
            steps,
            slope,
            least,
        };
        draws.extend([wall, over]);
    }
    draws
}

fn strips() -> Vec<Test> {
    let mut draws = Vec::new();
    let colors = [RED, GREEN, BLUE, WHITE, [0.8, 0.6, 0.1, 0.9]];
    let corner = |x: f32, y: f32, n: usize| {
        let c = colors[n % 5];
        [x, y, 0.5, 1.0, c[0], c[1], c[2], c[3]]
    };
    let strip: Corners = (0..6)
        .map(|n| {
            let up = if n % 2 == 0 { -0.9513 } else { -0.5871 };
            corner(-0.9017 + 0.3527 * n as f32, up + 0.0213 * n as f32, n)
        })
        .collect();
    let fan: Corners = (0..8)
        .map(|n| match n {
            0 => corner(-0.4513, 0.4711, 0),
            _ => {
                let (s, c) = sefar_3d::sin_cos(0.31 + n as f32 * 0.87);
                corner(-0.4513 + 0.4307 * c, 0.4711 + 0.4409 * s, n)
            }
        })
        .collect();
    for cull in [Cull::Back, Cull::None] {
        for (topology, corners) in [(Topology::Strip, &strip), (Topology::Fan, &fan)] {
            let mut t = plain("", corners.clone());
            t.topology = topology;
            t.state.cull = cull;
            // Beside each other: where two edges cross, a pixel of one
            // more or less would look like a mistake.
            let left = if cull == Cull::None { 0.5 } else { -0.5 };
            t.corners.iter_mut().for_each(|c| c[0] = c[0] * 0.48 + left);
            draws.push(t);
        }
    }
    // By their numbers.
    draws.push(Test {
        shape: Some(Shape {
            vertex: program(Stage::Vertex, 8, Vec::new(), 8, 4),
            attributes: vec![
                attribute(0, 0, Format::Float(4)),
                attribute(1, 16, Format::Float(4)),
            ],
            order: vec![1, 0, 3, 2, 5, 4],
        }),
        topology: Topology::Strip,
        ..plain(
            "",
            strip
                .iter()
                .map(|c| {
                    let mut c = *c;
                    c[1] += 0.4771;
                    c
                })
                .collect(),
        )
    });
    draws
}

fn lines() -> Vec<Test> {
    let corner = |x: f32, y: f32, c: [f32; 4]| [x, y, 0.5, 1.0, c[0], c[1], c[2], c[3]];
    let mut star = Corners::new();
    for n in 0..23 {
        let (s, c) = sefar_3d::sin_cos(0.113 + n as f32 * 0.2731);
        star.push(corner(0.3517 + 0.061 * c, -0.3173 + 0.057 * s, RED));
        star.push(corner(0.3517 + 0.5871 * c, -0.3173 + 0.6113 * s, GREEN));
    }
    let way = (0..17).map(|n| {
        let x = -0.9317 + 0.1141 * n as f32;
        let y = 0.6713 + [0.0, 0.2317, 0.0713, -0.1931, 0.1171][n % 5];
        corner(x, y, [RED, BLUE, WHITE][n % 3])
    });
    let mut list = plain("", star);
    list.topology = Topology::Lines;
    let mut strip = plain("", way.collect());
    strip.topology = Topology::LineStrip;
    // One that begins and ends outside, in a part of the picture.
    let mut cut = plain(
        "",
        vec![corner(-3.013, -1.771, RED), corner(2.717, 1.913, BLUE)],
    );
    cut.topology = Topology::Lines;
    cut.scissor = Some((21, 13, 170, 190));
    vec![list, strip, cut]
}

/// Eight points: where, and how wide.
type Squares = [(f32, f32, f32); 8];
/// The card keeps eighths of a pixel of a width and drops the rest (3DSTATE_SF,
/// Point Width, U8.3): asked for 2.7, a Samsung NP350V5C's drew 2.625, as
/// right as can be, and was called wrong for it. So only eighths here.
const SQUARES: Squares = [
    (-0.7113, -0.6917, 1.0),
    (-0.4717, -0.7123, 2.625),
    (-0.1171, -0.6733, 7.25),
    (0.4313, -0.5179, 64.125),
    (-0.4719, 0.3917, 120.875),
    // Its middle lies outside.
    (1.0713, 0.7171, 77.625),
    // Less than there is: one pixel.
    (0.3719, 0.6113, 0.2),
    (0.5171, 0.6119, 12.5),
];

pub(in super::super) fn points(sizes: Squares) -> Done<Vec<Test>> {
    let words = sefar_3d::point_programs();
    let vertex = Program::new(&words[0], Stage::Vertex)?;
    let pixel = Program::new(&words[1], Stage::Fragment)?;
    let corner = |(x, y, size): (f32, f32, f32)| [x, y, 0.5, 1.0, 0.2, 0.4, 0.7, size];
    let shape = |vertex: &Program| {
        Some(Shape {
            vertex: vertex.clone(),
            attributes: vec![
                attribute(0, 0, Format::Float(4)),
                attribute(1, 16, Format::Float(4)),
            ],
            order: (0..8).collect(),
        })
    };
    let mut squares = plain("", sizes.map(corner).into());
    squares.shape = shape(&vertex);
    squares.pixel = pixel;
    squares.words = words;
    squares.topology = Topology::Points;
    // One pixel each, if nobody says how wide.
    let mut small = plain(
        "",
        (0..8)
            .map(|n| corner((-0.817 + 0.2113 * n as f32, 0.9117, 0.6)))
            .collect(),
    );
    small.topology = Topology::Points;
    Ok(vec![squares, small])
}

fn looks() -> Vec<Test> {
    // Not a tile wide, more than one high.
    let (w, h) = (52, 37);
    let texels: Vec<u32> = (0..w * h)
        .map(|n| {
            let (a, b) = (hill(n % w, w), hill(n / w, h));
            ((a + b * 2) as f32 / 768.0).to_bits()
        })
        .collect();
    let seen = |linear| {
        one_level(
            w,
            h,
            texels.clone(),
            Look {
                depth: true,
                ..look(linear, [Wrap::Clamp; 2])
            },
        )
    };
    vec![wall("", 0.0, 1.0, vec![seen(false)], false)]
}

/// Three corners that are there, and more that are not.
pub(in super::super) fn far_numbers() -> Test {
    let mut t = plain("", one(cell(0, 1, 1), 0.5, RED));
    let [vertex, pixel, _] = sefar_3d::plain_programs();
    t.words = [vertex, pixel];
    t.shape = Some(Shape {
        vertex: program(Stage::Vertex, 8, Vec::new(), 8, 4),
        attributes: vec![
            attribute(0, 0, Format::Float(4)),
            attribute(1, 16, Format::Float(4)),
        ],
        order: vec![
            0,
            1,
            2,
            0,
            77,
            0x7fff_ffff,
            u32::MAX,
            u32::MAX - 6,
            0x0800_0001,
        ],
    });
    t
}

pub(in super::super) fn rows() -> Done<[Row; ROWS]> {
    let [vertex, pixel, look] = sefar_3d::plain_programs();
    let row = |mut draws: Vec<Test>, needs| {
        for t in draws.iter_mut().filter(|t| t.words[0].is_empty()) {
            let pixel = if t.textures.is_empty() { &pixel } else { &look };
            t.words = [&vertex, pixel].map(Vec::clone);
        }
        Row { draws, needs }
    };
    Ok([
        row(stay(), &[]),
        row(stencils(), &[DEPTHS_STAY]),
        row(ranges(), &[DEPTHS_STAY]),
        row(given(), &[]),
        row(moved(54.84), &[DEPTHS_STAY]),
        row(strips(), &[]),
        row(lines(), &[]),
        row(points(SQUARES)?, &[]),
        row(looks(), &[DEPTHS_STAY]),
    ])
}

impl Engine {
    /// The pictures of all that. What stops the engine ends them: the rest
    /// is not used then.
    pub(super) fn rest<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) -> Done<Rest> {
        let (rows, near) = (rows()?, self.near);
        let mut found = Rest::default();
        for (n, row) in rows.iter().enumerate() {
            let name = NAMES[n];
            if let Some(lacks) = row.needs.iter().find(|&&n| !found.right[n]) {
                say(format_args!(
                    "rest {}/{ROWS} {name}: not tried, it needs {}",
                    n + 1,
                    NAMES[*lacks]
                ));
                continue;
            }
            let start = io.now();
            let (cpu, deep) = row.draw(&mut Reference)?;
            let slow = io.now().wrapping_sub(start);
            // The first two rows find out what the manual leaves open.
            let other = match n {
                DEPTHS_STAY => Tiles {
                    turned: true,
                    ..found.tiles
                },
                STENCILS => Tiles {
                    half: true,
                    ..found.tiles
                },
                _ => found.tiles,
            };
            let ways = [found.tiles, other];
            let ways = &ways[..1 + usize::from(other != found.tiles)];
            for (way, &tiles) in ways.iter().enumerate() {
                let mut by = Trial {
                    engine: self,
                    io,
                    flat: false,
                    near,
                    turned: false,
                    all_stay: false,
                    closer: 0,
                    how: How::Own,
                    kept: Some(tiles),
                    drew: 0,
                };
                let (card, depths) = match row.draw(&mut by) {
                    Ok(done) => done,
                    Err(why) => {
                        say(format_args!("rest {}/{ROWS} {name}: FAILED, {why}", n + 1));
                        self.start_again(io)?;
                        return Ok(found);
                    }
                };
                let us = by.drew;
                let m = Match::new(&card, &cpu, SIDE as usize);
                let apart = depths.iter().zip(&deep).map(|(a, b)| {
                    let d = a - b;
                    // Those that are another draw's are counted above.
                    if d.abs() < 0.002 { d.abs() } else { 0.0 }
                });
                let apart = apart.fold(0.0, f32::max);
                say(format_args!(
                    "rest {}/{ROWS} {name}{}: {} (worst {}, moved {}, wrong {} {:x?}), depths {apart:e} apart, card {us} us, CPU {slow} us",
                    n + 1,
                    if way == 1 { ", the other way" } else { "" },
                    if m.good() { "right" } else { "WRONG" },
                    m.worst,
                    m.moved,
                    m.wrong,
                    m.first
                ));
                if m.good() {
                    (found.right[n], found.tiles) = (true, tiles);
                    break;
                }
            }
        }
        let count = found.right.iter().filter(|r| **r).count();
        say(format_args!(
            "rest: {count} of {ROWS} right; bit 6 {}, stencil lines told {}",
            if found.tiles.turned {
                "turned"
            } else {
                "plain"
            },
            if found.tiles.half { "once" } else { "twice" }
        ));
        Ok(found)
    }
}
