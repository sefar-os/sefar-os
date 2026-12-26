// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The same on every processor? The tests compare the arithmetic with
//! Rust's where they run, which need not be the processor Sefar OS runs on.
//! `check` works out a number for each part; `cube check` prints them on
//! Sefar OS and scripts/test-cube.py compares them with this computer's.
use super::{
    lanes::{self, Lanes, N, splat},
    run::Machine,
    shader::Special,
    *,
};
use alloc::vec;

fn mix(sum: &mut u32, v: u32) {
    // Which NaN comes out is the processor's own affair.
    let v = if v & 0x7fff_ffff > 0x7f80_0000 {
        0x7fc0_0000
    } else {
        v
    };
    *sum = (*sum ^ v).wrapping_mul(0x0100_0193).rotate_left(5);
}

type Two = fn(&Lanes, &Lanes) -> Lanes;
type One = fn(&Lanes) -> Lanes;
const TWOS: [(&str, Two); 11] = [
    ("add", lanes::add),
    ("sub", lanes::sub),
    ("mul", lanes::mul),
    ("div", lanes::div),
    ("eq", lanes::eq),
    ("lt", lanes::lt),
    ("le", lanes::le),
    ("min", lanes::min),
    ("max", lanes::max),
    ("atan2", lanes::atan2),
    ("same", |a, _| lanes::eq(a, a)),
];
const ONES: [(&str, One); 15] = [
    ("sqrt", lanes::sqrt),
    ("to_int", lanes::to_int),
    ("from_int", lanes::from_int),
    ("to_uint", lanes::to_uint),
    ("from_uint", lanes::from_uint),
    ("trunc", lanes::trunc),
    ("floor", lanes::floor),
    ("ceil", lanes::ceil),
    ("round", lanes::round),
    ("sin", lanes::sin),
    ("cos", lanes::cos),
    ("exp2", lanes::exp2),
    ("log2", lanes::log2),
    ("not", lanes::not),
    ("root", |a| lanes::sqrt(&a.map(|v| v & 0x7fff_ffff))),
];

/// Any bits at all, then numbers of everyday size, then the corners.
fn numbers(round: u32, seed: &mut u32) -> Lanes {
    const CORNERS: [u32; 12] = [
        0,
        1 << 31,
        1,
        0x7f_ffff,
        0x80_0000,
        0x7f80_0000,
        0xff80_0000,
        0x7fc0_0000,
        0x7f7f_ffff,
        0x4f00_0000,
        0xcf00_0000,
        0x3f00_0000,
    ];
    let any: Lanes = core::array::from_fn(|_| {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *seed ^ *seed >> 15
    });
    match round % 3 {
        0 => any,
        1 => lanes::mul(&lanes::from_int(&any), &splat(1e-6)),
        _ => any.map(|v| CORNERS[v as usize % CORNERS.len()]),
    }
}

/// The program calc.vert, which uses nearly every instruction there is.
fn calculate(code: &[u32]) -> Result<u32, &'static str> {
    let program = Program::new(code, Stage::Vertex)?;
    let mut sum = 1;
    let (mut seed, mut block) = (7, vec![]);
    for _ in 0..16 {
        let n = numbers(1, &mut seed);
        n.iter().for_each(|v| block.extend(v.to_le_bytes()));
    }
    for round in 0..48u32 {
        let push = (round % 9).to_le_bytes();
        let uniforms = [(PUSH, &push[..]), (1 << 16 | 2, &block[..])];
        let mut m = Machine::new(&program, &uniforms, &[]);
        for i in &program.inputs {
            m.regs[i.reg as usize] = numbers(round, &mut seed);
        }
        for &(_, r) in &program.special_in {
            m.regs[r as usize] = core::array::from_fn(|n| round * N as u32 + n as u32);
        }
        let ran = m.run(0xffff)?;
        mix(&mut sum, ran.into());
        let place = |s: &&(Special, u32)| s.0 == Special::Position;
        let special = program.special_out.iter().filter(place);
        let special = special.flat_map(|s| s.1..s.1 + 4);
        for r in program.outputs.iter().map(|o| o.reg).chain(special) {
            m.regs[r as usize].iter().for_each(|&v| mix(&mut sum, v));
        }
    }
    Ok(sum)
}

/// Pixel programs that each want something else of who runs them. All take
/// four numbers from the corners.
pub fn test_programs() -> [(&'static str, Vec<u32>); 8] {
    macro_rules! shader {
        ($name:literal) => {
            words(include_bytes!(concat!("../shaders/", $name, ".frag.O.spv")))
        };
    }
    [
        ("whole", shader!("whole")),
        ("ways", shader!("ways")),
        ("sums", shader!("sums")),
        ("given", shader!("given")),
        ("holes", shader!("holes")),
        ("where", shader!("where")),
        ("rings", shader!("rings")),
        ("steps", shader!("steps")),
    ]
}

/// Sheets that go through each other: which of them is seen where hangs on
/// the depths the draws before left, and on those being set anew in time.
/// Returns the picture.
pub fn draw_crossing(
    by: &mut dyn Renderer,
    (width, height): (u32, u32),
) -> Result<Vec<u32>, &'static str> {
    let vertex = words(include_bytes!("../shaders/flat.vert.O.spv"));
    let pixel = words(include_bytes!("../shaders/smooth.frag.O.spv"));
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let with = |test, write| {
        let state = State {
            depth: Some(Depth { test, write }),
            ..State::default()
        };
        Pipeline::new(&vertex, &pixel, 32, &attributes, state)
    };
    let hides = with(Compare::Less, true)?;
    let behind = with(Compare::Greater, false)?;
    // From left to right the depth goes from one number to the other, and
    // downwards by a third: where two meet is no line of pixels.
    let sheet = |[left, right, more]: [f32; 3], [top, bottom]: [f32; 2], [r, g, b]: [f32; 3]| {
        let at = [
            (-0.937, top, left),
            (0.913, top, right),
            (0.913, bottom, right + more),
            (-0.937, bottom, left + more),
        ];
        let mut all = Vec::new();
        for n in [0, 1, 2, 0, 2, 3] {
            let (x, y, z): (f32, f32, f32) = at[n];
            for v in [x, y, z, 1.0, r, g, b, 1.0] {
                all.extend(v.to_le_bytes());
            }
        }
        all
    };
    let sheets = [
        (
            &hides,
            Some(1.0),
            sheet([0.1, 0.8, 0.13], [-0.93, 0.61], [0.9, 0.3, 0.1]),
        ),
        (
            &hides,
            None,
            sheet([0.83, 0.17, -0.11], [-0.71, 0.37], [0.1, 0.7, 0.3]),
        ),
        (
            &behind,
            None,
            sheet([0.31, 0.32, 0.17], [-0.43, 0.11], [0.2, 0.3, 0.9]),
        ),
        (
            &hides,
            Some(0.5),
            sheet([0.2, 0.7, 0.08], [0.21, 0.89], [0.9, 0.8, 0.2]),
        ),
        (
            &hides,
            None,
            sheet([0.6, 0.1, -0.07], [0.47, 0.79], [0.7, 0.2, 0.7]),
        ),
    ];
    let steps: Vec<Step> = (sheets.iter())
        .map(|(pipeline, clear, vertices)| Step {
            pipeline,
            draw: Draw {
                topology: Topology::Triangles,
                vertices,
                indices: Indices::None { first: 0 },
                count: 6,
                uniforms: &[],
                textures: &[],
                viewport: (0, 0, width, height),
                scissor: None,
                live: super::Live::default(),
            },
            clear: *clear,
        })
        .collect();
    let pixels = (width * height) as usize;
    let (mut color, mut depth) = (vec![0xff10_1820; pixels], vec![1.0; pixels]);
    let mut to = Target {
        width,
        height,
        pitch: width,
        color: &mut color,
        depth: Some(&mut depth),
        stencil: None,
    };
    by.several(&steps, &mut to)?;
    Ok(color)
}

/// Draw 64 x 48 pixels with a program that never ends. The reference gives
/// up; whoever else draws has to be stopped.
pub fn draw_endless(by: &mut dyn Renderer) -> Result<Drawn, &'static str> {
    let vertex = words(include_bytes!("../shaders/flat.vert.O.spv"));
    let pixel = words(include_bytes!("../shaders/forever.frag.O.spv"));
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let pipeline = Pipeline::new(&vertex, &pixel, 32, &attributes, State::default())?;
    let corners = [(-1.0, -1.0), (3.0, -1.0), (-1.0, 3.0f32)];
    let all = corners.map(|(x, y)| [x, y, 0.5, 1.0, 0.0, 0.0, 0.0, 0.0]);
    let numbers = all.as_flattened().iter();
    let vertices: Vec<u8> = numbers.flat_map(|v| v.to_le_bytes()).collect();
    let (w, h) = (64, 48);
    let draw = Draw {
        topology: Topology::Triangles,
        vertices: &vertices,
        indices: Indices::None { first: 0 },
        count: 3,
        // It would end at this number, which it never comes to.
        uniforms: &[(PUSH, &[0; 4])],
        textures: &[],
        viewport: (0, 0, w, h),
        scissor: None,
        live: super::Live::default(),
    };
    let mut to = Target {
        width: w,
        height: h,
        pitch: w,
        color: &mut vec![0; (w * h) as usize],
        depth: None,
        stencil: None,
    };
    by.draw(&pipeline, &draw, &mut to)
}

/// The same with a program for corners: that one, whose color is the place.
/// It is the pixels' program too, and does not end there either as long as
/// both get the same number.
pub fn draw_endless_corners(by: &mut dyn Renderer) -> Result<Drawn, &'static str> {
    let pixel = words(include_bytes!("../shaders/forever.frag.O.spv"));
    let mut vertex = pixel.clone();
    // Its instructions, each with its length in front.
    let mut at = 5;
    while let Some(first) = vertex.get(at).copied() {
        match (first & 0xffff, &mut vertex[at + 1..]) {
            // The entry point: for vertices.
            (15, [stage, ..]) => *stage = 0,
            // At location 0: the built-in position.
            (71, [_, what, ..]) if *what == 30 => *what = 11,
            _ => (),
        }
        at += (first >> 16).max(1) as usize;
    }
    let state = State::default();
    let pipeline = Pipeline::new(&vertex, &pixel, 32, &[], state)?;
    let (w, h) = (64, 48);
    let draw = Draw {
        topology: Topology::Triangles,
        vertices: &[0; 96],
        indices: Indices::None { first: 0 },
        count: 3,
        uniforms: &[(PUSH, &[0; 4])],
        textures: &[],
        viewport: (0, 0, w, h),
        scissor: None,
        live: super::Live::default(),
    };
    let mut to = Target {
        width: w,
        height: h,
        pitch: w,
        color: &mut vec![0; (w * h) as usize],
        depth: None,
        stencil: None,
    };
    by.draw(&pipeline, &draw, &mut to)
}

/// The uniform numbers the one called "given" takes, and where.
pub fn test_numbers() -> [(u32, Vec<u8>); 2] {
    // Less than the program says there is.
    let list = (0..36).map(|n| ((n * 29 + 7) % 53) as f32 / 53.0);
    let first = [0.1, 0.4, 0.2, 0.9].into_iter();
    // A turn that mixes all four.
    let turn = (0..16).map(|n| ((n * 11 + 3) % 17) as f32 / 34.0);
    let first = first.chain(turn).flat_map(f32::to_le_bytes);
    let count = [9i32, 0, 0, 0].into_iter().flat_map(i32::to_le_bytes);
    let list = list.flat_map(f32::to_le_bytes);
    let second = [0.7f32, 0.9, 0.5, 0.6];
    [
        (1, first.chain(count).chain(list).collect()),
        (5, second.into_iter().flat_map(f32::to_le_bytes).collect()),
    ]
}

/// Crossing triangles, one with a corner behind the eye, with every
/// comparison and way of blending.
fn paint(vertex: &[u32], pixel: &[u32]) -> Result<u32, &'static str> {
    use Factor::*;
    let mut sum = 1;
    let (tests, factors) = (
        [
            Compare::Less,
            Compare::Equal,
            Compare::LessEqual,
            Compare::Greater,
            Compare::NotEqual,
            Compare::GreaterEqual,
            Compare::Always,
        ],
        [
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
        ],
    );
    let corners: [[f32; 8]; 9] = [
        [-0.9, -0.8, 0.2, 1.0, 1.0, 0.1, 0.2, 0.9],
        [0.95, -0.3, 0.9, 1.0, 0.0, 0.9, 0.3, 0.4],
        [-0.2, 0.9, 0.4, 1.0, 0.2, 0.3, 1.0, 0.7],
        [0.7, -0.9, 0.8, 1.0, 0.8, 0.8, 0.0, 0.2],
        [0.6, 0.8, 0.1, 1.0, 0.1, 0.6, 0.6, 1.0],
        [-0.9, 0.1, 0.5, 1.0, 0.9, 0.0, 0.7, 0.5],
        [-3.0, 1.0, -2.0, -1.0, 0.4, 0.2, 0.9, 0.3],
        [3.0, 1.0, 1.0, 2.0, 0.7, 0.5, 0.1, 0.8],
        [0.0, 1.0, 5.0, 6.0, 0.3, 0.9, 0.5, 0.6],
    ];
    let vertices: Vec<u8> = corners
        .as_flattened()
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let texels: Vec<u32> = (0..35u32).map(|n| n.wrapping_mul(0x9e37_79b9)).collect();
    let picture = |linear, wrap| Texture {
        width: 7,
        height: 5,
        pitch: 7,
        texels: &texels,
        look: Look {
            rgba: linear,
            depth: false,
            linear,
            wrap,
            small: None,
        },
        levels: 1,
        cube: false,
    };
    let numbers = test_numbers();
    let numbers = numbers.each_ref().map(|(at, all)| (*at, &all[..]));
    let textures = [
        (3, picture(true, [Wrap::Repeat, Wrap::Clamp])),
        (1 << 16, picture(false, [Wrap::Mirror, Wrap::Repeat])),
    ];
    for n in 0..factors.len() {
        let way = [Sum::Add, Sum::Subtract, Sum::ReverseSubtract][n % 3];
        let blend = (factors[n], way, factors[(n * 3 + 1) % factors.len()]);
        let state = State {
            depth: Some(Depth {
                test: tests[n % tests.len()],
                write: true,
            }),
            blend: Some(Blend {
                color: blend,
                alpha: (blend.2, way, blend.0),
            }),
            ..State::default()
        };
        let pipeline = Pipeline::new(vertex, pixel, 32, &attributes, state)?;
        let (mut color, mut depth) = (vec![0x8040_c0ff; 61 * 47], vec![0.45f32; 61 * 47]);
        let mut to = super::Target {
            width: 61,
            height: 47,
            pitch: 61,
            color: &mut color,
            depth: Some(&mut depth),
            stencil: None,
        };
        let draw = Draw {
            topology: Topology::Triangles,
            vertices: &vertices,
            indices: Indices::None { first: 0 },
            count: 9,
            uniforms: &numbers,
            textures: &textures,
            viewport: (0, 0, 61, 47),
            scissor: None,
            live: super::Live::default(),
        };
        Reference.draw(&pipeline, &draw, &mut to)?;
        color.iter().for_each(|&v| mix(&mut sum, v));
        depth.iter().for_each(|v| mix(&mut sum, v.to_bits()));
    }
    Ok(sum)
}

/// Two triangles far into the distance, in a part of the picture, with
/// textures that have levels: of a floor, two more, and two of a cube.
fn small() -> Result<[(&'static str, u32); 4], &'static str> {
    let vertex = words(include_bytes!("../shaders/flat.vert.O.spv"));
    let [floor, levels, sky, skies] = crate::level_programs();
    let layouts = [(40, 24, 6, false), (32, 32, 6, false), (16, 16, 5, true)];
    let layouts = layouts.map(|(width, height, levels, cube)| Layout {
        width,
        height,
        levels,
        cube,
    });
    let texel = |s: u32, x: u32, y: u32| (s << 12 | x << 6 | y).wrapping_mul(0x9e37_79b9);
    let texels = layouts.map(|l| l.fill(texel));
    let texture = |n: usize, linear, levels| Texture {
        width: layouts[n].width,
        height: layouts[n].height,
        pitch: layouts[n].wide(),
        texels: &texels[n],
        look: Look {
            linear,
            small: Some(Small { linear, levels }),
            ..Look::default()
        },
        levels: layouts[n].levels,
        cube: layouts[n].cube,
    };
    let flat = [
        (0, texture(0, true, Levels::Linear)),
        (1, texture(1, false, Levels::Nearest)),
    ];
    let around = [(0, texture(2, true, Levels::Linear))];
    let corners: [[f32; 8]; 6] = [
        [-0.9, -0.8, 0.5, 1.0, -0.4, 0.1, -1.1, 0.1],
        [0.95, -0.9, 0.5, 1.0, 1.9, 0.0, 0.3, 0.9],
        [-5.0, 6.0, 5.0, 8.0, -3.1, 9.2, 0.9, 0.3],
        [-5.0, 6.0, 5.0, 8.0, -3.1, 9.2, 0.9, 0.3],
        [0.95, -0.9, 0.5, 1.0, 1.9, 0.0, 0.3, 0.9],
        [7.0, 7.5, 5.0, 8.0, 4.2, 8.8, -0.7, 0.6],
    ];
    let vertices = corners.as_flattened().iter();
    let vertices: Vec<u8> = vertices.flat_map(|v| v.to_le_bytes()).collect();
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let one = |name, pixel: &[u32], textures| {
        let pipeline = Pipeline::new(&vertex, pixel, 32, &attributes, State::default())?;
        let mut color = vec![0x8040_c0ff; 61 * 47];
        let mut to = super::Target {
            width: 61,
            height: 47,
            pitch: 61,
            color: &mut color,
            depth: None,
            stencil: None,
        };
        let draw = Draw {
            topology: Topology::Triangles,
            vertices: &vertices,
            indices: Indices::None { first: 0 },
            count: 6,
            uniforms: &[],
            textures,
            viewport: (-5, 3, 60, 51),
            scissor: Some((2, 1, 50, 40)),
            live: super::Live::default(),
        };
        Reference.draw(&pipeline, &draw, &mut to)?;
        let mut sum = 1;
        color.iter().for_each(|&v| mix(&mut sum, v));
        Ok((name, sum))
    };
    Ok([
        one("floor", &floor, &flat[..1])?,
        one("levels", &levels, &flat)?,
        one("sky", &sky, &around)?,
        one("skies", &skies, &around)?,
    ])
}

/// A number for each part: the same wherever the reference is right.
pub fn check() -> Result<Vec<(&'static str, u32)>, &'static str> {
    let mut all = Vec::new();
    for (name, f) in TWOS {
        let (mut seed, mut sum) = (1, 1);
        for round in 0..999 {
            let (a, b) = (numbers(round, &mut seed), numbers(round / 3, &mut seed));
            f(&a, &b).iter().for_each(|&v| mix(&mut sum, v));
        }
        all.push((name, sum));
    }
    for (name, f) in ONES {
        let (mut seed, mut sum) = (1, 1);
        for round in 0..999 {
            let v = f(&numbers(round, &mut seed));
            v.iter().for_each(|&v| mix(&mut sum, v));
        }
        all.push((name, sum));
    }
    macro_rules! shader {
        ($name:literal) => {
            words(include_bytes!(concat!("../shaders/", $name, ".spv")))
        };
    }
    all.push(("calc", calculate(&shader!("calc.vert.O"))?));
    all.push(("calc-as-written", calculate(&shader!("calc.vert.O0"))?));
    let vertex = shader!("flat.vert.O");
    all.push(("smooth", paint(&vertex, &shader!("smooth.frag.O"))?));
    all.push(("special", paint(&vertex, &shader!("special.frag.O0"))?));
    all.push(("lookup", paint(&vertex, &shader!("lookup.frag.O"))?));
    for (name, pixel) in test_programs() {
        all.push((name, paint(&vertex, &pixel)?));
    }
    all.push(("depth", paint(&vertex, &shader!("depth.frag.O"))?));
    all.extend(small()?);
    Ok(all)
}
