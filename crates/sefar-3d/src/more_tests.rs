// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Lines, points, stencils, moved depths and colours that are given.
use super::{shared::StandIn, tests::*, *};
use std::{vec, vec::Vec};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const SQUARE: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]];
/// The same, and turned around.
const TURNED: [[f32; 2]; 4] = [[1.0, -1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];

fn corner([x, y]: [f32; 2], z: f32, c: [f32; 4]) -> [f32; 8] {
    [x, y, z, 1.0, c[0], c[1], c[2], c[3]]
}
/// Pixels to what is seen, in a picture of 64 by 64.
fn seen(v: f32) -> f32 {
    v / 32.0 - 1.0
}
fn code(name: &str) -> Vec<u32> {
    words(match name {
        "flat" => include_bytes!("../shaders/flat.vert.O.spv"),
        "smooth" => include_bytes!("../shaders/smooth.frag.O.spv"),
        "holes" => include_bytes!("../shaders/holes.frag.O.spv"),
        "depth" => include_bytes!("../shaders/depth.frag.O.spv"),
        _ => panic!("{name}"),
    })
}

struct Sheet {
    wide: u32,
    high: u32,
    color: Vec<u32>,
    depth: Vec<f32>,
    stencil: Vec<u8>,
}
impl Sheet {
    fn new(wide: u32, high: u32) -> Self {
        let n = (wide * high) as usize;
        Self {
            wide,
            high,
            color: vec![0; n],
            depth: vec![1.0; n],
            stencil: vec![0; n],
        }
    }
    fn draw(&mut self, p: &Pipeline, topology: Topology, v: &[[f32; 8]], live: Live) -> Drawn {
        let vertices = bytes(v.as_flattened());
        let draw = Draw {
            topology,
            vertices: &vertices,
            indices: Indices::None { first: 0 },
            count: v.len() as u32,
            uniforms: &[],
            textures: &[],
            viewport: (0, 0, self.wide, self.high),
            scissor: None,
            live,
        };
        let mut to = Target {
            width: self.wide,
            height: self.high,
            pitch: self.wide,
            color: &mut self.color,
            depth: None,
            stencil: None,
        };
        // The same as an order, its pictures in shared memory.
        let mut memory = vec![0; 1 << 17];
        let mut by = StandIn::default();
        let (mut color, mut depth) = (to.color.to_vec(), self.depth.clone());
        let mut stencil = self.stencil.clone();
        let mut near = shared::Near {
            memory: &mut memory,
            run: Box::new(|all, words| {
                by.run(all, words);
                Ok(())
            }),
            rgba: v.len() % 2 == 1,
            turned: false,
            tiled: false,
            why: Default::default(),
        };
        let mut other = Target {
            color: &mut color,
            depth: Some(&mut depth),
            stencil: Some(&mut stencil),
            ..to
        };
        let done = near.draw(p, &draw, &mut other);
        assert!(done.is_ok(), "{done:?} {}", near.why);
        drop(near);
        to.depth = Some(&mut self.depth);
        to.stencil = Some(&mut self.stencil);
        let drawn = Reference.draw(p, &draw, &mut to).unwrap();
        assert!(self.color == color && self.stencil == stencil);
        assert!(self.depth == depth);
        drawn
    }
    fn at(&self, x: u32, y: u32) -> u32 {
        self.color[(y * self.wide + x) as usize]
    }
}
fn add() -> State {
    let all = (Factor::One, Sum::Add, Factor::One);
    State {
        blend: Some(Blend {
            color: all,
            alpha: all,
        }),
        ..State::default()
    }
}

/// Numbers that look like chance, below `n`.
struct Dice(u32);
impl Dice {
    fn below(&mut self, n: i64) -> i64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        i64::from((self.0 ^ self.0 >> 15) >> 4) % n
    }
}

/// Whether a line leaves the diamond around the middle of a pixel, worked
/// out from that sentence alone, in 1/256 of a pixel; none where it only
/// just touches it.
fn leaves(a: [i64; 2], b: [i64; 2], x: i64, y: i64) -> Option<bool> {
    let from = |p: [i64; 2]| [p[0] - (x * 256 + 128), p[1] - (y * 256 + 128)];
    let (a, b) = (from(a), from(b));
    let far = |p: [i128; 2]| p[0].abs() + p[1].abs();
    // The nearest is at an end or where one of the two is 0; each as a
    // fraction of the same length.
    let way = [b[0] - a[0], b[1] - a[1]];
    let mut nearest: Vec<(i128, i128)> =
        vec![(far(a.map(i128::from)), 1), (far(b.map(i128::from)), 1)];
    for n in 0..2 {
        let (part, whole) = (-i128::from(a[n]), i128::from(way[n]));
        if whole != 0 && (0..=whole.abs()).contains(&(part * whole.signum())) {
            let at = [0, 1]
                .map(|m| (i128::from(a[m]) * whole + part * i128::from(way[m])) * whole.signum());
            nearest.push((far(at), whole.abs()));
        }
    }
    let ends_in = far(b.map(i128::from));
    let touches = nearest.iter().any(|(v, w)| *v == 128 * w) || ends_in == 128;
    let inside = nearest.iter().any(|(v, w)| *v < 128 * w);
    match (inside, touches) {
        (true, _) if ends_in < 128 => Some(false),
        (true, false) => Some(true),
        (false, false) => Some(false),
        // Which sides belong to a diamond is told elsewhere.
        _ => None,
    }
}

#[test]
fn a_line_draws_the_diamonds_it_leaves() {
    let p = flat(&code("smooth"), add());
    let (mut dice, mut drawn, mut open) = (Dice(7), 0, 0);
    for round in 0..3000 {
        // Some from middle to middle, some short, some along the lines.
        let mut end = || {
            let v = [dice.below(64 * 256), dice.below(64 * 256)];
            v.map(|v| {
                if round % 3 == 0 {
                    v / 256 * 256 + 128
                } else {
                    v
                }
            })
        };
        let (a, mut b) = (end(), end());
        if round % 5 == 1 {
            b = [0, 1].map(|n| (a[n] + b[n] % 700 - 350).clamp(0, 64 * 256));
        }
        if round % 7 == 2 {
            b[round % 2] = a[round % 2];
        }
        let place = |p: [i64; 2]| corner(p.map(|v| seen(v as f32 / 256.0)), 0.5, [0.2; 4]);
        let mut to = Sheet::new(64, 64);
        to.draw(&p, Topology::Lines, &[place(a), place(b)], Live::default());
        for (n, got) in to.color.iter().enumerate() {
            let (x, y) = (n as i64 % 64, n as i64 / 64);
            let Some(want) = leaves(a, b, x, y) else {
                open += 1;
                continue;
            };
            assert!(*got == 0 || *got == 0x3333_3333, "{a:?} {b:?}: twice");
            assert_eq!(*got != 0, want, "{a:?} to {b:?}: {x},{y}");
            drawn += u32::from(want);
        }
    }
    assert!(drawn > 50_000 && open < drawn / 10, "{drawn} {open}");
}

#[test]
fn a_strip_draws_no_pixel_twice_and_leaves_no_gap() {
    let p = flat(&code("smooth"), add());
    let mut dice = Dice(3);
    for _ in 0..200 {
        // Always more to the right than up or down: a steep one that turns
        // back between two diamonds may leave one of them twice.
        let mut at = [dice.below(256), dice.below(64 * 256)];
        let mut all = vec![at];
        while at[0] < 60 * 256 {
            let far = 300 + dice.below(2000);
            at[0] += far;
            at[1] = (at[1] + dice.below(2 * far) - far).clamp(1, 64 * 256 - 1);
            all.push(at);
        }
        let v: Vec<_> = (all.iter())
            .map(|p| corner(p.map(|v| seen(v as f32 / 256.0)), 0.5, [0.2; 4]))
            .collect();
        let mut to = Sheet::new(64, 64);
        to.draw(&p, Topology::LineStrip, &v, Live::default());
        assert!(to.color.iter().all(|v| [0, 0x3333_3333].contains(v)));
        for x in 1..60 {
            assert!((0..64).any(|y| to.at(x, y) != 0), "nothing in {x}");
        }
    }
}

#[test]
fn a_line_carries_numbers_and_depths() {
    // Twice as far away at its end: the middle of the screen is a third.
    let p = flat(
        &code("smooth"),
        State {
            depth: Some(Depth {
                test: Compare::Less,
                write: true,
            }),
            ..State::default()
        },
    );
    let mut to = Sheet::new(64, 8);
    let v = [
        [-1.0, 0.05, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        [2.0, 0.1, 1.0, 2.0, 1.0, 0.0, 0.0, 1.0],
    ];
    let live = Live {
        depths: [0.25, 0.75],
        // Not for lines.
        offset: Offset {
            steps: 1e6,
            slope: 1e3,
            least: 0.0,
        },
        ..Live::default()
    };
    let drawn = to.draw(&p, Topology::Lines, &v, live);
    assert_eq!((drawn.triangles, drawn.pixels), (1, 64));
    for x in 0..64 {
        let t = (x as f32 + 0.5) / 64.0;
        let part = t / (2.0 - t);
        let red = to.at(x, 4) >> 16 & 255;
        assert!((red as f32 - part * 255.0).abs() <= 1.0, "{x}: {red}");
        let depth = to.depth[(4 * 64 + x) as usize];
        assert!(
            (depth - (0.25 + t * 0.5 * 0.5)).abs() < 1e-5,
            "{x}: {depth}"
        );
    }
    // What begins behind the eye is cut there.
    let mut to = Sheet::new(64, 8);
    let v = [
        [-3.0, 0.0, -1.0, -1.0, 0.0, 0.0, 0.0, 1.0],
        [1.0, 0.1, 0.5, 1.0, 1.0, 0.0, 0.0, 1.0],
    ];
    assert!(to.draw(&p, Topology::Lines, &v, Live::default()).pixels > 0);
    assert!(to.depth.iter().all(|d| (0.0..=1.0).contains(d)));
}

#[test]
fn a_point_is_a_square() {
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let [vertex, pixel] = [
        words(include_bytes!("../shaders/point.vert.O.spv")),
        words(include_bytes!("../shaders/point.frag.O.spv")),
    ];
    let p = Pipeline::new(&vertex, &pixel, 32, &attributes, State::default()).unwrap();
    let mut dice = Dice(11);
    for round in 0..400 {
        // Some reach over an edge, some are wider than there may be.
        let at = [0, 1].map(|_| dice.below(64 * 256) as f32 / 256.0);
        let size = match round % 4 {
            0 => 1.0 + dice.below(8) as f32,
            1 => dice.below(300) as f32 / 256.0,
            2 => 1.0 + dice.below(40 * 128) as f32 / 128.0,
            _ => 200.0 + dice.below(100) as f32,
        };
        let mut to = Sheet::new(64, 64);
        let v = corner(at.map(seen), 0.5, [0.0, 0.0, 1.0, size]);
        to.draw(&p, Topology::Points, &[v], Live::default());
        let size = size.clamp(1.0, MOST_POINT);
        for (x, y) in (0..64).flat_map(|y| (0..64).map(move |x| (x, y))) {
            let within = [x, y].map(|v| v as f32 + 0.5);
            let within = [0, 1].map(|n| (within[n] - at[n]) / size + 0.5);
            let inside = within.iter().all(|v| (0.0..1.0).contains(v));
            let got = to.at(x, y);
            assert_eq!(got != 0, inside, "{at:?}, {size}: {x},{y}");
            if inside {
                let near = |shift: u32, want: f32| {
                    ((got >> shift & 255) as f32 - want * 255.0).abs() <= 1.0
                };
                assert!(near(16, within[0]) && near(8, within[1]) && got & 255 == 255);
            }
        }
    }
    // In front of the eye and behind the end nothing is drawn; a middle
    // beside the picture is.
    let mut to = Sheet::new(64, 64);
    for (v, seen) in [
        ([0.0, 0.0, -0.1, 1.0], false),
        ([0.0, 0.0, 1.1, 1.0], false),
        ([0.0, 0.0, 0.5, -1.0], false),
        ([-1.1, 0.0, 0.5, 1.0], true),
    ] {
        let v = [v[0], v[1], v[2], v[3], 0.0, 0.0, 1.0, 16.0];
        let pixels = to.draw(&p, Topology::Points, &[v], Live::default()).pixels;
        assert_eq!(pixels > 0, seen, "{v:?}");
    }
}

#[test]
fn stencils_change_as_they_say() {
    let all = [
        (Change::Keep, 0, 0),
        (Change::Zero, 0, 0),
        (Change::Replace, 0, 0),
        (Change::Up, 1, 255),
        (Change::Down, 0, 254),
        (Change::Invert, 255, 0),
        (Change::UpAround, 1, 0),
        (Change::DownAround, 255, 254),
    ];
    let tests = [
        (Compare::Never, [false; 3]),
        (Compare::Less, [true, false, false]),
        (Compare::Equal, [false, true, false]),
        (Compare::LessEqual, [true, true, false]),
        (Compare::Greater, [false, false, true]),
        (Compare::NotEqual, [true, false, true]),
        (Compare::GreaterEqual, [false, true, true]),
        (Compare::Always, [true; 3]),
    ];
    let always = Stencil {
        test: Compare::Always,
        fail: Change::Keep,
        behind: Change::Keep,
        pass: Change::Keep,
    };
    let depth = Some(Depth {
        test: Compare::Less,
        write: false,
    });
    let draw = |face: [Stencil; 2], marks: Marks, old: u8, z: f32, turned: bool| {
        let state = State {
            depth,
            stencil: Some(face),
            // In a picture that goes down, against the clock is `TURNED`.
            front_against_clock: false,
            ..State::default()
        };
        let mut to = Sheet::new(4, 4);
        to.stencil.fill(old);
        to.depth.fill(0.5);
        let square = if turned { TURNED } else { SQUARE };
        let v = square.map(|p| corner(p, z, RED));
        let live = Live {
            marks: [marks; 2],
            ..Live::default()
        };
        let pixels = to
            .draw(&flat(&code("smooth"), state), Topology::Strip, &v, live)
            .pixels;
        assert!(to.stencil.iter().all(|s| *s == to.stencil[0]));
        assert_eq!(to.at(2, 2) != 0, pixels == 16);
        (to.stencil[0], pixels == 16)
    };
    let whole = |value| Marks {
        read: 255,
        write: 255,
        value,
    };
    for (change, low, high) in all {
        for (old, new) in [(0, low), (255, high)] {
            let marks = whole(0x5a);
            let new = match change {
                Change::Keep => old,
                Change::Replace => 0x5a,
                _ => new,
            };
            // Each of the three places where one may be.
            let pass = Stencil {
                pass: change,
                ..always
            };
            assert_eq!(draw([pass, always], marks, old, 0.2, false), (new, true));
            let behind = Stencil {
                behind: change,
                ..always
            };
            assert_eq!(draw([behind, always], marks, old, 0.7, false), (new, false));
            let fail = Stencil {
                test: Compare::Never,
                fail: change,
                ..always
            };
            assert_eq!(draw([fail, always], marks, old, 0.2, false), (new, false));
            // The other face has its own.
            assert_eq!(draw([always, pass], marks, old, 0.2, true), (new, true));
            assert_eq!(draw([pass, always], marks, old, 0.2, true), (old, true));
            // Only the bits that may.
            let some = Marks {
                write: 0x0f,
                ..marks
            };
            let mixed = old & 0xf0 | new & 0x0f;
            assert_eq!(draw([pass, always], some, old, 0.2, false), (mixed, true));
        }
    }
    for (test, wants) in tests {
        // The number given is less than, the same as, more than what is there.
        for (value, want) in [4, 5, 6].into_iter().zip(wants) {
            let face = Stencil { test, ..always };
            // Bits that do not count differ.
            let marks = Marks {
                read: 7,
                write: 255,
                value: value | 0x30,
            };
            assert_eq!(
                draw([face; 2], marks, 5 | 0xc0, 0.2, false).1,
                want,
                "{test:?}"
            );
        }
    }
}

#[test]
fn what_a_program_leaves_out_marks_nothing() {
    let count = Stencil {
        test: Compare::Always,
        fail: Change::Keep,
        behind: Change::Down,
        pass: Change::Up,
    };
    for (name, depth) in [("holes", false), ("depth", true)] {
        let state = State {
            depth: Some(Depth {
                test: Compare::Less,
                write: true,
            }),
            stencil: Some([count; 2]),
            ..State::default()
        };
        let mut to = Sheet::new(32, 32);
        to.stencil.fill(9);
        let live = Live {
            marks: [Marks {
                read: 255,
                write: 255,
                value: 0,
            }; 2],
            ..Live::default()
        };
        let v = [0, 1, 2, 3].map(|n| {
            let [x, y] = SQUARE[n];
            // For "depth" the opacity is the depth, from 0.5 to 1.5: what is
            // past the end is 1, and not less than what is there.
            let a = if depth { 1.0 + x * 0.5 } else { 1.0 };
            corner([x, y], 0.5, [x * 0.5 + 0.5, y * 0.5 + 0.5, 1.0, a])
        });
        let drawn = to.draw(&flat(&code(name), state), Topology::Strip, &v, live);
        assert!(drawn.pixels > 0 && drawn.pixels < 1024, "{name}");
        for (c, s) in to.color.iter().zip(&to.stencil) {
            let want = match (*c != 0, depth) {
                (true, _) => 10,
                (false, true) => 8,
                (false, false) => 9,
            };
            assert_eq!(*s, want, "{name}");
        }
    }
}

#[test]
fn depths_are_moved_and_put_into_a_part() {
    let state = State {
        depth: Some(Depth {
            test: Compare::Always,
            write: true,
        }),
        ..State::default()
    };
    let p = flat(&code("smooth"), state);
    // From 0.5 at the left to 0.75 at the right, 8 pixels wide.
    let v = SQUARE.map(|[x, y]| corner([x, y], 0.625 + x * 0.125, RED));
    let draw = |depths, steps, slope, least| {
        let mut to = Sheet::new(8, 8);
        let offset = Offset {
            steps,
            slope,
            least,
        };
        let live = Live {
            depths,
            offset,
            ..Live::default()
        };
        to.draw(&p, Topology::Strip, &v, live);
        to.depth[8 * 3 + 2]
    };
    let own = 0.5 + 0.25 * 2.5 / 8.0;
    assert_eq!(draw([0.0, 1.0], 0.0, 0.0, 0.0), own);
    assert_eq!(draw([0.5, 1.0], 0.0, 0.0, 0.0), 0.5 + own * 0.5);
    // The other way around.
    assert_eq!(draw([1.0, 0.0], 0.0, 0.0, 0.0), 1.0 - own);
    // From 0.5 on up to 1 the numbers are 2^-24 apart, but the steps are
    // told by the exponent: 2^-1 and 23 bits.
    let step = 2f32.powi(-24);
    assert_eq!(draw([0.0, 1.0], 3.0, 0.0, 0.0), own + 3.0 * step);
    assert_eq!(draw([0.0, 1.0], -1e4, 0.0, 0.0), own - 1e4 * step);
    assert_eq!(
        draw([0.0, 1.0], 2.0, 0.0, 1.0 / 65536.0),
        own + 2.0 / 65536.0
    );
    assert_eq!(draw([0.0, 1.0], 0.0, 2.0, 0.0), own + 2.0 * 0.25 / 8.0);
    assert_eq!(draw([0.0, 1.0], 0.0, -40.0, 0.0), 0.0);
}

#[test]
fn colours_that_are_given_are_mixed_in() {
    let mix = [0.2, 0.4, 0.6, 0.8];
    let (new, old) = ([1.0, 0.5, 0.25, 0.5], [0.4, 0.6, 0.8, 0.7]);
    let one = |f: Factor, n: usize| match f {
        Factor::Given => mix[n],
        Factor::LessGiven => 1.0 - mix[n],
        Factor::GivenAlpha => mix[3],
        Factor::LessGivenAlpha => 1.0 - mix[3],
        _ if n == 3 => 1.0,
        _ => 0.3,
    };
    for f in [
        Factor::Given,
        Factor::LessGiven,
        Factor::GivenAlpha,
        Factor::LessGivenAlpha,
        Factor::Room,
    ] {
        let sum = (f, Sum::Add, Factor::One);
        let state = State {
            blend: Some(Blend {
                color: sum,
                alpha: sum,
            }),
            ..State::default()
        };
        let mut to = Sheet::new(4, 4);
        let put = |to: &mut Sheet, state, c| {
            let live = Live {
                mix,
                ..Live::default()
            };
            let v = SQUARE.map(|p| corner(p, 0.5, c));
            to.draw(&flat(&code("smooth"), state), Topology::Strip, &v, live);
        };
        put(&mut to, State::default(), old);
        put(&mut to, state, new);
        for (n, shift) in [16, 8, 0, 24].into_iter().enumerate() {
            let want = (new[n] * one(f, n) + old[n]).min(1.0) * 255.0;
            let got = to.at(1, 1) >> shift & 255;
            // What was there had been made whole once already.
            assert!((got as f32 - want).abs() <= 1.5, "{f:?} {n}: {got}, {want}");
        }
    }
    // Neither face.
    let state = State {
        cull: Cull::Both,
        ..State::default()
    };
    let mut to = Sheet::new(8, 8);
    let p = flat(&code("smooth"), state);
    let v = SQUARE.map(|p| corner(p, 0.5, RED));
    assert_eq!(to.draw(&p, Topology::Strip, &v, Live::default()).pixels, 0);
    // Along the upper end, which belongs to the line above, and the lower.
    assert_eq!(to.draw(&p, Topology::Lines, &v, Live::default()).pixels, 8);
}

#[test]
fn a_depth_is_seen_as_it_is() {
    let texels: Vec<u32> = (0..16).map(|n| (n as f32 / 16.0).to_bits()).collect();
    let mut t = Texture {
        width: 4,
        height: 4,
        pitch: 4,
        texels: &texels,
        look: Look {
            depth: true,
            ..Look::default()
        },
        cube: false,
        levels: 1,
    };
    let at = |x: f32, y: f32| [x / 4.0, y / 4.0, 0.0];
    assert_eq!(t.look_up(at(2.5, 1.5), 0.0), [6.0 / 16.0, 0.0, 0.0, 1.0]);
    t.look.linear = true;
    assert_eq!(t.look_up(at(2.0, 1.0), 0.0)[0], 3.5 / 16.0);
}

/// The first six versions of an order have no words for any of this, and
/// must not be told something else instead.
#[test]
fn an_order_says_no_more_than_it_can() {
    let v = bytes(SQUARE.map(|p| corner(p, 0.5, RED)).as_flattened());
    let try_one = |state: State, topology, live: Live| {
        let p = flat(&code("smooth"), state);
        let draw = Draw {
            topology,
            vertices: &v,
            indices: Indices::None { first: 0 },
            count: 4,
            uniforms: &[],
            textures: &[],
            viewport: (0, 0, 32, 32),
            scissor: None,
            live,
        };
        let (mut color, mut depth) = (vec![0; 1024], vec![1.0; 1024]);
        let to = Target {
            width: 32,
            height: 32,
            pitch: 32,
            color: &mut color,
            depth: Some(&mut depth),
            stencil: None,
        };
        let mut memory = vec![0; 1 << 15];
        let [one, raw] = [false, true].map(|raw| wire::put_as(&mut memory, &p, &draw, &to, raw));
        assert_eq!(one.is_ok(), raw.is_ok());
        one.is_ok()
    };
    let (state, live) = (State::default(), Live::default());
    assert!(try_one(state, Topology::Strip, live));
    let mixed = Live {
        mix: [1.0; 4],
        ..live
    };
    // Which nothing asks for.
    assert!(try_one(state, Topology::Strip, mixed));
    for t in [Topology::Points, Topology::Lines, Topology::LineStrip] {
        assert!(!try_one(state, t, live));
    }
    let keep = Stencil {
        test: Compare::Always,
        fail: Change::Keep,
        behind: Change::Keep,
        pass: Change::Keep,
    };
    let given = (Factor::Given, Sum::Add, Factor::Zero);
    let odd = [
        State {
            stencil: Some([keep; 2]),
            ..state
        },
        State {
            cull: Cull::Both,
            ..state
        },
        State {
            blend: Some(Blend {
                color: given,
                alpha: given,
            }),
            ..state
        },
    ];
    for s in odd {
        assert!(!try_one(s, Topology::Strip, live), "{s:?}");
    }
    let mut odd = [live; 2];
    odd[0].depths = [0.0, 0.5];
    odd[1].offset.steps = 1.0;
    for l in odd {
        assert!(!try_one(state, Topology::Strip, l), "{l:?}");
    }
}

/// What the vertex program made here and the card's own hands on: the same
/// picture, whatever the program puts out and however corners are named.
#[test]
fn finished_corners_give_the_same_picture() {
    let places = |n: u32| -> Vec<Attribute> {
        let all = (0..n).map(|n| Attribute {
            location: n,
            offset: n * 16,
            format: Format::Float(4),
        });
        all.collect()
    };
    let point = [
        words(include_bytes!("../shaders/point.vert.O.spv")),
        words(include_bytes!("../shaders/point.frag.O.spv")),
    ];
    let state = State {
        depth: Some(Depth {
            test: Compare::Less,
            write: true,
        }),
        ..add()
    };
    let mut dice = Dice(5);
    for (programs, topology) in [
        ([code("flat"), code("smooth")], Topology::Triangles),
        ([code("flat"), code("smooth")], Topology::Strip),
        ([code("flat"), code("smooth")], Topology::Fan),
        ([code("flat"), code("smooth")], Topology::Lines),
        ([code("flat"), code("smooth")], Topology::LineStrip),
        ([code("flat"), code("holes")], Topology::Triangles),
        (point, Topology::Points),
    ] {
        let p = Pipeline::new(&programs[0], &programs[1], 32, &places(2), state).unwrap();
        for named in [false, true] {
            let mut part = || dice.below(1000) as f32 / 500.0 - 1.0;
            let v: Vec<[f32; 8]> = (0..40)
                .map(|_| {
                    let c = [part().abs(), part().abs(), part().abs(), 0.5];
                    let c = match topology {
                        Topology::Points => [0.0, 0.0, 1.0, 1.0 + 9.0 * c[0]],
                        _ => c,
                    };
                    corner([1.2 * part(), 1.2 * part()], part().abs(), c)
                })
                .collect();
            let vertices = bytes(v.as_flattened());
            let order: Vec<u32> = (0..50).map(|_| dice.below(40) as u32).collect();
            let draw = Draw {
                topology,
                vertices: &vertices,
                indices: match named {
                    true => Indices::U32(&order),
                    false => Indices::None { first: 4 },
                },
                count: if named { 50 } else { 33 },
                uniforms: &[],
                textures: &[],
                viewport: (3, 2, 60, 50),
                scissor: Some((5, 5, 50, 40)),
                live: Live::default(),
            };
            let f = finish(&p, &draw).unwrap();
            let mut own =
                Pipeline::new(&f.program, &programs[1], f.stride, &f.attributes, state).unwrap();
            assert_eq!(own.links, f.links);
            own.links = f.links;
            let ready: Vec<u8> = f.vertices.iter().flat_map(|v| v.to_le_bytes()).collect();
            let again = Draw {
                vertices: &ready,
                indices: Indices::U32(&f.order),
                ..draw
            };
            let mut all = [&p, &own].into_iter().zip([&draw, &again]).map(|(p, d)| {
                let mut s = Sheet::new(64, 64);
                let mut to = Target {
                    width: 64,
                    height: 64,
                    pitch: 64,
                    color: &mut s.color,
                    depth: Some(&mut s.depth),
                    stencil: None,
                };
                let drawn = Reference.draw(p, d, &mut to).unwrap();
                (drawn.pixels, s.color, s.depth)
            });
            let (want, got) = (all.next().unwrap(), all.next().unwrap());
            assert!(want.0 > 0, "{topology:?}: nothing to compare");
            assert!(want == got, "{topology:?}, named {named}");
        }
    }
}

/// Points, lines and triangles on their own are those of a strip.
#[test]
fn neighbours_come_apart_in_their_order() {
    let all = [
        (Topology::Points, 3, vec![0, 1, 2]),
        (Topology::Lines, 5, vec![0, 1, 2, 3]),
        (Topology::LineStrip, 4, vec![0, 1, 1, 2, 2, 3]),
        (Topology::Triangles, 7, vec![0, 1, 2, 3, 4, 5]),
        (Topology::Strip, 2, vec![]),
    ];
    for (t, count, want) in all {
        assert_eq!(t.alone(count).1, want, "{t:?}");
    }
    // Which corner comes first counts too: it is the one that gives what is
    // not blended.
    for t in [Topology::Strip, Topology::Fan] {
        let (alone, order) = t.alone(6);
        assert_eq!((alone, order.len()), (Topology::Triangles, 12));
    }
}

// ---- Four samples a pixel ----

const PLACES: [(u32, Format); 2] = [(0, Format::Float(4)), (16, Format::Float(4))];
fn drawn_by(pixel: &str, state: State) -> Pipeline {
    let all: Vec<Attribute> = (0..)
        .zip(PLACES)
        .map(|(location, (offset, format))| Attribute {
            location,
            offset,
            format,
        })
        .collect();
    Pipeline::new(&code("flat"), &code(pixel), 32, &all, state).unwrap()
}
/// Pictures of all samples, one after the other.
struct Four(Sheet);
impl Four {
    fn new(wide: u32, high: u32) -> Self {
        let mut s = Sheet::new(wide, high * 4);
        s.high = high;
        Self(s)
    }
    fn to(&mut self) -> Target<'_> {
        Target {
            width: self.0.wide,
            height: self.0.high,
            pitch: self.0.wide,
            color: &mut self.0.color,
            depth: Some(&mut self.0.depth),
            stencil: Some(&mut self.0.stencil),
        }
    }
    fn at(&self, x: u32, y: u32, n: u32) -> usize {
        (((n * self.0.high) + y) * self.0.wide + x) as usize
    }
}
fn all_of(topology: Topology, vertices: &[u8], wide: u32, high: u32) -> Draw<'_> {
    Draw {
        topology,
        vertices,
        indices: Indices::None { first: 0 },
        count: vertices.len() as u32 / 32,
        uniforms: &[],
        textures: &[],
        viewport: (0, 0, wide, high),
        scissor: None,
        live: Live::default(),
    }
}

/// The samples are those pixels of a picture eight times as large whose
/// middles are where they are: moved by half of one, as all lie on a corner.
#[test]
fn a_sample_is_a_pixel_of_a_larger_picture() {
    let state = State {
        depth: Some(Depth {
            test: Compare::Less,
            write: true,
        }),
        ..State::default()
    };
    let p = drawn_by("smooth", state);
    let [vertex, pixel] = point_programs();
    let all: Vec<Attribute> = p.attributes.clone();
    let points = Pipeline::new(&vertex, &pixel, 32, &all, state).unwrap();
    let mut dice = Dice(21);
    for round in 0..60 {
        let round_points = round % 3 == 0;
        // On 1/256 of a pixel, so that both pictures have them exactly, and
        // none outside: a triangle that is cut gets corners in between.
        let mut v = Vec::new();
        for _ in 0..if round_points { 4 } else { 9 } {
            let at = [0, 1].map(|_| dice.below(63 * 256) as f32 / 256.0);
            let z = dice.below(1000) as f32 / 1000.0;
            let size = 1.0 + dice.below(28 * 8) as f32 / 8.0;
            v.push(corner(at.map(seen), z, [0.1, 0.7, 0.3, size]));
        }
        let large: Vec<[f32; 8]> = (v.iter())
            .map(|c| {
                let mut c = *c;
                c[0] += 1.0 / 512.0;
                c[1] += 1.0 / 512.0;
                c[7] *= 8.0;
                c
            })
            .collect();
        let (own, topology) = match round_points {
            true => (&points, Topology::Points),
            false => (&p, Topology::Triangles),
        };
        let [v, large] = [&v, &large].map(|v| bytes(v.as_flattened()));
        let mut got = Four::new(64, 64);
        let mut to = got.to();
        let drawn = four(
            own,
            &all_of(topology, &v, 64, 64),
            &mut to,
            Cover::default(),
        )
        .unwrap();
        let mut want = Sheet::new(512, 512);
        let mut to = Target {
            width: 512,
            height: 512,
            pitch: 512,
            color: &mut want.color,
            depth: Some(&mut want.depth),
            stencil: None,
        };
        Reference
            .draw(own, &all_of(topology, &large, 512, 512), &mut to)
            .unwrap();
        let mut any = 0;
        for n in 0..4 {
            let [a, b] = FOUR[n as usize].map(|v| u32::from(v) / 2);
            for (x, y) in (0..64).flat_map(|y| (0..64).map(move |x| (x, y))) {
                let there = got.0.depth[got.at(x, y, n)];
                let here = want.depth[((y * 8 + b) * 512 + x * 8 + a) as usize];
                // Thin ones are steep.
                let near = (there - here).abs() < 1e-3;
                assert!(near, "{x}, {y}, {n}: {there} {here}");
                any += u64::from(there != 1.0);
            }
        }
        assert!(drawn.pixels >= any && (any > 0 || drawn.pixels == 0));
    }
}

/// A line is as wide as a pixel, whichever way it goes, and no longer than
/// from end to end.
#[test]
fn a_line_with_samples_is_a_pixel_wide() {
    let p = drawn_by("smooth", State::default());
    let mut dice = Dice(4);
    for _ in 0..300 {
        let ends = [0, 1].map(|_| [0, 1].map(|_| dice.below(64 * 256) as f64 / 256.0));
        let v = ends.map(|e| corner(e.map(|v| seen(v as f32)), 0.5, [1.0; 4]));
        let v = bytes(v.as_flattened());
        let mut got = Four::new(64, 64);
        let mut to = got.to();
        four(
            &p,
            &all_of(Topology::Lines, &v, 64, 64),
            &mut to,
            Cover::default(),
        )
        .unwrap();
        let [a, b] = ends;
        let way = [b[0] - a[0], b[1] - a[1]];
        let long = way[0].hypot(way[1]);
        for n in 0..4 {
            for (x, y) in (0..64).flat_map(|y| (0..64).map(move |x| (x, y))) {
                let at = [x, y];
                let at = [0, 1].map(|k| f64::from(at[k]) + f64::from(FOUR[n][k]) / 16.0);
                let to = [at[0] - a[0], at[1] - a[1]];
                let part = (to[0] * way[0] + to[1] * way[1]) / long / long;
                let from = ((to[0] * way[1] - to[1] * way[0]) / long).abs();
                // On an edge either way will do.
                if part.abs() < 1e-9 || (part - 1.0).abs() < 1e-9 || (from - 0.5).abs() < 1e-9 {
                    continue;
                }
                let want = (0.0..1.0).contains(&part) && from < 0.5;
                let there = got.0.color[got.at(x, y, n as u32)] != 0;
                assert_eq!(there, want, "{ends:?}: {x}, {y}, {n}");
            }
        }
    }
}

#[test]
fn a_draw_changes_the_samples_it_may() {
    let p = drawn_by("smooth", State::default());
    let sheet = |c: [f32; 4]| {
        let v = SQUARE.map(|at| corner(at, 0.5, c));
        bytes(v.as_flattened())
    };
    for mask in 0..16 {
        for (n, many) in [(0.0, 0), (0.25, 1), (0.5, 2), (0.6, 2), (0.75, 3), (1.0, 4)] {
            let v = sheet([1.0, 1.0, 1.0, n]);
            for by_opacity in [false, true] {
                let c = Cover {
                    mask,
                    by_opacity,
                    opaque: true,
                };
                let mut got = Four::new(5, 3);
                let mut to = got.to();
                let d = all_of(Topology::Strip, &v, 5, 3);
                four(&p, &d, &mut to, c).unwrap();
                for s in 0..4 {
                    let asked = mask >> s & 1 != 0 && (!by_opacity || s < many);
                    let want = if asked { u32::MAX } else { 0 };
                    assert_eq!(got.0.color[got.at(4, 2, s)], want);
                }
            }
        }
    }
}

/// Through an order, with every way samples may lie: the same as without.
#[test]
fn four_samples_are_the_same_through_the_other_end() {
    let mut dice = Dice(77);
    let rule = Stencil {
        test: Compare::GreaterEqual,
        fail: Change::Up,
        behind: Change::Invert,
        pass: Change::Replace,
    };
    let state = State {
        depth: Some(Depth {
            test: Compare::Less,
            write: true,
        }),
        stencil: Some([rule; 2]),
        ..add()
    };
    for round in 0..32u8 {
        let p = drawn_by(["smooth", "holes"][usize::from(round / 16)], state);
        let (turned, order) = (round & 1 != 0, round >> 1 & 3);
        let v: Vec<[f32; 8]> = (0..30)
            .map(|_| {
                let mut part = || dice.below(1000) as f32 / 1000.0;
                let at = [part() * 2.4 - 1.2, part() * 2.4 - 1.2];
                corner(at, part(), [part(), part(), part(), part()])
            })
            .collect();
        let v = bytes(v.as_flattened());
        let topology = [Topology::Triangles, Topology::LineStrip][usize::from(round >> 3 & 1)];
        let mut draw = all_of(topology, &v, 37, 41);
        draw.live.marks = [Marks {
            read: 255,
            write: 255,
            value: 9,
        }; 2];
        let cover = Cover {
            mask: 15 ^ (round & 4),
            by_opacity: round & 8 != 0,
            opaque: false,
        };
        let [mut want, mut got] = [0, 1].map(|_| Four::new(37, 41));
        four(&p, &draw, &mut want.to(), cover).unwrap();
        let mut memory = vec![0; 1 << 20];
        let mut by = StandIn::new(turned);
        by.four = Some(order);
        let mut near = shared::Near {
            memory: &mut memory,
            run: Box::new(|own, words| {
                by.run(own, words);
                Ok(())
            }),
            rgba: round & 2 != 0,
            turned,
            tiled: false,
            why: Default::default(),
        };
        let done = near.draw_with(&p, &draw, &mut got.to(), Some((order, cover)));
        assert!(done.is_ok(), "{}", near.why);
        assert!(want.0.color.iter().any(|v| *v != 0));
        assert!(want.0.color == got.0.color && want.0.depth == got.0.depth);
        assert!(want.0.stencil == got.0.stencil);
    }
}
