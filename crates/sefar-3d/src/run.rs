// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Runs a program for up to sixteen vertices or pixels at once. Each keeps
//! its own place in the program: the block that comes first goes first, for
//! all that wait at it, so that those which took different ways meet again.
use super::{
    lanes::{self, Lanes, N},
    shader::{Edge, End, One, Op, Program, Two},
    texture::Texture,
};
use alloc::{vec, vec::Vec};

/// Blocks one run may go through. A program that goes on longer is stopped.
const MOST_BLOCKS: u32 = 1 << 20;

pub struct Machine<'a> {
    program: &'a Program,
    /// For each of the program's buffers.
    buffers: Vec<&'a [u8]>,
    /// For each of its textures, if it was given.
    textures: Vec<Option<Texture<'a>>>,
    pub regs: Vec<Lanes>,
    moved: Vec<Lanes>,
}

impl<'a> Machine<'a> {
    pub fn new(
        program: &'a Program,
        uniforms: &[(u32, &'a [u8])],
        textures: &[(u32, Texture<'a>)],
    ) -> Self {
        let mut regs = vec![[0; N]; program.registers as usize];
        for &(r, bits) in &program.constants {
            regs[r as usize] = [bits; N];
        }
        let find = |b: &u32| uniforms.iter().find(|u| u.0 == *b).map_or(&[][..], |u| u.1);
        Self {
            program,
            buffers: program.buffers.iter().map(find).collect(),
            textures: (program.textures.iter().enumerate())
                .map(|(n, b)| {
                    let cube = program.cubes >> n & 1 != 0;
                    let mut all = textures.iter().filter(|t| t.1.cube == cube);
                    all.find(|t| t.0 == *b).map(|t| t.1)
                })
                .collect(),
            regs,
            moved: Vec::new(),
        }
    }

    /// Run for the lanes in `lanes`. Returns those that were not discarded.
    pub fn run(&mut self, lanes: u16) -> Result<u16, &'static str> {
        const OUT: usize = usize::MAX;
        for &(r, bits) in &self.program.initial {
            self.regs[r as usize] = [bits; N];
        }
        let mut place: [usize; N] =
            core::array::from_fn(|i| if lanes >> i & 1 == 1 { 0 } else { OUT });
        let (mut left, mut blocks) = (lanes, 0);
        loop {
            let here = place.into_iter().min().unwrap_or(OUT);
            if here == OUT {
                return Ok(left);
            }
            blocks += 1;
            if blocks > MOST_BLOCKS {
                return Err("a program that does not end");
            }
            let mask = place.map(|p| if p == here { u32::MAX } else { 0 });
            let block = &self.program.blocks[here];
            for op in &block.ops {
                self.step(op, &mask);
            }
            match &block.end {
                End::Jump(e) => self.go(e, &mask, &mut place),
                End::If(c, yes, no) => {
                    let c = self.regs[*c as usize];
                    self.go(yes, &core::array::from_fn(|i| mask[i] & c[i]), &mut place);
                    self.go(no, &core::array::from_fn(|i| mask[i] & !c[i]), &mut place);
                }
                end => {
                    for i in 0..N {
                        if mask[i] != 0 {
                            place[i] = OUT;
                            if *end == End::Kill {
                                left &= !(1 << i);
                            }
                        }
                    }
                }
            }
        }
    }

    fn go(&mut self, e: &Edge, mask: &Lanes, place: &mut [usize; N]) {
        if *mask == [0; N] {
            return;
        }
        self.moved.clear();
        let from = e.moves.iter().map(|m| self.regs[m.1 as usize]);
        self.moved.extend(from);
        for (n, &(to, _)) in e.moves.iter().enumerate() {
            let to = &mut self.regs[to as usize];
            *to = lanes::select(mask, &self.moved[n], to);
        }
        for i in 0..N {
            if mask[i] != 0 {
                place[i] = e.to;
            }
        }
    }

    fn step(&mut self, op: &Op, mask: &Lanes) {
        let r = |n: u32| &self.regs[n as usize];
        let (to, v) = match *op {
            Op::One(o, to, a) => (to, one(o, r(a))),
            Op::Two(o, to, a, b) => (to, two(o, r(a), r(b))),
            Op::Select(to, c, a, b) => (to, lanes::select(r(c), r(a), r(b))),
            Op::Get { to, base, len, at } => {
                let at = r(at);
                let get = |i: usize| if at[i] < len { r(base + at[i])[i] } else { 0 };
                (to, core::array::from_fn(get))
            }
            Op::Put {
                from,
                base,
                len,
                at,
            } => {
                let (from, at) = (*r(from), *r(at));
                for i in 0..N {
                    if mask[i] != 0 && at[i] < len {
                        self.regs[(base + at[i]) as usize][i] = from[i];
                    }
                }
                return;
            }
            Op::Sample {
                to,
                texture,
                at: [u, v],
                deep,
                level,
            } => {
                let texture = self.textures[texture as usize];
                let get = |r: Option<u32>| r.map_or([0; N], |r| self.regs[r as usize]);
                let all = [Some(u), Some(v), deep, level].map(get);
                for i in (0..N).filter(|&i| mask[i] != 0) {
                    let [u, v, deep, level] = all.map(|r| f32::from_bits(r[i]));
                    // Without a picture black, as WebGL has it.
                    let color =
                        texture.map_or([0.0, 0.0, 0.0, 1.0], |t| t.look_up([u, v, deep], level));
                    for (n, c) in color.into_iter().enumerate() {
                        self.regs[to as usize + n][i] = c.to_bits();
                    }
                }
                return;
            }
            Op::Size { to, texture, axis } => {
                let size = self.textures[texture as usize].map_or(1, |t| match axis {
                    0 => t.width,
                    _ => t.height,
                });
                (to, lanes::splat(size as f32))
            }
            Op::Read {
                to,
                buffer,
                offset,
                at,
            } => {
                let bytes = self.buffers[buffer as usize];
                let get = |more: u32| {
                    let at = u64::from(offset) + u64::from(more);
                    let word = usize::try_from(at)
                        .ok()
                        .and_then(|at| bytes.get(at..)?.first_chunk());
                    word.map_or(0, |w| u32::from_le_bytes(*w))
                };
                (
                    to,
                    match at {
                        None => [get(0); N],
                        Some(at) => r(at).map(get),
                    },
                )
            }
        };
        let to = &mut self.regs[to as usize];
        *to = if *mask == [u32::MAX; N] {
            v
        } else {
            lanes::select(mask, &v, to)
        };
    }
}

fn mask(b: bool) -> u32 {
    if b { u32::MAX } else { 0 }
}

fn one(o: One, a: &Lanes) -> Lanes {
    match o {
        One::Copy => *a,
        One::Neg => a.map(|v| v ^ 1 << 31),
        One::Abs => a.map(|v| v & 0x7fff_ffff),
        One::Sign => a.map(|v| match f32::from_bits(v) {
            _ if v << 1 == 0 || v & 0x7fff_ffff > 0x7f80_0000 => 0,
            _ => 1f32.to_bits() | v & 1 << 31,
        }),
        One::Sqrt => lanes::sqrt(a),
        One::Floor => lanes::floor(a),
        One::Ceil => lanes::ceil(a),
        One::Trunc => lanes::trunc(a),
        One::Round => lanes::round(a),
        One::Sin => lanes::sin(a),
        One::Cos => lanes::cos(a),
        One::Exp2 => lanes::exp2(a),
        One::Log2 => lanes::log2(a),
        One::IsNan => a.map(|v| mask(v & 0x7fff_ffff > 0x7f80_0000)),
        One::IsInf => a.map(|v| mask(v & 0x7fff_ffff == 0x7f80_0000)),
        One::ToInt => lanes::to_int(a),
        One::ToUint => lanes::to_uint(a),
        One::FromInt => lanes::from_int(a),
        One::FromUint => lanes::from_uint(a),
        One::INeg => a.map(u32::wrapping_neg),
        One::IAbs => a.map(|v| (v as i32).unsigned_abs()),
        One::ISign => a.map(|v| (v as i32).signum() as u32),
        One::Not => lanes::not(a),
        // Four by four pixels, line by line.
        One::Across | One::Down => {
            let step = if o == One::Across { 1 } else { 4 };
            let first = |i: usize| i & !5;
            let next = core::array::from_fn(|i| a[first(i) + step]);
            lanes::sub(&next, &core::array::from_fn(|i| a[first(i)]))
        }
    }
}

fn two(o: Two, a: &Lanes, b: &Lanes) -> Lanes {
    let each = |f: fn(u32, u32) -> u32| core::array::from_fn(|i| f(a[i], b[i]));
    match o {
        Two::Add => lanes::add(a, b),
        Two::Sub => lanes::sub(a, b),
        Two::Mul => lanes::mul(a, b),
        Two::Div => lanes::div(a, b),
        Two::Min => lanes::min(a, b),
        Two::Max => lanes::max(a, b),
        Two::Atan2 => lanes::atan2(a, b),
        Two::Eq => lanes::eq(a, b),
        Two::Lt => lanes::lt(a, b),
        Two::Le => lanes::le(a, b),
        Two::IAdd => each(u32::wrapping_add),
        Two::ISub => each(u32::wrapping_sub),
        Two::IMul => each(u32::wrapping_mul),
        // A division by zero has no defined result; here it is 0.
        Two::UDiv => each(|a, b| a.checked_div(b).unwrap_or(0)),
        Two::UMod => each(|a, b| a.checked_rem(b).unwrap_or(0)),
        Two::SDiv => each(|a, b| match b {
            0 => 0,
            _ => (a as i32).wrapping_div(b as i32) as u32,
        }),
        Two::SRem => each(|a, b| match b {
            0 => 0,
            _ => (a as i32).wrapping_rem(b as i32) as u32,
        }),
        // With the sign of b.
        Two::SMod => each(|a, b| match (a as i32, b as i32) {
            (_, 0) => 0,
            (a, b) => {
                let r = a.wrapping_rem(b);
                (if r != 0 && (r < 0) != (b < 0) {
                    r + b
                } else {
                    r
                }) as u32
            }
        }),
        Two::Shl => each(u32::wrapping_shl),
        Two::Shr => each(u32::wrapping_shr),
        Two::Sar => each(|a, b| (a as i32).wrapping_shr(b) as u32),
        Two::And => each(|a, b| a & b),
        Two::Or => each(|a, b| a | b),
        Two::Xor => each(|a, b| a ^ b),
        Two::IEq => each(|a, b| mask(a == b)),
        Two::ULt => each(|a, b| mask(a < b)),
        Two::ULe => each(|a, b| mask(a <= b)),
        Two::SLt => each(|a, b| mask((a as i32) < b as i32)),
        Two::SLe => each(|a, b| mask(a as i32 <= b as i32)),
    }
}
