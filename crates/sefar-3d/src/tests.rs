// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The programs in `shaders/` are compiled by Khronos' own compiler
//! (scripts/build-shaders.sh), each as written and once more optimised.
//! What they work out is compared with the same worked out in Rust.
use super::{run::Machine, *};
use std::{vec, vec::Vec};

macro_rules! both {
    ($name:literal) => {
        [
            words(include_bytes!(concat!("../shaders/", $name, ".O0.spv"))),
            words(include_bytes!(concat!("../shaders/", $name, ".O.spv"))),
        ]
    };
}
pub(super) fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[track_caller]
fn near(got: f32, want: f32, what: &str) {
    let room = 2e-6f32.max(want.abs() * 2e-6);
    let same = got == want || (got - want).abs() <= room || got.is_nan() && want.is_nan();
    assert!(same, "{what}: {got} is not {want}");
}

#[test]
fn arithmetic_is_exact() {
    use lanes::*;
    let mut seed = 1u32;
    for round in 0..20000 {
        let v: [Lanes; 2] = core::array::from_fn(|_| {
            core::array::from_fn(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = seed ^ seed >> 15;
                // Every second time numbers of everyday size.
                if round % 2 == 0 {
                    v
                } else {
                    ((v as i32 as f32) / 1e6).to_bits()
                }
            })
        });
        for i in 0..N {
            let [a, b] = v.map(|v| f32::from_bits(v[i]));
            let same = |got: u32, want: f32, what: &str| {
                let nan = f32::from_bits(got).is_nan() && want.is_nan();
                assert!(nan || got == want.to_bits(), "{what} of {a:e} and {b:e}");
            };
            same(super::lanes::add(&v[0], &v[1])[i], a + b, "add");
            same(sqrt(&v[0])[i], a.sqrt(), "sqrt");
            same(floor(&v[0])[i], a.floor(), "floor");
            same(ceil(&v[0])[i], a.ceil(), "ceil");
            same(trunc(&v[0])[i], a.trunc(), "trunc");
            same(super::lanes::round(&v[0])[i], a.round_ties_even(), "round");
            same(from_uint(&v[0])[i], v[0][i] as f32, "from_uint");
            if (0.0..4294967296.0).contains(&a) {
                assert_eq!(to_uint(&v[0])[i], a as u32, "to_uint of {a:e}");
            }
            if round % 2 == 1 {
                near(sin(&v[0])[i].f(), (a as f64).sin() as f32, "sin");
                near(cos(&v[0])[i].f(), (a as f64).cos() as f32, "cos");
                near(atan2(&v[0], &v[1])[i].f(), a.atan2(b), "atan2");
                near(log2(&v[0])[i].f(), a.log2(), "log2");
                near(
                    exp2(&v[0].map(|v| (v.f() / 20.0).to_bits()))[i].f(),
                    (a / 20.0).exp2(),
                    "exp2",
                );
            }
        }
    }
    for (x, y) in [
        (-200.0, 0.0),
        (200.0, f32::INFINITY),
        (0.0, 1.0),
        (-126.0, f32::MIN_POSITIVE),
        (127.0, 2f32.powi(127)),
    ] {
        assert_eq!(exp2(&splat(x))[0].f(), y);
    }
    assert_eq!(log2(&splat(0.0))[0].f(), f32::NEG_INFINITY);
    assert_eq!(log2(&splat(f32::INFINITY))[0].f(), f32::INFINITY);
}
trait AsFloat {
    fn f(self) -> f32;
}
impl AsFloat for u32 {
    fn f(self) -> f32 {
        f32::from_bits(self)
    }
}

/// The uniforms of calc.vert, laid out by the rules of `std140`.
struct Numbers {
    head: f32,
    list: [f32; 5],
    rows: [[f32; 3]; 3],
    columns: [[f32; 3]; 2],
    parts: [(f32, [f32; 2]); 3],
}
impl Numbers {
    fn bytes(&self) -> Vec<u8> {
        let mut v = vec![self.head, 0.0, 0.0, 0.0];
        self.list.iter().for_each(|&n| v.extend([n, 0.0, 0.0, 0.0]));
        let lines = self.rows.iter().chain(&self.columns);
        lines.for_each(|r| v.extend([r[0], r[1], r[2], 0.0]));
        self.parts
            .iter()
            .for_each(|p| v.extend([p.0, 0.0, p.1[0], p.1[1]]));
        bytes(&v)
    }
}

#[test]
fn programs_compute_what_they_say() {
    let u = Numbers {
        head: 0.5,
        list: [3.0, 1.0, 4.0, 1.5, 9.0],
        rows: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]],
        columns: [[0.5, -1.0, 2.0], [3.0, 0.25, -4.0]],
        parts: [(1.0, [2.0, 3.0]), (4.0, [5.0, 6.0]), (7.0, [8.0, 9.0])],
    };
    let block = u.bytes();
    let x = |n: usize| {
        [
            n as f32 * 0.7 - 3.3,
            n as f32 * 1.3 + 0.1,
            1.25 - n as f32,
            2.0,
        ]
    };
    let y = |n: usize| [n as f32 * 0.21 - 1.0, 0.4 - n as f32 * 0.3, n as f32 * 0.5];
    for code in both!("calc.vert") {
        let p = Program::new(&code, Stage::Vertex).unwrap();
        for which in [0u32, 1, 2, 7, 12] {
            let push = which.to_le_bytes();
            let uniforms = [(PUSH, &push[..]), (1 << 16 | 2, &block[..])];
            let mut m = Machine::new(&p, &uniforms, &[]);
            for i in &p.inputs {
                let c = i.component as usize;
                m.regs[i.reg as usize] = core::array::from_fn(|n| {
                    (if i.location == 0 { x(n)[c] } else { y(n)[c] }).to_bits()
                });
            }
            for &(s, r) in &p.special_in {
                assert_eq!(s, shader::Special::VertexIndex);
                m.regs[r as usize] = core::array::from_fn(|n| n as u32);
            }
            assert_eq!(m.run(0x7fff), Ok(0x7fff));
            for n in 0..15 {
                let out = |l: u32| -> [f32; 4] {
                    core::array::from_fn(|c| {
                        let port = |o: &&shader::Port| (o.location, o.component) == (l, c as u32);
                        let port = p.outputs.iter().find(port);
                        port.map_or(0.0, |o| m.regs[o.reg as usize][n].f())
                    })
                };
                let same = |l: u32, want: [f32; 4]| {
                    for c in 0..4 {
                        let (got, want) = (out(l)[c], want[c]);
                        let room = want.abs().max(1.0) * 1e-5;
                        assert!(
                            (got - want).abs() <= room,
                            "vertex {n}, output {l}.{c}: {got}, not {want}"
                        );
                    }
                };
                let (x, y) = (x(n), y(n));
                same(0, [x[0].sin(), x[0].cos(), y[0].exp2(), x[1].log2()]);
                same(
                    1,
                    [
                        x[1].powf(y[0]),
                        x[1].sqrt(),
                        1.0 / x[1].sqrt(),
                        y[0].atan2(y[1]),
                    ],
                );
                same(
                    2,
                    [
                        x[0].floor(),
                        x[0].ceil(),
                        x[0] - x[0].floor(),
                        x[0].rem_euclid(1.75),
                    ],
                );
                let v = [y[0], y[1], y[2] + 3.0];
                let l = v.iter().map(|v| v * v).sum::<f32>().sqrt();
                let v = v.map(|c| c / l);
                let apart = (0..3).map(|i| (v[i] - x[i]).powi(2)).sum::<f32>().sqrt();
                same(
                    3,
                    [
                        v[1] * x[2] - x[1] * v[2],
                        v[2] * x[0] - x[2] * v[0],
                        v[0] * x[1] - x[0] * v[1],
                        apart,
                    ],
                );
                let d = 2.0 * (0..3).map(|i| v[i] * x[i]).sum::<f32>();
                let t = ((x[0] + 2.0) / 4.0).clamp(0.0, 1.0);
                same(
                    4,
                    [
                        x[0] - d * v[0],
                        x[1] - d * v[1],
                        x[2] - d * v[2],
                        t * t * (3.0 - 2.0 * t),
                    ],
                );
                let mut own: [f32; 6] = core::array::from_fn(|i| (i * i) as f32 + x[0]);
                own[n % 6] = -1.0;
                let sum = (0..6).filter(|&i| i != 4).map(|i| own[i]).sum();
                same(
                    5,
                    [sum, own[(n + 1) % 6], u.list[n % 5], u.parts[n % 3].1[1]],
                );
                let pick = |n: u32| match n {
                    0 => 10.0,
                    1 | 2 => 20.0,
                    7 => 3.0,
                    n => n as f32,
                };
                let (t, half) = if x[0] > 1.0 {
                    (x[0] * 2.0, x[0] * 0.5)
                } else {
                    (x[0], -x[0])
                };
                same(6, [t, half, pick(n as u32), pick(which)]);
                let i = (x[0] * 100.0) as i32;
                // GLSL leaves the sign of i % 7 open; SPIR-V's SMod does not.
                let k = (n as u32).wrapping_mul(2654435761) >> 7;
                same(
                    7,
                    [
                        (i / 7) as f32,
                        i.rem_euclid(7) as f32,
                        k as f32,
                        ((i << 3) ^ -5) as f32,
                    ],
                );
                let r = u.rows.map(|r| (0..3).map(|i| r[i] * y[i]).sum::<f32>());
                let q = u.columns.map(|c| (0..3).map(|i| c[i] * y[i]).sum::<f32>());
                same(
                    8,
                    [
                        r[0],
                        r[1],
                        r[2],
                        q[0] + q[1] + u.head + u.rows[2][1] + u.rows[0][n % 3],
                    ],
                );
                // Columns: o[c][r] = x[r] * y[c + 1]; then times (1 3; 2 4).
                let o = [[x[0] * y[1], x[1] * y[1]], [x[0] * y[2], x[1] * y[2]]];
                let e = |r: usize, a: f32, b: f32| o[0][r] * a + o[1][r] * b;
                same(9, [e(0, 1.0, 2.0), e(0, 3.0, 4.0), 0.0, 0.0]);
                same(10, [e(1, 1.0, 2.0), e(1, 3.0, 4.0), 0.0, 0.0]);
                let mut z = [y[1], x[1], y[0], x[3]];
                z[n % 4] += 100.0;
                if x.iter().all(|&v| v >= 0.0) {
                    z.reverse();
                }
                let place = p
                    .special_out
                    .iter()
                    .find(|s| s.0 == shader::Special::Position);
                for (c, want) in z.into_iter().enumerate() {
                    near(
                        m.regs[place.unwrap().1 as usize + c][n].f(),
                        want,
                        "position",
                    );
                }
            }
        }
    }
}

#[test]
fn numbers_kept_in_one_come_apart() {
    // Every byte differs, and the two least there are: both are -1.
    let all = [0x0140_7f80u32, 0x8100_ff10, 0x7fff_8001, 0x8000_ffff, 0];
    for code in both!("unpack.vert") {
        let p = Program::new(&code, Stage::Vertex).unwrap();
        let mut m = Machine::new(&p, &[], &[]);
        for i in &p.inputs {
            m.regs[i.reg as usize] = core::array::from_fn(|n| all[n % all.len()]);
        }
        assert_eq!(m.run(0x7fff), Ok(0x7fff));
        for (n, v) in all.into_iter().enumerate() {
            let b = v.to_le_bytes();
            let half = [v as u16, (v >> 16) as u16];
            let wants = [
                b.map(|b| (f32::from(b as i8) / 127.0).max(-1.0)),
                b.map(|b| f32::from(b) / 255.0),
                [
                    (f32::from(half[0] as i16) / 32767.0).max(-1.0),
                    (f32::from(half[1] as i16) / 32767.0).max(-1.0),
                    f32::from(half[0]) / 65535.0,
                    f32::from(half[1]) / 65535.0,
                ],
            ];
            for o in &p.outputs {
                let got = m.regs[o.reg as usize][n].f();
                let want = wants[o.location as usize][o.component as usize];
                assert_eq!(got, want, "{v:#x}, output {}.{}", o.location, o.component);
            }
        }
        assert_eq!(p.outputs.len(), 12);
    }
}

/// x, y, z, w, then red, green, blue, opacity.
pub(super) fn flat(pixel: &[u32], state: State) -> Pipeline {
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let [vertex, _] = both!("flat.vert");
    Pipeline::new(&vertex, pixel, 32, &attributes, state).unwrap()
}
struct Picture(u32, u32, Vec<u32>, Vec<f32>);
impl Picture {
    fn new(w: u32, h: u32) -> Self {
        Self(w, h, vec![0; (w * h) as usize], vec![1.0; (w * h) as usize])
    }
    fn draw(&mut self, p: &Pipeline, topology: Topology, v: &[f32]) -> Result<Drawn, &'static str> {
        let vertices = bytes(v);
        let draw = Draw {
            topology,
            vertices: &vertices,
            indices: Indices::None { first: 0 },
            count: (vertices.len() / p.stride as usize) as u32,
            uniforms: &[],
            textures: &[],
            viewport: (0, 0, self.0, self.1),
            scissor: None,
            live: crate::Live::default(),
        };
        let mut to = Target {
            width: self.0,
            height: self.1,
            pitch: self.0,
            color: &mut self.2,
            depth: Some(&mut self.3),
            stencil: None,
        };
        Reference.draw(p, &draw, &mut to)
    }
    fn at(&self, x: u32, y: u32) -> u32 {
        self.2[(y * self.0 + x) as usize]
    }
}

#[test]
fn neighbours_share_no_pixel_and_leave_none() {
    // A fan of thin triangles around an odd point, added up: every pixel
    // of the picture must be hit exactly once.
    let add = Blend {
        color: (Factor::One, Sum::Add, Factor::One),
        alpha: (Factor::One, Sum::Add, Factor::One),
    };
    for code in both!("smooth.frag") {
        let p = flat(
            &code,
            State {
                blend: Some(add),
                ..State::default()
            },
        );
        for (cx, cy) in [(0.0, 0.0), (0.13, -0.41), (0.5, 0.5), (-0.017, 0.93)] {
            let mut v = Vec::new();
            let mut point = |x: f32, y: f32| v.extend([x, y, 0.5, 1.0, 0.2, 0.4, 0.6, 1.0]);
            let mut rim = Vec::new();
            for i in 0..23 {
                let t = i as f32 / 23.0 * 2.0 - 1.0;
                rim.push((0, t, -1.0));
                rim.push((1, 1.0, t));
                rim.push((2, -t, 1.0));
                rim.push((3, -1.0, -t));
            }
            rim.sort_by_key(|r| r.0);
            for n in 0..rim.len() {
                let (a, b) = (rim[n], rim[(n + 1) % rim.len()]);
                point(cx, cy);
                point(a.1, a.2);
                point(b.1, b.2);
            }
            let mut to = Picture::new(97, 61);
            let drawn = to.draw(&p, Topology::Triangles, &v).unwrap();
            assert_eq!(drawn.pixels, 97 * 61, "around {cx},{cy}");
            assert!(to.2.iter().all(|&v| v == 0xff33_6699));
        }
    }
}

#[test]
fn perspective_and_the_near_side() {
    // A floor that runs from behind the eye to far away: colour goes with
    // the distance, so at screen height y it is known exactly.
    let [code, _] = both!("smooth.frag");
    let p = flat(&code, State::default());
    let mut to = Picture::new(64, 64);
    let point = |x: f32, far: f32| {
        // Height 1 below the eye; z from 0 at distance 1 on.
        [x, 1.0, far - 1.0, far, far / 10.0, 0.0, 0.0, 1.0]
    };
    let v = [
        point(-50.0, -5.0),
        point(50.0, -5.0),
        point(-50.0, 10.0),
        point(50.0, 10.0),
    ];
    let drawn = to.draw(&p, Topology::Strip, v.as_flattened()).unwrap();
    assert!(drawn.triangles > 2, "nothing was cut");
    for y in 0..64 {
        // The middle of line y: 1 / distance = its height.
        let far = 1.0 / ((y as f32 + 0.5) / 32.0 - 1.0);
        for x in [0, 31, 63] {
            let red = to.at(x, y) >> 16 & 255;
            if (1.0..=10.0).contains(&far) {
                assert!(
                    (red as f32 - far * 25.5).abs() <= 1.0,
                    "line {y}: {red}, {far}"
                );
            } else {
                assert_eq!(to.at(x, y), 0, "line {y}");
            }
        }
    }
}

#[test]
fn depth_culling_blending_and_edges() {
    let [code, _] = both!("smooth.frag");
    let depth = Some(Depth {
        test: Compare::Less,
        write: true,
    });
    let square = |z: f32, c: [f32; 4]| {
        [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]]
            .map(|[x, y]| [x, y, z, 1.0, c[0], c[1], c[2], c[3]])
    };
    let mut to = Picture::new(8, 8);
    let p = flat(
        &code,
        State {
            depth,
            ..State::default()
        },
    );
    let draw = |to: &mut Picture, p: &Pipeline, z, c| {
        to.draw(p, Topology::Strip, square(z, c).as_flattened())
            .unwrap()
            .pixels
    };
    assert_eq!(draw(&mut to, &p, 0.5, [1.0, 0.0, 0.0, 1.0]), 64);
    assert_eq!(draw(&mut to, &p, 0.7, [0.0, 1.0, 0.0, 1.0]), 0);
    assert_eq!(draw(&mut to, &p, 0.5, [0.0, 1.0, 0.0, 1.0]), 0);
    assert_eq!(draw(&mut to, &p, 0.2, [0.0, 0.0, 1.0, 1.0]), 64);
    assert_eq!((to.at(3, 3), to.3[5]), (0xff00_00ff, 0.2));
    // Half of white over blue; opacity stays whole.
    let over = flat(
        &code,
        State {
            blend: Some(Blend::OVER),
            ..State::default()
        },
    );
    draw(&mut to, &over, 0.9, [1.0, 1.0, 1.0, 0.5]);
    assert_eq!(to.at(0, 0), 0xff80_80ff);
    let one = State {
        write: [false, true, false, false],
        ..State::default()
    };
    draw(&mut to, &flat(&code, one), 0.9, [1.0, 0.0, 1.0, 0.0]);
    assert_eq!(to.at(7, 7), 0xff80_00ff);
    // The strip turns with the clock on the screen, both of its triangles.
    for (cull, against, seen) in [
        (Cull::Back, true, 0),
        (Cull::Back, false, 64),
        (Cull::Front, true, 64),
        (Cull::Front, false, 0),
    ] {
        let state = State {
            cull,
            front_against_clock: against,
            ..State::default()
        };
        assert_eq!(
            draw(&mut to, &flat(&code, state), 0.5, [1.0; 4]),
            seen,
            "{cull:?} {against}"
        );
    }
    // The pixel program's own depth.
    for code in both!("depth.frag") {
        let p = flat(
            &code,
            State {
                depth,
                ..State::default()
            },
        );
        let mut to = Picture::new(8, 8);
        assert_eq!(draw(&mut to, &p, 0.1, [1.0, 1.0, 1.0, 0.75]), 64);
        assert_eq!(to.3[9], 0.75);
        assert_eq!(draw(&mut to, &p, 0.1, [1.0, 1.0, 1.0, 0.8]), 0);
    }
}

#[test]
fn what_a_pixel_is_told() {
    for code in both!("special.frag") {
        let p = flat(&code, State::default());
        let mut to = Picture::new(100, 40);
        // One triangle over everything; its first corner's red counts.
        let v = [
            [-1.0, -1.0, 0.25, 1.0, 0.2, 0.0, 0.0, 1.0],
            [-1.0, 3.0, 0.25, 1.0, 0.9, 0.0, 0.0, 1.0],
            [3.0, -1.0, 0.25, 1.0, 0.6, 0.0, 0.0, 1.0],
        ];
        to.draw(&p, Topology::Triangles, v.as_flattened()).unwrap();
        for (x, y) in (0..40u32).flat_map(|y| (0..100u32).map(move |x| (x, y))) {
            let want = if x ^ y == 5 {
                0
            } else {
                0xff33_0040 | x.count_ones() << 8
            };
            assert_eq!(to.at(x, y), want, "{x},{y}");
        }
    }
}

#[test]
fn refuses_what_would_read_or_write_elsewhere() {
    let [code, _] = both!("smooth.frag");
    let p = flat(&code, State::default());
    let vertices = bytes(&[0.0; 24]);
    let good = Draw {
        topology: Topology::Triangles,
        vertices: &vertices,
        indices: Indices::None { first: 0 },
        count: 3,
        uniforms: &[],
        textures: &[],
        viewport: (0, 0, 8, 8),
        scissor: None,
        live: crate::Live::default(),
    };
    let mut color = vec![0; 64];
    let mut run = |d: Draw, w, h, pitch| {
        let mut to = Target {
            width: w,
            height: h,
            pitch,
            color: &mut color,
            depth: None,
            stencil: None,
        };
        Reference.draw(&p, &d, &mut to).is_ok()
    };
    assert!(run(good, 8, 8, 8));
    for (w, h, pitch) in [
        (8, 9, 8),
        (9, 8, 8),
        (8, 8, 9),
        (0, 8, 8),
        (8, 0, 8),
        (1, 1, 0),
        (u32::MAX, 1, u32::MAX),
    ] {
        assert!(!run(good, w, h, pitch), "{w} {h} {pitch}");
    }
    assert!(!run(Draw { count: 4, ..good }, 8, 8, 8));
    assert!(!run(
        Draw {
            indices: Indices::None { first: u32::MAX },
            ..good
        },
        8,
        8,
        8
    ));
    assert!(!run(
        Draw {
            indices: Indices::U16(&[0, 1, 3]),
            ..good
        },
        8,
        8,
        8
    ));
    assert!(!run(
        Draw {
            indices: Indices::U32(&[0, 1, u32::MAX]),
            ..good
        },
        8,
        8,
        8
    ));
    assert!(!run(
        Draw {
            indices: Indices::U16(&[0, 1]),
            ..good
        },
        8,
        8,
        8
    ));
    assert!(run(
        Draw {
            scissor: Some((-5, 3, u32::MAX, 0)),
            ..good
        },
        8,
        8,
        8
    ));
    // A picture whose lines are longer than it is wide: what is between
    // stays.
    let mut color = vec![7; 5 * 11];
    let big =
        [[-1.0, -1.0], [3.0, -1.0], [-1.0, 3.0]].map(|[x, y]| [x, y, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0]);
    let vertices = bytes(big.as_flattened());
    let d = Draw {
        vertices: &vertices,
        scissor: Some((1, 1, 4, 3)),
        ..good
    };
    let mut to = Target {
        width: 6,
        height: 5,
        pitch: 11,
        color: &mut color,
        depth: None,
        stencil: None,
    };
    assert_eq!(Reference.draw(&p, &d, &mut to).unwrap().pixels, 12);
    for (i, v) in color.into_iter().enumerate() {
        let inside = (1..5).contains(&(i % 11)) && (1..4).contains(&(i / 11));
        assert_eq!(v, if inside { u32::MAX } else { 7 });
    }
}

#[test]
fn a_program_that_never_ends_is_stopped() {
    for code in both!("forever.frag") {
        let p = Program::new(&code, Stage::Fragment).unwrap();
        for (stop, good) in [(40u32, true), (2, false)] {
            let push = stop.to_le_bytes();
            let mut m = Machine::new(&p, &[(PUSH, &push)], &[]);
            assert_eq!(m.run(1).is_ok(), good, "until {stop}");
        }
    }
}

#[test]
fn broken_programs_break_nothing() {
    // Words changed, cut and moved: refused or run, but never a crash.
    let mut seed = 7u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let all = [
        (both!("calc.vert"), Stage::Vertex),
        (both!("cube.vert"), Stage::Vertex),
        (both!("special.frag"), Stage::Fragment),
        (both!("lookup.frag"), Stage::Fragment),
    ];
    let (mut refused, mut ran) = (0, 0);
    for round in 0..60000 {
        let (codes, stage) = &all[round % 4];
        let mut code = codes[round / 4 % 2].clone();
        for _ in 0..1 + next(3) {
            let at = 5 + next(code.len() - 5);
            match next(6) {
                0 => code[at] = next(1 << 24) as u32,
                1 => code[at] ^= 1 << next(32),
                2 => code[at] = code[5 + next(code.len() - 5)],
                3 => code.truncate(at.max(6)),
                4 => code[at] = u32::MAX,
                _ => code[at] = next(120) as u32,
            }
        }
        match Program::new(&code, *stage) {
            Err(_) => refused += 1,
            Ok(p) => {
                ran += 1;
                if p.registers < 5000 {
                    let _ = Machine::new(&p, &[(0, &[1; 100])], &[]).run(3);
                }
            }
        }
    }
    assert!(
        refused > 20000 && ran > 3000,
        "{refused} refused, {ran} ran"
    );
}

#[path = "../../../examples/cube/src/room.rs"]
mod room;
#[path = "../../../examples/cube/src/scene.rs"]
mod scene;

/// What `cube` prints on Sefar OS, where vector instructions do the
/// arithmetic, must be the same number (scripts/test-cube.py).
#[test]
fn the_cube() {
    let mut last = None;
    for (vertex, pixel) in both!("cube.vert").iter().zip(both!("cube.frag")) {
        let s = scene::Scene::new(vertex, &pixel).unwrap();
        let sum = s.check(&mut Reference).unwrap();
        std::println!("cube: check {sum:08x}");
        assert!(
            last.replace(sum).is_none_or(|l| l == sum),
            "the optimiser changed the picture"
        );
    }
    let [vertex, pixel] = cube_programs();
    let s = scene::Scene::new(&vertex, &pixel).unwrap();
    let mut to = Picture::new(240, 240);
    let mut target = Target {
        width: 240,
        height: 240,
        pitch: 240,
        color: &mut to.2,
        depth: Some(&mut to.3),
        stencil: None,
    };
    let drawn = s
        .draw(&mut Reference, &mut target, (0.6, 0.45), 0xff10_1820)
        .unwrap();
    // Three faces are seen; nothing is drawn twice.
    assert_eq!(drawn.triangles, 6);
    let covered = to.2.iter().filter(|&&v| v != 0xff10_1820).count();
    assert_eq!(drawn.pixels, covered as u64);
    if let Ok(path) = std::env::var("CUBE_PPM") {
        let mut f = b"P6 240 240 255\n".to_vec();
        to.2.iter().for_each(|v| f.extend(&v.to_be_bytes()[1..]));
        std::fs::write(path, f).unwrap();
    }
}

type Drawing = (Result<Drawn, &'static str>, Vec<u32>, Vec<f32>);
/// The cube on a picture with lines longer than it is wide.
fn cube_on(by: &mut dyn Renderer, w: u32, h: u32) -> Drawing {
    any_cube_on(cube_programs(), by, w, h)
}
fn any_cube_on([vertex, pixel]: [Vec<u32>; 2], by: &mut dyn Renderer, w: u32, h: u32) -> Drawing {
    let s = scene::Scene::new(&vertex, &pixel).unwrap();
    let pitch = w + 5;
    let mut color = vec![7; (pitch * h) as usize];
    let mut depth = vec![0.5; (w * h) as usize];
    let mut to = Target {
        width: w,
        height: h,
        pitch,
        color: &mut color,
        depth: Some(&mut depth),
        stencil: None,
    };
    let drawn = s.draw(by, &mut to, (0.6, 0.45), 0xff10_1820);
    if let (Ok(path), true) = (std::env::var("PICTURE_PPM"), (w, h) == (417, 311)) {
        let mut f = std::format!("P6 {w} {h} 255\n").into_bytes();
        let lines = color.chunks(pitch as usize).flat_map(|l| &l[..w as usize]);
        lines.for_each(|v| f.extend(&v.to_be_bytes()[1..]));
        std::fs::write(path, f).unwrap();
    }
    (drawn, color, depth)
}

/// What a driver does, on the processor.
fn driver(memory: &mut [u32], words: usize) -> Result<(), wire::Fail> {
    let own = memory[..words].to_vec();
    let all = wire::read_all(&own, memory.len()).map_err(|_| wire::Fail::Refused)?;
    let mut depths = Vec::new();
    for (order, keep) in &all {
        let texels: Vec<Vec<u32>> = (order.textures.iter())
            .map(|t| memory[t.at..t.at + t.words()].to_vec())
            .collect();
        let picture = &mut memory[order.picture..];
        wire::by_reference_on(order, picture, &texels, &mut depths, *keep)
            .map_err(|_| wire::Fail::Refused)?;
    }
    Ok(())
}

#[test]
fn the_other_end_draws_the_same() {
    for (w, h) in [(240, 240), (417, 311), (64, 200), (1, 1)] {
        let mut memory = vec![0; wire::room(w, h) as usize / 4];
        let (_, want, depths) = cube_on(&mut Reference, w, h);
        let mut far = (Far::new(&mut memory, driver).forget_depths()).finished_corners();
        assert!(cube_on(&mut far, w, h).1 == want && far.by_card() && far.whole == 0);
        drop(far);
        let mut far = Far::new(&mut memory, driver).forget_depths();
        let (drawn, got, _) = cube_on(&mut far, w, h);
        assert!(got == want && far.by_card(), "{w} x {h}");
        assert_eq!((drawn.unwrap().triangles, far.whole), (12, 1));
        drop(far);
        // Who needs the depths gets the processor's.
        let mut far = Far::new(&mut memory, driver);
        assert!(cube_on(&mut far, w, h).2 == depths && !far.by_card());
        drop(far);
        // With a picture on its sides, which needs more room.
        let (_, want, _) = any_cube_on(picture_programs(), &mut Reference, w, h);
        for more in [0, wire::texture_room(scene::PICTURE, scene::PICTURE)] {
            memory.resize((wire::room(w, h) + more) as usize / 4, 0);
            let mut far = Far::new(&mut memory, driver).forget_depths();
            let (_, got, _) = any_cube_on(picture_programs(), &mut far, w, h);
            assert!(got == want && (far.by_card() || more == 0), "{w} x {h}");
        }
        // With sides the program makes up from uniform numbers.
        let (_, want, _) = any_cube_on(dream_programs(), &mut Reference, w, h);
        let mut far = Far::new(&mut memory, driver).forget_depths();
        let (_, got, _) = any_cube_on(dream_programs(), &mut far, w, h);
        assert!(got == want && far.by_card() && far.whole == 1, "{w} x {h}");
    }
}

/// Worked out once more, in another way.
#[test]
fn textures_are_looked_up_as_they_say() {
    let mut seed = 5u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed ^ seed >> 15
    };
    let all = [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp];
    for round in 0..40000 {
        let (width, height) = (1 + next() % 9, 1 + next() % 9);
        let pitch = width + next() % 3;
        let texels: Vec<u32> = (0..pitch * height).map(|_| next()).collect();
        let look = Look {
            rgba: next() % 2 == 0,
            depth: false,
            linear: round % 2 == 0,
            wrap: [all[next() as usize % 3], all[next() as usize % 3]],
            small: None,
        };
        let t = Texture {
            width,
            height,
            pitch,
            texels: &texels,
            look,
            levels: 1,
            cube: false,
        };
        assert!(t.fits());
        let [u, v] = [(); 2].map(|_| (next() % 80_000) as f32 / 10_000.0 - 4.0);
        // Each texel once, by its own steps from one to the next.
        let go = |i: i64, n: u32, w: Wrap| {
            let (mut at, mut up) = (0i64, true);
            for _ in 0..i.rem_euclid(2 * i64::from(n)) {
                match (w, up) {
                    (Wrap::Mirror, true) if at + 1 == n.into() => up = false,
                    (Wrap::Mirror, false) if at == 0 => up = true,
                    (_, true) => at = (at + 1) % i64::from(n),
                    _ => at -= 1,
                }
            }
            let clamped = i.max(0).min(i64::from(n) - 1);
            if w == Wrap::Clamp { clamped } else { at }
        };
        let texel = |x: i64, y: i64, c: usize| {
            let (x, y) = (go(x, width, look.wrap[0]), go(y, height, look.wrap[1]));
            let mut b = texels[(y * i64::from(pitch) + x) as usize].to_le_bytes();
            if !look.rgba {
                b.swap(0, 2);
            }
            f64::from(b[c]) / 255.0
        };
        let (x, y) = (
            f64::from(u) * f64::from(width),
            f64::from(v) * f64::from(height),
        );
        let got = t.at(u, v);
        for (c, &got) in got.iter().enumerate() {
            let want = if look.linear {
                let (x, y) = (x - 0.5, y - 0.5);
                let (l, a) = (x.floor(), y.floor());
                let (fx, fy) = (x - l, y - a);
                let line = |y| texel(l as i64, y, c) * (1.0 - fx) + texel(l as i64 + 1, y, c) * fx;
                line(a as i64) * (1.0 - fy) + line(a as i64 + 1) * fy
            } else {
                // So near a line between two that either may count.
                let edge = |v: f64| (v - v.round()).abs() < 1e-5;
                if edge(x) || edge(y) {
                    continue;
                }
                texel(x.floor() as i64, y.floor() as i64, c)
            };
            // Half a step of 1/256 each way.
            let room = if look.linear { 0.0041 } else { 1e-6 };
            assert!(
                (f64::from(got) - want).abs() < room,
                "{u} {v} {look:?} {got} {want}"
            );
        }
    }
    let one = Texture {
        width: 1,
        height: 1,
        pitch: 1,
        texels: &[0x8040_20ff],
        look: Look {
            rgba: true,
            depth: false,
            linear: true,
            wrap: [Wrap::Mirror, Wrap::Repeat],
            small: None,
        },
        levels: 1,
        cube: false,
    };
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -1e20] {
        let color = [1.0, 32.0 / 255.0, 64.0 / 255.0, 128.0 / 255.0];
        assert_eq!(one.at(v, v), color);
    }
    for bad in [
        Texture { width: 0, ..one },
        Texture { height: 2, ..one },
        Texture { pitch: 0, ..one },
        Texture { width: 5000, ..one },
    ] {
        assert!(!bad.fits());
    }
}

#[test]
fn programs_look_things_up() {
    let texels: Vec<u32> = (0..35u32).map(|n| n.wrapping_mul(0x9e37_79b9)).collect();
    let first = Texture {
        width: 7,
        height: 5,
        pitch: 7,
        texels: &texels,
        look: Look {
            rgba: false,
            depth: false,
            linear: true,
            wrap: [Wrap::Repeat, Wrap::Clamp],
            small: None,
        },
        levels: 1,
        cube: false,
    };
    let second = Texture {
        width: 3,
        height: 9,
        pitch: 3,
        look: Look {
            rgba: true,
            depth: false,
            linear: false,
            wrap: [Wrap::Mirror; 2],
            small: None,
        },
        ..first
    };
    for code in both!("lookup.frag") {
        let p = Program::new(&code, Stage::Fragment).unwrap();
        assert_eq!(p.textures.len(), 2);
        // Another order than the program's, and one it does not know.
        let given = [(1 << 16, second), (9, first), (3, first)];
        let mut m = Machine::new(&p, &[], &given);
        let place = |lane: usize, n: usize| (lane * 4 + n) as f32 * 0.173 - 2.0;
        for i in &p.inputs {
            let v = |lane| place(lane, i.component as usize).to_bits();
            m.regs[i.reg as usize] = core::array::from_fn(v);
        }
        assert_eq!(m.run(0x7fff).unwrap(), 0x7fff);
        (0..15).for_each(|lane| {
            let [x, y, z, w] = [0, 1, 2, 3].map(|n| place(lane, n));
            let (one, two) = (first.at(x, y), first.at(y, x));
            let a: [f32; 4] = core::array::from_fn(|n| 0.5 * (one[n] + two[n]));
            let b = second.at(z + a[0] * 0.25, w + a[1] * 0.25);
            let want = [a[0] * b[3], a[1] * b[3], a[2] * b[3], b[0]];
            for o in &p.outputs {
                let got = m.regs[o.reg as usize][lane].f();
                near(got, want[o.component as usize], "a color");
            }
        });
        // Not given: black.
        let mut m = Machine::new(&p, &[], &given[..1]);
        m.run(1).unwrap();
        let colors = p.outputs.iter().filter(|o| o.component < 3);
        colors.for_each(|o| assert_eq!(m.regs[o.reg as usize][0].f(), 0.0));
        assert!(Program::new(&code, Stage::Vertex).is_err());
    }
}

#[test]
fn without_a_driver_the_processor_draws() {
    let want = cube_on(&mut Reference, 100, 90).1;
    for (fail, tries) in [(wire::Fail::Refused, 6), (wire::Fail::Gone, 1)] {
        let mut asked = 0;
        let mut memory = vec![0; wire::room(100, 90) as usize / 4];
        // It may have changed the picture before it gave up.
        let mut far = Far::new(&mut memory, |m, words| {
            asked += 1;
            m[words..].fill(3);
            Err(fail)
        })
        .forget_depths();
        for _ in 0..3 {
            assert!(cube_on(&mut far, 100, 90).1 == want && !far.by_card());
        }
        drop(far);
        assert_eq!(asked, tries);
    }
    // Too little memory: not even asked.
    let mut memory = vec![0; 9000];
    let mut far = Far::new(&mut memory, |_, _| panic!("asked")).forget_depths();
    assert!(cube_on(&mut far, 100, 90).1 == want);
}

#[test]
fn every_state_arrives_as_it_was() {
    let [vertex, pixel] = cube_programs();
    let s = scene::Scene::new(&vertex, &pixel).unwrap();
    let mut memory = vec![0; wire::room(240, 240) as usize / 4];
    let mut far = (Far::new(&mut memory, |_, _| Ok(())).forget_depths()).finished_corners();
    s.check(&mut far).ok();
    drop(far);
    // Every value of the words with choices: refused, or the same again.
    let words = 12 + memory[3] as usize + memory[5] as usize;
    let whole = memory.len() + 60000;
    let mut good = 0;
    let mut order = memory[..words].to_vec();
    assert!(wire::read(&order, whole).is_ok());
    for at in 6..10 {
        for v in 0..1 << 13 {
            let old = std::mem::replace(&mut order[at], v);
            if let Ok(o) = wire::read(&order, whole) {
                good += 1;
                let again = wire::pack(&o.state);
                assert!(again[at - 6] == v || o.state.depth.is_none() || o.state.blend.is_none());
            }
            order[at] = old;
        }
    }
    assert!(good > 500, "{good}");
}

#[test]
fn a_false_order_is_refused() {
    false_orders(cube_programs(), 0, 0);
    false_orders(picture_programs(), 1, 0);
    false_orders(dream_programs(), 0, 1);
}
fn false_orders([vertex, pixel]: [Vec<u32>; 2], textures: usize, buffers: usize) {
    let s = scene::Scene::new(&vertex, &pixel).unwrap();
    let room = wire::room(240, 240) + wire::texture_room(scene::PICTURE, scene::PICTURE);
    let mut memory = vec![0; room as usize / 4];
    let mut words = 0;
    let far = Far::new(&mut memory, |_, n| {
        words = n;
        Ok(())
    });
    s.check(&mut far.forget_depths().finished_corners()).ok();
    let head = 12 + textures * 4 + buffers * 3;
    let order = memory[..words].to_vec();
    let o = wire::read(&order, memory.len()).unwrap();
    assert_eq!((o.textures.len(), o.uniforms.len()), (textures, buffers));
    let whole = memory.len();
    assert!(wire::read(&order, whole).is_ok());
    for n in 0..words {
        assert!(wire::read(&order[..n], whole).is_err());
    }
    let mut seed = 11u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let (mut refused, mut fine) = (0, 0);
    for round in 0..60000 {
        let mut order = order.clone();
        let at = if round % 2 == 0 {
            next(head)
        } else {
            next(words)
        };
        order[at] = match next(5) {
            0 => next(1 << 24) as u32,
            1 => order[at] ^ 1 << next(32),
            2 => u32::MAX,
            3 => order[next(words)],
            _ => next(40) as u32,
        };
        let Ok(o) = wire::read(&order, whole) else {
            refused += 1;
            continue;
        };
        fine += 1;
        let pixels = o.width as usize * o.height as usize;
        assert!(pixels != 0 && pixels <= wire::MOST_PIXELS);
        assert!(o.picture >= words && o.picture + pixels <= whole);
        assert!(o.corners.len() % (o.each * 3) == 0 && o.program.len() <= wire::MOST_PROGRAM);
        assert!(o.corners.iter().all(|v| f32::from_bits(*v).is_finite()));
        let uniforms: usize = o.uniforms.iter().map(|u| u.len()).sum();
        assert!(uniforms <= wire::MOST_UNIFORMS && o.uniforms.len() <= wire::MOST_BUFFERS);
        for t in &o.textures {
            let end = t.at + t.words();
            assert!(t.at >= words && end <= whole && t.words() > 0);
            assert!(end <= o.picture || t.at >= o.picture + pixels);
        }
    }
    assert!(refused > 10000 && fine > 10000, "{refused} {fine}");
}

/// Printed for scripts/test-cube.py.
#[test]
fn the_same_everywhere() {
    let all = check().unwrap();
    let mut sums: Vec<u32> = all.iter().map(|a| a.1).collect();
    all.iter()
        .for_each(|(name, sum)| std::println!("cube: part {name} {sum:08x}"));
    sums.sort();
    sums.dedup();
    // Only the one program in its two forms gives one number twice.
    let sum = |name| all.iter().find(|a| a.0 == name).unwrap().1;
    assert_eq!(sum("calc"), sum("calc-as-written"));
    assert_eq!(sums.len(), all.len() - 1);
}

// ---- Levels, cubes, neighbours, parts (step C3) ----

#[test]
fn levels_lie_beside_each_other() {
    for width in (1..70).chain([100, 127, 128, 255, 1000]) {
        for height in (1..70).step_by(3).chain([128, 513, width]) {
            for cube in [false, true] {
                let levels = texture::Layout::most_levels(width, height);
                for levels in [1, 2, levels / 2, levels] {
                    let l = Layout {
                        width,
                        height,
                        levels,
                        cube,
                    };
                    if !l.fits() {
                        assert!(levels == 0 || levels > 1 && width.max(height) == 1 || cube);
                        continue;
                    }
                    let pitch = width.next_multiple_of(16);
                    assert!(l.wide() <= pitch, "{l:?}");
                    let lines = l.words() as u32 / pitch;
                    assert!(l.lines() <= lines && (l.words() as u32).is_multiple_of(pitch));
                    let mut areas = Vec::new();
                    for side in 0..l.sides() {
                        for level in 0..levels {
                            let ((x, y), (w, h)) = (l.place(side, level), l.size(level));
                            assert!(x + w <= l.wide() && y + h <= l.lines());
                            assert!((x, y) == (0, 0) || x % 4 == 0 && y % 4 == 0);
                            areas.push((x, y, w, h));
                        }
                    }
                    for (n, a) in areas.iter().enumerate() {
                        for b in &areas[..n] {
                            let apart = a.0 >= b.0 + b.2
                                || b.0 >= a.0 + a.2
                                || a.1 >= b.1 + b.3
                                || b.1 >= a.1 + a.3;
                            assert!(apart, "{l:?} {a:?} {b:?}");
                        }
                    }
                }
            }
        }
    }
    // The room it may take: a cube of 512 with all levels.
    let l = Layout {
        width: 512,
        height: 512,
        levels: 10,
        cube: true,
    };
    assert!(l.room() < 10 << 20);
}

const BOTH: Option<Small> = Some(Small {
    linear: true,
    levels: Levels::Linear,
});

/// A number that says where in a cube a direction is, without a jump
/// anywhere.
fn around(d: [f32; 3]) -> u32 {
    let most = d.iter().fold(0f32, |m, v| m.max(v.abs()));
    let byte = |v: f32| ((v / most + 1.0) * 127.5).round() as u32;
    byte(d[0]) << 16 | byte(d[1]) << 8 | byte(d[2]) | 0xff00_0000
}

#[test]
fn a_cube_has_no_seams() {
    let layout = Layout {
        width: 16,
        height: 16,
        levels: 1,
        cube: true,
    };
    let texels = layout.fill(|s, x, y| around(layout.direction(s, x, y)));
    let mut seed = 3u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 8_388_608.0 - 1.0
    };
    for round in 0..30000 {
        let mut d = [next(), next(), next()];
        // Many just at an edge or a corner.
        if round % 3 != 0 {
            let axis = round % 9 / 3;
            d[axis] = 1.0;
            d[(axis + 1) % 3] = -1.0 + next() * 0.02;
        }
        if round % 5 == 0 {
            d = d.map(|v| v.signum() * (1.0 + 0.02 * v));
        }
        for linear in [false, true] {
            let t = Texture {
                width: 16,
                height: 16,
                pitch: 16,
                texels: &texels,
                look: Look {
                    linear,
                    ..Look::default()
                },
                cube: true,
                ..Texture::default()
            };
            assert!(t.fits());
            let got = t.look_up(d, 0.0);
            let want = around(d);
            for (n, shift) in [16, 8, 0].into_iter().enumerate() {
                let want = (want >> shift & 255) as f32 / 255.0;
                // Half a texel, and for a mixture only what it cuts off
                // at the edges of the cube.
                let room = if linear { 0.034 } else { 0.036 };
                assert!(
                    (got[n] - want).abs() < room,
                    "{d:?} {linear} {n} {got:?} {want}"
                );
            }
        }
    }
    // Each side as WebGL, Vulkan and Direct3D draw it.
    let side = |d: [f32; 3]| {
        let t = Texture {
            width: 16,
            height: 16,
            pitch: 16,
            texels: &layout.fill(|s, x, y| s << 16 | x << 8 | y),
            cube: true,
            ..Texture::default()
        };
        let c = t.look_up(d, 0.0).map(|v| (v * 255.0).round() as u32);
        (c[0], c[1], c[2])
    };
    let (a, b) = (9.0 / 16.0, -5.0 / 16.0);
    assert_eq!(side([1.0, a, b]), (0, 10, 3));
    assert_eq!(side([-2.0, 2.0 * a, 2.0 * b]), (1, 5, 3));
    assert_eq!(side([a, 1.0, b]), (2, 12, 5));
    assert_eq!(side([a, -1.0, b]), (3, 12, 10));
    assert_eq!(side([a, b, 1.0]), (4, 12, 10));
    assert_eq!(side([a, b, -1.0]), (5, 3, 10));
}

#[test]
fn the_level_decides_what_is_seen() {
    let layout = Layout {
        width: 32,
        height: 8,
        levels: 6,
        cube: false,
    };
    // Each level one brightness: 40 more than the one before.
    let mut texels = vec![0; (layout.wide() * layout.lines()) as usize];
    for level in 0..layout.levels {
        let ((x, y), (w, h)) = (layout.place(0, level), layout.size(level));
        for n in 0..w * h {
            let at = (y + n / w) * layout.wide() + x + n % w;
            texels[at as usize] = (level * 40 + 20) * 0x0101_0101;
        }
    }
    let at = |level: f32, small: Option<Small>| {
        let t = Texture {
            width: 32,
            height: 8,
            pitch: layout.wide(),
            texels: &texels,
            look: Look {
                small,
                ..Look::default()
            },
            levels: 6,
            cube: false,
        };
        assert!(t.fits());
        t.look_up([0.3, 0.7, 0.0], level)[1] * 255.0
    };
    let small = |levels| {
        Some(Small {
            linear: false,
            levels,
        })
    };
    for n in -40..200 {
        let level = n as f32 / 16.0;
        let kept = level.clamp(0.0, 5.0);
        assert_eq!(at(level, None).round(), 20.0);
        assert_eq!(at(level, small(Levels::First)).round(), 20.0);
        let nearest = (kept + 0.5).floor().min(5.0) * 40.0 + 20.0;
        assert_eq!(at(level, small(Levels::Nearest)).round(), nearest);
        assert!((at(level, small(Levels::Linear)) - (kept * 40.0 + 20.0)).abs() < 0.1);
    }
    assert_eq!(at(f32::NAN, BOTH).round(), 20.0);
    assert_eq!(at(f32::INFINITY, BOTH).round(), 220.0);
}

/// One triangle over all of a picture, or whatever `corners` are, drawn
/// with one of the programs in `shaders/`.
fn sheet(
    pixel: &[u32],
    corners: &[[f32; 8]],
    textures: &[(u32, Texture)],
    side: u32,
    part: (Area, Option<Area>),
) -> Vec<u32> {
    let p = flat(pixel, State::default());
    let vertices = bytes(corners.as_flattened());
    let draw = Draw {
        topology: Topology::Triangles,
        vertices: &vertices,
        indices: Indices::None { first: 0 },
        count: corners.len() as u32,
        uniforms: &[],
        textures,
        viewport: part.0,
        scissor: part.1,
        live: crate::Live::default(),
    };
    let mut color = vec![7; (side * side) as usize];
    let mut to = Target {
        width: side,
        height: side,
        pitch: side,
        color: &mut color,
        depth: None,
        stencil: None,
    };
    Reference.draw(&p, &draw, &mut to).unwrap();
    color
}
fn all_over(of: impl Fn(f32, f32) -> [f32; 4]) -> [[f32; 8]; 3] {
    [(-1.0, -1.0), (3.0, -1.0), (-1.0, 3.0f32)].map(|(x, y)| {
        let [a, b, c, d] = of((x + 1.0) * 0.5, (y + 1.0) * 0.5);
        [x, y, 0.5, 1.0, a, b, c, d]
    })
}

#[test]
fn a_program_finds_its_level_itself() {
    let layout = Layout {
        width: 64,
        height: 64,
        levels: 7,
        cube: false,
    };
    let mut texels = vec![0; (layout.wide() * layout.lines()) as usize];
    let cube = Layout {
        cube: true,
        ..layout
    };
    let mut sky = vec![0; (cube.wide() * cube.lines()) as usize];
    for (l, to) in [(layout, &mut texels), (cube, &mut sky)] {
        for (side, level) in (0..l.sides()).flat_map(|s| (0..7).map(move |v| (s, v))) {
            let ((x, y), (w, h)) = (l.place(side, level), l.size(level));
            for n in 0..w * h {
                let at = (y + n / w) * l.wide() + x + n % w;
                to[at as usize] = level * 32 * 0x0101_0101;
            }
        }
    }
    let texture = |texels, cube| Texture {
        width: 64,
        height: 64,
        pitch: layout.wide(),
        texels,
        look: Look {
            linear: true,
            small: BOTH,
            ..Look::default()
        },
        levels: 7,
        cube,
    };
    let side = 32;
    let whole = ((0, 0, side, side), None);
    for (times, level) in [
        (0.25, 0.0),
        (0.5, 0.0),
        (1.0, 1.0),
        (2.0, 2.0),
        (3.0, 2.585),
        (40.0, 6.0),
    ] {
        for code in both!("floor.frag") {
            // `times` over a picture half as wide: so many texels a pixel.
            let corners = all_over(|x, y| [x * times, y * times * 0.3, 0.0, 0.0]);
            let got = sheet(
                &code,
                &corners,
                &[(0, texture(&texels, false))],
                side,
                whole,
            );
            for v in &got {
                let is = (v >> 8 & 255) as f32 / 32.0;
                assert!((is - level).abs() < 0.03, "{times}: {is} for {level}");
            }
        }
    }
    // A side of the cube fills the picture: 2 texels a pixel; closer, 1.
    for (times, level) in [(1.0, 1.0), (0.5, 0.0)] {
        for code in both!("sky.frag") {
            for turned in 0..3 {
                let corners = all_over(|x, y| {
                    let mut d = [(x - 0.5) * times * 6.0, (y - 0.5) * times * 6.0, 3.0, 0.0];
                    d[..3].rotate_left(turned);
                    d
                });
                let got = sheet(&code, &corners, &[(0, texture(&sky, true))], side, whole);
                for v in &got {
                    let is = (v >> 8 & 255) as f32 / 32.0;
                    assert!((is - level).abs() < 0.05, "{times}: {is} for {level}");
                }
            }
        }
    }
}

#[test]
fn neighbours_say_how_steep_it_is() {
    // Thin triangles, so that most squares are cut by an edge.
    let mut corners = Vec::new();
    let of = |x: f32, y: f32| [0.1 + 0.4 * x + 0.1 * y, 0.2 + 0.2 * x + 0.5 * y, 0.0, 0.0];
    for n in 0..12 {
        let y = n as f32 / 7.0 - 0.95;
        for (x, y) in [(-0.93, y), (0.96, y + 0.07), (0.91, y + 0.11)] {
            let [a, b, c, d] = of((x + 1.0) * 0.5, (y + 1.0) * 0.5);
            corners.push([x, y, 0.5, 1.0, a, b, c, d]);
        }
    }
    let side = 64;
    let whole = ((0, 0, side, side), None);
    let mut last: Option<Vec<u32>> = None;
    for code in both!("rings.frag") {
        assert!(
            Program::new(&code, Stage::Fragment)
                .unwrap()
                .asks_neighbours()
        );
        let got = sheet(&code, &corners, &[], side, whole);
        let mut seen = 0;
        for (n, &v) in got.iter().enumerate().filter(|(_, v)| **v != 7) {
            // The same sums, pixel by pixel of the square it is in.
            let far = |x: u32, y: u32| {
                let part = |v: u32| (v as f32 + 0.5) / side as f32;
                let [a, b, ..] = of(part(x), part(y)).map(|v| v * 6.0 - 3.0);
                a * a + b * b
            };
            let (x, y) = ((n as u32 % side) & !1, (n as u32 / side) & !1);
            let (dx, dy) = (far(x + 1, y) - far(x, y), far(x, y + 1) - far(x, y));
            for (shift, d) in [(8, dx), (0, dy)] {
                let want = ((0.5 + d * 2.0).clamp(0.0, 1.0) * 255.0) as i32;
                assert!(
                    (want - (v >> shift & 255) as i32).abs() < 3,
                    "{n} {v:x} {want}"
                );
            }
            seen += 1;
        }
        assert!(seen > 300, "{seen}");
        assert!(last.replace(got.clone()).is_none_or(|l| l == got));
    }
    for code in both!("steps.frag") {
        assert!(Program::new(&code, Stage::Fragment).unwrap().kills);
        let got = sheet(&code, &all_over(|x, y| [x, y, 0.0, 1.0]), &[], side, whole);
        assert!(got.contains(&7) && got.iter().any(|v| *v != 7));
        assert!(Program::new(&code, Stage::Vertex).is_err());
    }
}

#[test]
fn textures_without_levels_cost_what_they_did() {
    for code in both!("floor.frag").into_iter().chain(both!("sky.frag")) {
        let p = Program::new(&code, Stage::Fragment).unwrap();
        let ops = |p: &Program| p.blocks.iter().map(|b| b.ops.len()).sum::<usize>();
        assert!(p.asks_neighbours());
        let without = p.with_levels(0);
        assert!(!without.asks_neighbours());
        // A cube's place is divided by its largest number.
        assert!(
            ops(&without) <= if p.cubes == 0 { 8 } else { 18 },
            "{}",
            ops(&without)
        );
    }
}

#[test]
fn a_part_of_a_picture_is_a_picture_of_its_own() {
    let [code, _] = both!("smooth.frag");
    let corners = all_over(|x, y| [x, y, 1.0 - x, 1.0]);
    let (side, small) = (64u32, 24u32);
    let whole = |side| ((0, 0, side, side), None);
    let own = sheet(&code, &corners, &[], small, whole(small));
    for (x, y) in [(7, 9), (0, 0), (-5, 50), (40, -8), (52, 52)] {
        for scissor in [None, Some((11, 3, 30, 44)), Some((-7, -7, 1000, 60))] {
            let got = sheet(&code, &corners, &[], side, ((x, y, small, small), scissor));
            for (n, &v) in got.iter().enumerate() {
                let at = [n as i32 % 64, n as i32 / 64];
                let (sx, sy, sw, sh) = scissor.unwrap_or((0, 0, 64, 64));
                let (a, b) = (at[0] - x, at[1] - y);
                let there = (0..24).contains(&a)
                    && (0..24).contains(&b)
                    && (sx..sx + sw as i32).contains(&at[0])
                    && (sy..sy + sh as i32).contains(&at[1]);
                let want = if there { own[(b * 24 + a) as usize] } else { 7 };
                assert_eq!(v, want, "{x} {y} {scissor:?} {at:?}");
            }
        }
    }
}

fn room_on(by: &mut dyn Renderer, w: u32, h: u32, parts: room::Parts) -> Vec<u32> {
    let room = room::Room::new(&room_programs(), parts).unwrap();
    let mut color = vec![0xff10_1820; (w * h) as usize];
    let mut depth = vec![1.0; (w * h) as usize];
    let mut to = Target {
        width: w,
        height: h,
        pitch: w,
        color: &mut color,
        depth: Some(&mut depth),
        stencil: None,
    };
    room.draw(by, &mut to, (0.6, 0.45), 1.3).unwrap();
    color
}

#[test]
fn the_room_is_the_same_through_the_other_end() {
    for (w, h) in [(240, 240), (417, 311), (97, 200)] {
        let want = room_on(&mut Reference, w, h, room::ALL);
        if let (Ok(path), 417) = (std::env::var("ROOM_PPM"), w) {
            let mut f = std::format!("P6 {w} {h} 255\n").into_bytes();
            want.iter().for_each(|v| f.extend(&v.to_be_bytes()[1..]));
            std::fs::write(path, f).unwrap();
        }
        let mut memory = vec![0; (wire::room(w, h) + room::room()) as usize / 4];
        let mut far = Far::new(&mut memory, driver).forget_depths();
        let got = room_on(&mut far, w, h, room::ALL);
        assert!(got == want && far.by_card(), "{w} x {h}");
        assert_eq!(far.whole, far.drew[0]);
    }
}

#[test]
fn older_orders_stay_as_they_were() {
    // Each kind of cube, and what the first word of its order says.
    let cubes = [cube_programs(), picture_programs(), dream_programs()];
    for (programs, version) in cubes.into_iter().zip([1, 2, 3]) {
        let mut memory = vec![0; 1 << 17];
        let far = Far::new(&mut memory, |_, _| Ok(())).forget_depths();
        let mut far = far.finished_corners();
        any_cube_on(programs, &mut far, 100, 90).0.unwrap();
        drop(far);
        assert_eq!(memory[0], 0x5333_4400 + version);
    }
}

#[test]
fn a_false_order_of_the_fourth_kind_is_refused() {
    let (w, h) = (100, 90);
    let mut orders: Vec<Vec<u32>> = Vec::new();
    let mut memory = vec![0; (wire::room(w, h) + room::room()) as usize / 4];
    let whole = memory.len();
    let far = Far::new(&mut memory, |m, n| {
        orders.push(m[..n].to_vec());
        Ok(())
    });
    let mut far = far.forget_depths().finished_corners();
    room_on(&mut far, 240.min(w), h, room::ALL);
    drop(far);
    room_on(
        &mut Far::new(&mut vec![0; whole * 2], |m, n| {
            orders.push(m[..n].to_vec());
            Ok(())
        })
        .forget_depths()
        .finished_corners(),
        200,
        180,
        room::ALL,
    );
    let mut seed = 5u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let (mut refused, mut fine, mut parts, mut levels) = (0, 0, 0, 0);
    for order in &orders {
        assert!(wire::read(order, whole * 2).is_ok());
        for round in 0..9000 {
            let mut order = order.clone();
            let at = next(if round % 3 == 0 { order.len() } else { 34 });
            order[at] = match next(5) {
                0 => next(1 << 24) as u32,
                1 => order[at] ^ 1 << next(32),
                2 => u32::MAX,
                3 => order[next(34)],
                _ => next(40) as u32,
            };
            let Ok(o) = wire::read(&order, whole * 2) else {
                refused += 1;
                continue;
            };
            fine += 1;
            if let Some(p) = o.part {
                parts += 1;
                let ([l, r], [t, b]) = (p.columns, p.lines);
                assert!(l <= r && r < o.width && t <= b && b < o.height);
                let (x, y, vw, vh) = p.view;
                assert!(x <= l as i32 && y <= t as i32 && vw <= 4096 && vh <= 4096);
            }
            for t in &o.textures {
                levels += usize::from(t.levels > 1);
                let end = t.at + t.words();
                assert!(t.at >= order.len() && end <= whole * 2);
                assert!(t.layout().fits() && t.layout().wide() <= t.pitch());
                let pixels = o.width as usize * o.height as usize;
                assert!(end <= o.picture || t.at >= o.picture + pixels);
            }
        }
    }
    assert!(refused > 9000 && fine > 9000, "{refused} {fine}");
    assert!(parts > 1000 && levels > 1000, "{parts} {levels}");
}

// ---- Vertex programs for the card (step C4) ----

/// A driver that knows four versions gets the finished corners, and is soon
/// not asked twice for each draw.
#[test]
fn an_older_driver_gets_finished_corners() {
    let want = cube_on(&mut Reference, 100, 90).1;
    let mut memory = vec![0; wire::room(100, 90) as usize / 4];
    let mut asked = vec![];
    let mut far = Far::new(&mut memory, |m, words| {
        asked.push(m[0] & 15);
        if m[0] == 0x5333_4405 {
            return Err(wire::Fail::Refused);
        }
        driver(m, words)
    })
    .forget_depths();
    for _ in 0..5 {
        assert!(cube_on(&mut far, 100, 90).1 == want && far.by_card());
    }
    assert_eq!((far.drew, far.whole), ([5, 0], 0));
    drop(far);
    assert_eq!(asked, [5, 1, 5, 1, 5, 1, 1, 1]);
}

/// Every way to name corners, with vertices in front that nobody uses.
#[test]
fn vertices_arrive_whichever_way_they_are_named() {
    let vertex = words(include_bytes!("../shaders/flat.vert.O.spv"));
    let pixel = words(include_bytes!("../shaders/smooth.frag.O.spv"));
    let attributes = [(0, 4), (1, 20)].map(|(location, offset)| Attribute {
        location,
        offset,
        format: Format::Float(4),
    });
    let p = Pipeline::new(&vertex, &pixel, 40, &attributes, State::default()).unwrap();
    let mut bytes: Vec<u8> = vec![0xff; 5 * 40];
    for n in 0..7u32 {
        let (x, y) = ((n % 2) as f32 * 1.3 - 0.7, n as f32 * 0.27 - 0.8);
        let c = [n as f32 / 7.0, 0.4, 1.0 - n as f32 / 7.0, 1.0];
        let all = [f32::NAN, x, y, 0.5, 1.0, c[0], c[1], c[2], c[3], 0.0];
        all.iter().for_each(|v| bytes.extend(v.to_le_bytes()));
    }
    // The last one is cut off after what is read of it.
    bytes.truncate(12 * 40 - 4);
    let order: Vec<u32> = [5, 6, 7, 7, 6, 8, 9, 10, 11].into();
    let short: Vec<u16> = order.iter().map(|&n| n as u16).collect();
    for topology in [Topology::Triangles, Topology::Strip, Topology::Fan] {
        for indices in [
            Indices::None { first: 5 },
            Indices::U16(&short),
            Indices::U32(&order),
        ] {
            let count = if let Indices::None { .. } = indices {
                6
            } else {
                9
            };
            let d = Draw {
                topology,
                vertices: &bytes,
                indices,
                count,
                uniforms: &[],
                textures: &[],
                viewport: (0, 0, 90, 80),
                scissor: None,
                live: crate::Live::default(),
            };
            let on = |by: &mut dyn Renderer, d: &Draw| {
                let mut color = vec![0; 90 * 80];
                let mut to = Target {
                    width: 90,
                    height: 80,
                    pitch: 90,
                    color: &mut color,
                    depth: None,
                    stencil: None,
                };
                by.draw(&p, d, &mut to).map(|_| color)
            };
            let want = on(&mut Reference, &d).unwrap();
            assert!(want.iter().any(|v| *v != 0));
            let mut memory = vec![0; wire::room(90, 80) as usize / 4];
            let mut far = Far::new(&mut memory, driver);
            assert!(on(&mut far, &d).unwrap() == want && far.whole == 1);
            // One vertex too few is an error everywhere.
            let less = Draw {
                vertices: &bytes[..bytes.len() - 4],
                ..d
            };
            assert_eq!(
                on(&mut far, &less).is_err(),
                on(&mut Reference, &less).is_err()
            );
        }
    }
}

#[test]
fn a_false_order_of_the_fifth_kind_is_refused() {
    let mut orders: Vec<Vec<u32>> = Vec::new();
    let mut memory = vec![0; (wire::room(200, 180) + room::room()) as usize / 2];
    let whole = memory.len();
    let far = Far::new(&mut memory, |m, n| {
        orders.push(m[..n].to_vec());
        Ok(())
    });
    room_on(&mut far.forget_depths(), 200, 180, room::ALL);
    let mut seed = 5u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let (mut refused, mut fine) = (0, 0);
    for order in &orders {
        assert_eq!(order[0], 0x5333_4405);
        assert!(wire::read(order, whole).is_ok());
        for n in (0..order.len()).step_by(7) {
            assert!(wire::read(&order[..n], whole).is_err());
        }
        for round in 0..9000 {
            let mut order = order.clone();
            let at = next(if round % 3 == 0 { order.len() } else { 60 });
            order[at] = match next(5) {
                0 => next(1 << 24) as u32,
                1 => order[at] ^ 1 << next(32),
                2 => u32::MAX,
                3 => order[next(60)],
                _ => next(40) as u32,
            };
            let Ok(o) = wire::read(&order, whole) else {
                refused += 1;
                continue;
            };
            fine += 1;
            // What the driver and the card rely on.
            let v = o.vertices.as_ref().unwrap();
            assert!((4..=wire::MOST_STRIDE).contains(&v.stride) && v.stride % 4 == 0);
            let there = o.corners.len() * 4 / v.stride as usize;
            assert_eq!(o.corners.len() * 4 % v.stride as usize, 0);
            assert!(v.order.len() % 3 == 0 && !v.order.is_empty());
            assert!(v.order.iter().all(|n| (*n as usize) < there));
            assert!(o.corners.len() + v.order.len() <= wire::MOST_CORNERS);
            assert_eq!(v.links.len() + 4, o.each);
            assert!(v.program.len() <= wire::MOST_PROGRAM && !v.program.is_empty());
            for a in &v.attributes {
                let (Format::Float(n) | Format::Unorm8(n)) = a.format;
                assert!((1..=4).contains(&n) && a.offset % 4 == 0);
                assert!(a.offset < v.stride);
            }
            let all = o.uniforms.iter().chain(&v.uniforms);
            assert!(all.clone().count() <= wire::MOST_BUFFERS);
            assert!(all.map(|u| u.len()).sum::<usize>() <= wire::MOST_UNIFORMS);
        }
    }
    assert!(refused > 9000 && fine > 9000, "{refused} {fine}");
}

// ---- Several draws in one order ----

const TOGETHER: u32 = 0x5333_4406;

#[test]
fn several_draws_are_one_order() {
    for (w, h) in [(240, 240), (417, 311), (97, 200)] {
        let want = room_on(&mut Reference, w, h, room::ALL);
        let mut memory = vec![0; (wire::room(w, h) + room::room()) as usize / 4];
        for raw in [true, false] {
            let mut asked = 0;
            let mut far = Far::new(&mut memory, |m, n| {
                asked += 1;
                driver(m, n)
            });
            far = far.forget_depths().together();
            if !raw {
                far = far.finished_corners();
            }
            assert!(room_on(&mut far, w, h, room::ALL) == want && far.by_card());
            let draws = far.drew[0];
            assert!(draws >= 6 && far.drew[1] == 0 && far.at_once == 1);
            assert_eq!(far.whole, if raw { draws } else { 0 });
            drop(far);
            assert_eq!(asked, 1);
        }
    }
}

/// Depths that one draw leaves for the next, whoever draws.
#[test]
fn depths_stay_from_one_draw_to_the_next() {
    let size = (200, 150);
    let want = draw_crossing(&mut Reference, size).unwrap();
    let mut memory = vec![0; wire::room(200, 150) as usize / 4];
    let mut far = Far::new(&mut memory, driver).forget_depths().together();
    assert!(draw_crossing(&mut far, size).unwrap() == want);
    assert_eq!((far.at_once, far.whole, far.drew), (1, 5, [5, 0]));
    drop(far);
    // It takes all five, and each depth that is kept: without, another
    // picture.
    let mut far = Far::new(&mut memory, |m, n| {
        (2..7).for_each(|i| m[i] &= !(1 << 31));
        driver(m, n)
    });
    far = far.forget_depths().together();
    assert!(draw_crossing(&mut far, size).unwrap() != want);
    drop(far);
    // One by one the card cannot hand them on: the processor draws all.
    for together in [true, false] {
        let mut far = Far::new(&mut memory, |m, n| match m[0] {
            TOGETHER => Err(wire::Fail::Refused),
            _ => driver(m, n),
        });
        far = far.forget_depths();
        if together {
            far = far.together();
        }
        assert!(draw_crossing(&mut far, size).unwrap() == want);
        assert_eq!((far.at_once, far.drew), (0, [0, 5]));
    }
    // Who keeps the depths of every draw gets them.
    let mut far = Far::new(&mut memory, driver).together();
    assert!(draw_crossing(&mut far, size).unwrap() == want && far.at_once == 0);
}

/// An older driver is asked a few times, one without vertex programs too.
#[test]
fn a_driver_that_does_not_take_several_gets_one_by_one() {
    let (w, h) = (200, 180);
    let want = room_on(&mut Reference, w, h, room::ALL);
    let mut memory = vec![0; (wire::room(w, h) + room::room()) as usize / 4];
    let mut asked = 0;
    let mut far = Far::new(&mut memory, |m, n| {
        asked += u32::from(m[0] == TOGETHER);
        match m[0] {
            TOGETHER => Err(wire::Fail::Refused),
            _ => driver(m, n),
        }
    });
    far = far.forget_depths().together();
    for _ in 0..5 {
        assert!(room_on(&mut far, w, h, room::ALL) == want && far.by_card());
    }
    assert_eq!((far.at_once, far.drew[1]), (0, 0));
    drop(far);
    assert_eq!(asked, 6); // each time with vertex programs and without

    let mut kinds = vec![];
    let mut far = Far::new(&mut memory, |m, n| {
        kinds.push(m[0]);
        let own = m[..n].to_vec();
        let all = wire::read_all(&own, m.len()).unwrap();
        if all.iter().any(|o| o.0.vertices.is_some()) {
            return Err(wire::Fail::Refused);
        }
        driver(m, n)
    });
    far = far.forget_depths().together();
    for _ in 0..5 {
        assert!(room_on(&mut far, w, h, room::ALL) == want && far.by_card());
    }
    assert_eq!((far.at_once, far.whole, far.drew[1]), (5, 0, 0));
    drop(far);
    // One program works out all corners of a picture: refused once.
    assert_eq!(kinds, [TOGETHER; 6]);

    // Too little memory for all textures at once: not even asked.
    let mut memory = vec![0; (wire::room(w, h) as usize / 4) - (1 << 16) + (40 << 10)];
    let mut far = Far::new(&mut memory, |m, n| {
        assert_ne!(m[0], TOGETHER);
        driver(m, n)
    });
    far = far.forget_depths().together();
    assert!(room_on(&mut far, w, h, room::ALL) == want);
}

#[test]
fn a_false_order_of_the_sixth_kind_is_refused() {
    let mut orders: Vec<Vec<u32>> = Vec::new();
    let mut memory = vec![0; (wire::room(200, 180) + room::room()) as usize / 4];
    let whole = memory.len();
    for crossing in [false, true] {
        let mut far = Far::new(&mut memory, |m, n| {
            orders.push(m[..n].to_vec());
            Ok(())
        });
        far = far.forget_depths().together();
        if crossing {
            draw_crossing(&mut far, (200, 150)).unwrap();
        } else {
            room_on(&mut far, 200, 180, room::ALL);
        }
    }
    let mut seed = 5u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let (mut refused, mut fine, mut kept) = (0, 0, 0);
    for order in &orders {
        assert_eq!(order[0], TOGETHER);
        assert!(wire::read(order, whole).is_err());
        let count = order[1] as usize;
        assert_eq!(wire::read_all(order, whole).unwrap().len(), count);
        for n in (0..order.len()).step_by(7) {
            assert!(wire::read_all(&order[..n], whole).is_err());
        }
        // One within another is none.
        let mut twice = vec![TOGETHER, 1, order.len() as u32];
        twice.extend(order);
        assert!(wire::read_all(&twice, whole).is_err());
        // Where each of them begins.
        let mut heads = vec![2 + count];
        for n in 0..count - 1 {
            heads.push(heads[n] + (order[2 + n] & 0xffff) as usize);
        }
        for round in 0..20000 {
            let mut order = order.clone();
            let at = match round % 3 {
                0 => next(order.len()),
                1 => next(2 + count),
                _ => heads[next(count)] + next(60),
            };
            order[at] = match next(6) {
                0 => next(1 << 24) as u32,
                1 => order[at] ^ 1 << next(32),
                2 => u32::MAX,
                3 => order[next(60)],
                4 => order[at] ^ 1 << 31,
                _ => next(40) as u32,
            };
            let Ok(all) = wire::read_all(&order, whole) else {
                refused += 1;
                continue;
            };
            fine += 1;
            assert!(all.len() <= wire::MOST_DRAWS);
            let first = &all[0].0;
            let pixels = first.width as usize * first.height as usize;
            let mut depths = false;
            for (o, keep) in &all {
                assert_eq!(
                    (o.width, o.height, o.picture),
                    (first.width, first.height, first.picture)
                );
                assert!(o.picture >= order.len() && o.picture + pixels <= whole);
                for t in &o.textures {
                    let end = t.at + t.words();
                    assert!(t.at >= order.len() && end <= whole);
                    assert!(end <= o.picture || t.at >= o.picture + pixels);
                }
                assert!(!keep || depths && o.state.depth.is_some());
                kept += u32::from(*keep);
                depths |= o.state.depth.is_some();
            }
        }
    }
    assert!(
        refused > 9000 && fine > 9000 && kept > 9000,
        "{refused} {fine} {kept}"
    );
}
