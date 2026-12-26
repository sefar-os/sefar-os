// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The cube itself, without a window: also drawn by the tests of
//! crates/sefar-3d, which compare its picture with the one drawn here.
use alloc::vec::Vec;
use sefar_3d::{
    Attribute, Compare, Cull, Depth, Draw, Drawn, Format, Indices, Look, Pipeline, Renderer, State,
    Target, Texture, Topology, Wrap, sin_cos,
};

/// Place, direction of the face and colour of a corner.
const STRIDE: u32 = 36;

pub struct Scene {
    pipeline: Pipeline,
    vertices: Vec<u8>,
    indices: Vec<u16>,
    /// For each side of the cube, if its program looks one up.
    pub picture: Vec<u32>,
    /// Which picture the sides show, if their program makes it up.
    pub dream: f32,
    /// So often is each place of that sent on. Every time what processor
    /// and card round differently grows; tests keep to a few.
    pub steps: i32,
}

/// The picture on the cube is this wide and high.
pub const PICTURE: u32 = 128;

/// Evening over the dunes, as 0xAARRGGBB.
fn dunes() -> Vec<u32> {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        core::array::from_fn(|n| a[n] + (b[n] - a[n]) * t)
    };
    let side = PICTURE as f32;
    let mut all = alloc::vec![0; (PICTURE * PICTURE) as usize];
    for x in 0..PICTURE {
        let u = (x as f32 + 0.5) / side;
        let far = 0.62 + 0.05 * sin_cos(u * 7.0 + 0.6).0;
        let near = 0.76 + 0.08 * sin_cos(u * 5.0 + 2.4).0;
        for y in 0..PICTURE {
            let v = (y as f32 + 0.5) / side;
            let mut c = mix([0.15, 0.20, 0.44], [0.98, 0.62, 0.32], v * 1.6);
            let sun = (u - 0.68) * (u - 0.68) + (v - 0.38) * (v - 0.38);
            c = mix(c, [1.0, 0.93, 0.70], (0.0169 - sun) * side * 3.0);
            // Edges a texel wide, lighter at the top of each dune.
            let sand = mix([0.90, 0.52, 0.26], [0.70, 0.34, 0.18], (v - far) * 5.0);
            c = mix(c, sand, (v - far) * side);
            let sand = mix([0.66, 0.31, 0.17], [0.30, 0.13, 0.11], (v - near) * 5.0);
            c = mix(c, sand, (v - near) * side);
            let byte = |v: f32| (v * 255.0 + 0.5) as u32;
            let color = byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2]);
            all[(y * PICTURE + x) as usize] = 0xff00_0000 | color;
        }
    }
    all
}

type Matrix = [[f32; 4]; 4];

/// Columns, as GLSL has them.
fn times(a: &Matrix, b: &Matrix) -> Matrix {
    core::array::from_fn(|c| core::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

impl Scene {
    pub fn new(vertex: &[u32], pixel: &[u32]) -> Result<Self, &'static str> {
        let attributes = [0, 1, 2].map(|n| Attribute {
            location: n,
            offset: n * 12,
            format: Format::Float(3),
        });
        let state = State {
            cull: Cull::Back,
            depth: Some(Depth {
                test: Compare::Less,
                write: true,
            }),
            ..State::default()
        };
        let pipeline = Pipeline::new(vertex, pixel, STRIDE, &attributes, state)?;
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        let colors = [
            [0.93, 0.42, 0.18],
            [0.95, 0.72, 0.22],
            [0.20, 0.72, 0.53],
            [0.16, 0.52, 0.93],
            [0.52, 0.38, 0.92],
            [0.91, 0.30, 0.47],
        ];
        for (face, color) in colors.iter().enumerate() {
            let (axis, sign) = (face / 2, if face % 2 == 0 { 1.0 } else { -1.0 });
            let first = (face * 4) as u16;
            for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0f32)] {
                let mut place = [0.0f32; 3];
                place[axis] = sign;
                place[(axis + 1) % 3] = u * sign;
                place[(axis + 2) % 3] = v;
                let mut facing = [0.0; 3];
                facing[axis] = sign;
                for n in place.iter().chain(&facing).chain(color) {
                    vertices.extend(n.to_le_bytes());
                }
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|n| first + n));
        }
        let looks = !pipeline.pixel.textures.is_empty();
        Ok(Self {
            pipeline,
            vertices,
            indices,
            picture: if looks { dunes() } else { Vec::new() },
            dream: 0.0,
            steps: 96,
        })
    }

    /// Clear the picture and draw the cube, turned by two angles.
    pub fn draw(
        &self,
        by: &mut dyn Renderer,
        to: &mut Target,
        (across, down): (f32, f32),
        ground: u32,
    ) -> Result<Drawn, &'static str> {
        for line in to.color.chunks_mut(to.pitch as usize) {
            line[..to.width as usize].fill(ground);
        }
        if let Some(depth) = &mut to.depth {
            depth.fill(1.0);
        }
        let ((s, c), (t, d)) = (sin_cos(across), sin_cos(down));
        let around_y = [
            [c, 0.0, -s, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [s, 0.0, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let around_x = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, d, t, 0.0],
            [0.0, -t, d, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let turn = times(&around_x, &around_y);
        // The eye looks along -z from 5 away; y goes up here and down on
        // the screen; what is 1 to 10 away gets depth 0 to 1.
        let (near, far, zoom) = (1.0, 10.0, 2.2);
        let wide = to.height as f32 / to.width as f32;
        let deep = far / (near - far);
        let view = [
            [zoom * wide.min(1.0), 0.0, 0.0, 0.0],
            [0.0, -zoom / wide.max(1.0), 0.0, 0.0],
            [0.0, 0.0, deep, -1.0],
            [0.0, 0.0, near * deep - 5.0 * deep, 5.0],
        ];
        let light = [0.36f32, 0.48, 0.8, 0.0];
        let numbers = view.as_flattened().iter().chain(turn.as_flattened());
        let block: Vec<u8> = numbers
            .chain(&light)
            .flat_map(|n| n.to_le_bytes())
            .collect();
        let picture = Texture {
            width: PICTURE,
            height: PICTURE,
            pitch: PICTURE,
            texels: &self.picture,
            look: Look {
                rgba: false,
                depth: false,
                linear: true,
                wrap: [Wrap::Clamp; 2],
                small: None,
            },
            levels: 1,
            cube: false,
        };
        let textures = [(1, picture)];
        // Along the edge of the plane's best known set, where the pictures
        // are richest.
        let ((s, c), (t, d)) = (sin_cos(self.dream), sin_cos(self.dream * 2.0));
        let at = [0.52 * c - 0.26 * d, 0.52 * s - 0.26 * t];
        let place = at.iter().flat_map(|n| n.to_le_bytes());
        let place: Vec<u8> = place.chain(self.steps.to_le_bytes()).collect();
        let draw = Draw {
            topology: Topology::Triangles,
            vertices: &self.vertices,
            indices: Indices::U16(&self.indices),
            count: self.indices.len() as u32,
            uniforms: &[(0, &block), (2, &place)],
            textures: if self.picture.is_empty() {
                &[]
            } else {
                &textures
            },
            viewport: (0, 0, to.width, to.height),
            scissor: None,
            live: sefar_3d::Live::default(),
        };
        by.draw(&self.pipeline, &draw, to)
    }

    /// One number for one picture of 240 x 240: the same wherever it is
    /// drawn by the reference.
    pub fn check(&self, by: &mut dyn Renderer) -> Result<u32, &'static str> {
        let (mut color, mut depth) = (alloc::vec![0; 240 * 240], alloc::vec![0.0; 240 * 240]);
        let mut to = Target {
            width: 240,
            height: 240,
            pitch: 240,
            color: &mut color,
            depth: Some(&mut depth),
            stencil: None,
        };
        self.draw(by, &mut to, (0.6, 0.45), 0xff10_1820)?;
        let all = color
            .iter()
            .copied()
            .chain(depth.iter().map(|d| d.to_bits()));
        Ok(all.fold(0x811c_9dc5, |h, v| (h ^ v).wrapping_mul(0x0100_0193)))
    }
}
