// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What step C3 of docs/gpu-3d-plan.md added, in one picture: a floor of
//! tiles into the distance (levels), the evening all around and in the
//! sides of the cube (cube maps), panes of glass (mixing), and in a corner
//! the same from above (a part of the picture). Drawn from the farthest to
//! the nearest; all of it is one order where the driver takes that.
use alloc::vec::Vec;
use sefar_3d::{
    Area, Attribute, Blend, Compare, Cull, Depth, Draw, Format, Indices, Layout, Levels, Look,
    Pipeline, Renderer, Small, State, Step, Target, Texture, Topology, Wrap, sin_cos,
};

/// Place, direction and four numbers of a corner.
const STRIDE: u32 = 40;
type Vertices = Vec<u8>;
type Vector = [f32; 3];
type Matrix = [[f32; 4]; 4];

/// What of it is drawn; a card may not do all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub floor: bool,
    pub sky: bool,
    /// The sky has levels.
    pub levels: bool,
    pub glass: bool,
    pub corner: bool,
}
pub const ALL: Parts = Parts {
    floor: true,
    sky: true,
    levels: true,
    glass: true,
    corner: true,
};

pub struct Room {
    sky: Pipeline,
    floor: Pipeline,
    mirror: Pipeline,
    glass: Pipeline,
    around: Vertices,
    ground: Vertices,
    cube: Vertices,
    pane: Vertices,
    evening: (Layout, Vec<u32>),
    tiles: (Layout, Vec<u32>),
    pub parts: Parts,
}

const SKY: Layout = Layout {
    width: 64,
    height: 64,
    levels: 7,
    cube: true,
};
const TILES: Layout = Layout {
    width: 128,
    height: 128,
    levels: 8,
    cube: false,
};

/// Memory its textures take in shared memory, all of them at once.
pub fn room() -> u64 {
    SKY.room() + TILES.room()
}

fn mix<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    let t = t.clamp(0.0, 1.0);
    core::array::from_fn(|n| a[n] + (b[n] - a[n]) * t)
}
fn packed(c: Vector) -> u32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    0xff00_0000 | byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2])
}
fn unit(v: Vector) -> Vector {
    let n = v.iter().map(|v| v * v).sum::<f32>().max(1e-9);
    // Newton's way to 1 / root: no standard library here.
    let mut r = f32::from_bits(0x5f37_59df - (n.to_bits() >> 1));
    (0..3).for_each(|_| r *= 1.5 - 0.5 * n * r * r);
    v.map(|v| v * r)
}
fn cross(a: Vector, b: Vector) -> Vector {
    core::array::from_fn(|n| {
        let (i, j) = ((n + 1) % 3, (n + 2) % 3);
        a[i] * b[j] - a[j] * b[i]
    })
}
fn dot(a: Vector, b: Vector) -> f32 {
    (0..3).map(|n| a[n] * b[n]).sum()
}

/// The sky in a direction.
fn evening(d: Vector) -> u32 {
    let d = unit(d);
    let up = mix([0.98, 0.60, 0.32], [0.13, 0.17, 0.42], d[1] * 1.7);
    let mut c = mix(up, [0.62, 0.40, 0.36], -d[1] * 6.0);
    let sun = dot(d, unit([0.45, 0.24, -0.86]));
    c = mix(c, [1.0, 0.80, 0.52], (sun - 0.80) * 2.4);
    packed(mix(c, [1.0, 0.96, 0.84], (sun - 0.985) * 130.0))
}
fn tile(x: u32, y: u32) -> u32 {
    let light = (x / 32 + y / 32).is_multiple_of(2);
    let joint = (x % 32).min(y % 32) < 1;
    packed(match (joint, light) {
        (true, _) => [0.12, 0.08, 0.10],
        (_, true) => [0.92, 0.80, 0.66],
        _ => [0.42, 0.20, 0.22],
    })
}

fn corner(to: &mut Vertices, place: Vector, facing: Vector, color: [f32; 4]) {
    for n in place.iter().chain(&facing).chain(&color) {
        to.extend(n.to_le_bytes());
    }
}
/// The six sides of a cube from -1 to 1, times `size`.
fn sides(size: f32, color: impl Fn(usize) -> [f32; 4]) -> Vertices {
    let mut all = Vec::new();
    for side in 0..6 {
        let (axis, sign) = (side / 2, if side % 2 == 0 { 1.0 } else { -1.0f32 });
        for n in [0, 1, 2, 0, 2, 3] {
            let (u, v) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0f32)][n];
            let mut place = [0.0f32; 3];
            place[axis] = sign * size;
            place[(axis + 1) % 3] = u * sign * size;
            place[(axis + 2) % 3] = v * size;
            let mut facing = [0.0; 3];
            facing[axis] = sign;
            corner(&mut all, place, facing, color(side));
        }
    }
    all
}

/// Columns, as GLSL has them.
fn times(a: &Matrix, b: &Matrix) -> Matrix {
    core::array::from_fn(|c| core::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}
/// A turn round y, then a step.
fn placed(turn: f32, to: Vector) -> Matrix {
    let (s, c) = sin_cos(turn);
    [
        [c, 0.0, -s, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [s, 0.0, c, 0.0],
        [to[0], to[1], to[2], 1.0],
    ]
}

struct Eye {
    at: Vector,
    view: Matrix,
    part: Area,
}
impl Eye {
    /// From `at` towards the cube, into `part` of the picture.
    fn new(at: Vector, above: Vector, zoom: f32, part: Area) -> Self {
        let back = unit(at.map(|v| v * 0.94));
        let right = unit(cross(above, back));
        let up = cross(back, right);
        let mut see = [[0.0; 4]; 4];
        for n in 0..3 {
            (see[n][0], see[n][1], see[n][2]) = (right[n], up[n], back[n]);
        }
        see[3] = [-dot(right, at), -dot(up, at), -dot(back, at), 1.0];
        // What is 0.2 to 200 away gets depth 0 to 1; y goes down there.
        let (near, far) = (0.2, 200.0);
        let (wide, high) = (part.2 as f32, part.3 as f32);
        let deep = far / (near - far);
        let (x, y) = match wide > high {
            true => (zoom * high / wide, zoom),
            false => (zoom, zoom * wide / high),
        };
        let lens = [
            [x, 0.0, 0.0, 0.0],
            [0.0, -y, 0.0, 0.0],
            [0.0, 0.0, deep, -1.0],
            [0.0, 0.0, near * deep, 0.0],
        ];
        Self {
            at,
            view: times(&lens, &see),
            part,
        }
    }
}

/// One draw, with what it needs.
struct One<'a> {
    pipeline: &'a Pipeline,
    corners: &'a [u8],
    block: Vec<u8>,
    textures: Option<[(u32, Texture<'a>); 1]>,
    part: Area,
}

impl Room {
    /// `programs`: for the corners; the sky, the floor, the cube, glass.
    pub fn new(programs: &[Vec<u32>; 5], parts: Parts) -> Result<Self, &'static str> {
        let attributes = [(0, 0, 3), (1, 12, 3), (2, 24, 4)].map(|(location, offset, n)| {
            let format = Format::Float(n);
            Attribute {
                location,
                offset,
                format,
            }
        });
        let pipeline =
            |n: usize, state| Pipeline::new(&programs[0], &programs[n], STRIDE, &attributes, state);
        let plain = State::default();
        let solid = State {
            cull: Cull::Back,
            depth: Some(Depth {
                test: Compare::Less,
                write: true,
            }),
            ..plain
        };
        let mixed = State {
            blend: Some(Blend::OVER),
            ..plain
        };
        let (mut ground, mut pane) = (Vec::new(), Vec::new());
        let mut pieces: [Vec<(Vector, [f32; 4])>; 16] = Default::default();
        for (x, y) in [(-1, -1), (1, -1), (1, 1), (-1, -1), (1, 1), (-1, 1)] {
            let (x, y) = (x as f32, y as f32);
            // In pieces: a card knows a place to a part of its triangle.
            for piece in 0..16 {
                let at = |n: i32, v: f32| ((n * 2 - 3) as f32 + v) * 15.0;
                let (x, y) = (at(piece % 4, x), at(piece / 4, y));
                let tile = [x * 0.25, y * 0.25, 0.0, 0.0];
                let place = [x, -1.35, y];
                pieces[piece as usize].push((place, tile));
            }
            let color = [0.25 + 0.2 * x, 0.72 + 0.2 * y, x, y];
            corner(&mut pane, [x * 0.55, y * 0.8, 0.0], [0.0, 0.0, 1.0], color);
        }
        for (place, tile) in pieces.into_iter().flatten() {
            corner(&mut ground, place, [0.0, 1.0, 0.0], tile);
        }
        let colors = [
            [0.93, 0.42, 0.18, 1.0],
            [0.95, 0.72, 0.22, 1.0],
            [0.20, 0.72, 0.53, 1.0],
            [0.16, 0.52, 0.93, 1.0],
            [0.52, 0.38, 0.92, 1.0],
            [0.91, 0.30, 0.47, 1.0],
        ];
        let sky = Layout {
            levels: if parts.levels { SKY.levels } else { 1 },
            ..SKY
        };
        Ok(Self {
            sky: pipeline(1, plain)?,
            floor: pipeline(2, plain)?,
            mirror: pipeline(3, solid)?,
            glass: pipeline(4, mixed)?,
            around: sides(80.0, |_| [0.0; 4]),
            ground,
            cube: sides(0.8, |n| colors[n]),
            pane,
            evening: (sky, sky.fill(|s, x, y| evening(sky.direction(s, x, y)))),
            tiles: (TILES, TILES.fill(|_, x, y| tile(x, y))),
            parts,
        })
    }

    /// All of it over what is there, the cube turned by `across`, the eye
    /// `down` above it, the glass at `time`.
    pub fn draw(
        &self,
        by: &mut dyn Renderer,
        to: &mut Target,
        (across, down): (f32, f32),
        time: f32,
    ) -> Result<(), &'static str> {
        let ((s, c), (t, d)) = (sin_cos(time * 0.25), sin_cos(0.24 + down * 0.3));
        let far = 4.6;
        let at = [far * d * s, far * t, far * d * c];
        let (w, h) = (to.width, to.height);
        let main = Eye::new(at, [0.0, 1.0, 0.0], 1.9, (0, 0, w, h));
        let mut all = Vec::new();
        self.look(&mut all, &main, across, time);
        let side = w.min(h) / 3;
        if self.parts.corner && side >= 40 {
            // Its view reaches past the picture; what may change does not.
            let part = ((w - side + 9) as i32, -9, side, side);
            let above = Eye::new([0.0, 7.0, 0.01], [0.0, 0.0, -1.0], 2.4, part);
            self.look(&mut all, &above, across, time);
        }
        let blocks: Vec<_> = all.iter().map(|o| [(0, &o.block[..])]).collect();
        let steps: Vec<Step> = (all.iter().zip(&blocks))
            .map(|(o, uniforms)| Step {
                pipeline: o.pipeline,
                draw: Draw {
                    topology: Topology::Triangles,
                    vertices: o.corners,
                    indices: Indices::None { first: 0 },
                    count: o.corners.len() as u32 / STRIDE,
                    uniforms,
                    textures: o.textures.as_ref().map_or(&[], |t| &t[..]),
                    viewport: o.part,
                    scissor: (o.part != (0, 0, w, h)).then_some((
                        o.part.0,
                        0,
                        o.part.2 - 18,
                        o.part.3 - 18,
                    )),
                    live: sefar_3d::Live::default(),
                },
                clear: o.pipeline.state.depth.map(|_| 1.0),
            })
            .collect();
        by.several(&steps, to).map(|_| ())
    }

    fn look<'a>(&'a self, all: &mut Vec<One<'a>>, eye: &Eye, across: f32, time: f32) {
        let mut one = |pipeline, corners, turn: Matrix, texture: Option<Texture<'a>>| {
            let numbers = eye.view.as_flattened().iter().chain(turn.as_flattened());
            let numbers = numbers.chain(&eye.at).chain(&[0.0]);
            all.push(One {
                pipeline,
                corners,
                block: numbers.flat_map(|n| n.to_le_bytes()).collect(),
                textures: texture.map(|t| [(1, t)]),
                part: eye.part,
            });
        };
        let still = placed(0.0, [0.0; 3]);
        let sky = texture(&self.evening, Wrap::Clamp, self.parts.levels);
        if self.parts.sky {
            one(&self.sky, &self.around, placed(0.0, eye.at), Some(sky));
        }
        if self.parts.floor {
            let tiles = texture(&self.tiles, Wrap::Repeat, true);
            one(&self.floor, &self.ground, still, Some(tiles));
        }
        // Three panes go round the cube: those behind it first.
        let mut panes: Vec<(f32, Matrix)> = (0..3)
            .map(|n| {
                let turn = time * 0.6 + n as f32 * 2.0944;
                let (s, c) = sin_cos(turn);
                let at = [1.75 * s, 0.05, 1.75 * c];
                (dot(at, eye.at), placed(turn, at))
            })
            .collect();
        panes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (behind, before) = panes.split_at(panes.partition_point(|p| p.0 < 0.0));
        for (panes, last) in [(behind, false), (before, true)] {
            for (_, turn) in panes.iter().filter(|_| self.parts.glass) {
                one(&self.glass, &self.pane, *turn, None);
            }
            if !last && self.parts.sky {
                one(
                    &self.mirror,
                    &self.cube,
                    placed(across, [0.0; 3]),
                    Some(sky),
                );
            }
        }
    }
}

fn texture(from: &(Layout, Vec<u32>), wrap: Wrap, levels: bool) -> Texture<'_> {
    let (layout, texels) = from;
    let small = Small {
        linear: true,
        levels: Levels::Linear,
    };
    Texture {
        width: layout.width,
        height: layout.height,
        pitch: layout.wide(),
        texels,
        look: Look {
            rgba: false,
            depth: false,
            linear: true,
            wrap: [wrap; 2],
            small: levels.then_some(small),
        },
        levels: layout.levels,
        cube: layout.cube,
    }
}
