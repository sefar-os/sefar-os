// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Pixel programs in the language of Ivy Bridge's execution units (PRM
//! volume 4 part 3), made from sefar-3d's steps. Eight pixels at once; a
//! number of a program is one register of eight.
//!
//! A program with one way through becomes just its steps. In one with
//! several each pixel keeps the number of the block it waits at, as in
//! sefar-3d's `Machine`: the blocks go by in their order, only pixels that
//! wait at one take part in it, and there is a jump back for those that
//! want it. The manual does not say what `jmpi` does to the card's own
//! place for each pixel, so no instruction there depends on it: all carry
//! `NoMask`, and the flags alone say who takes part.
use super::{BESIDE_COLORS, Done};
use alloc::{vec, vec::Vec};
use sefar_3d::{
    Program,
    shader::{Edge, End, One, Op, Port, Reg, Special, Two, edges, reads, writes},
};

/// What the card puts into a thread's first registers: two of its own, how
/// far each pixel is towards the second and the third corner, how deep it
/// is if that is asked for, then two registers for each group of four
/// numbers from the corners.
const TOWARDS: u8 = 2;
const DEPTH: u8 = 4;
const NUMBERS: u8 = 4;
/// Red, green, blue, opacity, sent at the end. If pixels are left out, two
/// more in front say which.
const COLOR: u8 = 124;
const HEAD: u8 = 122;
/// In a program with textures or uniform numbers: the level and the place
/// that are asked for, then the four numbers that come back.
const PLACE: u8 = 117;
/// The same for a cube, whose places are directions.
const DIRECTION: u8 = 116;
const FOUND: u8 = 120;
const MOST_INPUTS: usize = 24;
/// A list that is looked up by number is asked for each of its places.
const MOST_LIST: u32 = 64;

/// The picture, then the textures, then the uniform numbers: so many
/// surfaces does the driver's table hold.
pub const MOST_SURFACES: u32 = 16;

/// A pixel that waits nowhere: it is done, or it was left out.
const OUT: u32 = 0xffff_ffff;
const LEFT_OUT: u32 = 0xffff_fffe;

const MOV: u32 = 0x01;
const SEL: u32 = 0x02;
const NOT: u32 = 0x04;
const AND: u32 = 0x05;
const OR: u32 = 0x06;
const XOR: u32 = 0x07;
const SHR: u32 = 0x08;
const SHL: u32 = 0x09;
const ASR: u32 = 0x0c;
const CMP: u32 = 0x10;
const JMPI: u32 = 0x20;
const SEND: u32 = 0x31;
const MATH: u32 = 0x38;
const ADD: u32 = 0x40;
const MUL: u32 = 0x41;
const RNDD: u32 = 0x45;
const PLN: u32 = 0x5a;

// What a comparison asks, in an instruction's bits 27:24. MATH has its
// function there, SEND whom it goes to.
const EQUAL: u32 = 1;
const NOT_EQUAL: u32 = 2;
const GREATER: u32 = 3;
const GREATER_EQUAL: u32 = 4;
const LESS: u32 = 5;
const LESS_EQUAL: u32 = 6;
const LOG: u32 = 2;
const EXP: u32 = 3;
const SQRT: u32 = 4;
const SIN: u32 = 6;
const COS: u32 = 7;
const DIVIDE: u32 = 9;
const QUOTIENT: u32 = 12;
const REMAINDER: u32 = 13;
const RENDER: u32 = 5;
const SAMPLER: u32 = 2;

const BITS: u32 = 0;
const WHOLE: u32 = 1;
const HALF: u32 = 2;
const FLOAT: u32 = 7;
/// Four small floats in one word, for pixels 0 to 3 and again 4 to 7.
const FOUR: u32 = 5;

// Who takes part, bits 20:16: where the flag is set or is not set, all if
// any is, all if none is.
const SET: u32 = 1;
const UNSET: u32 = 0x11;
const ANY: u32 = 8;
const NONE: u32 = 0x18;
const NO_MASK: u32 = 1 << 9;
/// In an instruction's third word: the second flag, not the first.
const SECOND: u32 = 1 << 25;

const SIGN: u32 = 1 << 31;

#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    Nothing,
    /// A register, plain, without its sign or with the other one.
    Whole(u8, u32),
    /// The same number for all: which of a register's eight.
    One(u8, u32),
    /// One number for the first four pixels, the next for the others.
    Fours(u8, u32),
    /// For each square of four pixels that of its first, second or third,
    /// as it is or with the other sign.
    Square(u8, u32, u32),
    Bits(u32),
}
const PLAIN: u32 = 0;
const ABS: u32 = 1;
const NEG: u32 = 2;

#[derive(Clone, Copy)]
struct Step {
    op: u32,
    ask: u32,
    only: u32,
    /// The kinds of what is written and of the two sides.
    kinds: [u32; 3],
    to: u8,
    a: From,
    b: From,
}

impl Step {
    fn words(self) -> [u32; 4] {
        // Eight wide and in order; a register's numbers one after another.
        let side = |s: From| match s {
            From::Nothing => (0, 0),
            From::Whole(r, sign) => (1, 0x8d_0000 | sign << 13 | u32::from(r) << 5),
            From::One(r, n) => (1, (u32::from(r) << 5) | (n * 4)),
            From::Fours(r, n) => (1, 0x28_0000 | u32::from(r) << 5 | (n * 4)),
            From::Square(r, n, sign) => (1, 0x68_0000 | sign << 13 | u32::from(r) << 5 | (n * 4)),
            From::Bits(v) => (3, v),
        };
        let ((file_a, a), (file_b, b)) = (side(self.a), side(self.b));
        let [to, kind_a, kind_b] = self.kinds;
        // A value in the instruction is always in its last word.
        let (a, b) = if file_a == 3 { (0, a) } else { (a, b) };
        [
            self.op | self.only << 16 | 3 << 21 | self.ask << 24,
            1 | to << 2
                | file_a << 5
                | kind_a << 7
                | file_b << 10
                | kind_b << 12
                | u32::from(self.to) << 21
                | 1 << 29,
            a,
            b,
        ]
    }
}

/// One pixel mask of 16 bits, not eight numbers of 32: a register's byte
/// 28, where the card keeps which pixels are lit, or a flag.
#[derive(Clone, Copy)]
enum Mask {
    Lit(u8),
    First,
    Second,
}
impl Mask {
    /// File, and register with byte.
    fn place(self) -> (u32, u32) {
        match self {
            Mask::Lit(r) => (1, u32::from(r) << 5 | 28),
            Mask::First => (0, 0x30 << 5),
            Mask::Second => (0, 0x30 << 5 | 2),
        }
    }
}
/// A flag may only be the first of two (volume 4 part 3, "Execution
/// Units"): as the second it stopped a real HD 4000.
fn masks(op: u32, to: Mask, a: Mask, b: Option<Mask>) -> [u32; 4] {
    let ((file, to), (file_a, a)) = (to.place(), a.place());
    let (file_b, b) = b.map_or((0, 0), Mask::place);
    [
        op | NO_MASK,
        file | HALF << 2 | file_a << 5 | HALF << 7 | file_b << 10 | HALF << 12 | to << 16 | 1 << 29,
        a,
        b,
    ]
}

/// The first number of a message's header as the thread has it, but for
/// what says that more than colors comes along (`BESIDE_COLORS`). The card
/// gives the thread no promise about the lowest of those bits.
const fn nothing_else(header: u8) -> [u32; 4] {
    one_word(AND, (header, 0), (header, 0), !BESIDE_COLORS)
}
/// One word of a register (which of its eight), whoever takes part: `op`
/// of another one and a value.
const fn one_word(op: u32, to: (u8, u32), from: (u8, u32), value: u32) -> [u32; 4] {
    [
        op | NO_MASK,
        1 | 1 << 5 | 3 << 10 | (to.1 * 4) << 16 | (to.0 as u32) << 21 | 1 << 29,
        (from.0 as u32) << 5 | (from.1 * 4),
        value,
    ]
}

/// Hand the four color registers to the render target and end.
const fn send(first: u32) -> [u32; 4] {
    let (length, kind) = (4 << 25, 4 << 8);
    [
        SEND | 3 << 21 | RENDER << 24,
        0x2000_1fa8,
        0x8d_0000 | first << 5,
        1 << 31 | length | 12 << 14 | 1 << 12 | kind,
    ]
}
/// The same with the two registers in front that say which pixels count.
const fn send_some() -> [u32; 4] {
    let [op, kinds, _, what] = send(0);
    [
        op,
        kinds,
        0x8d_0000 | (HEAD as u32) << 5,
        (what + (2 << 25)) | 1 << 19,
    ]
}

/// Have the sampler look texture `n` up, for eight pixels: its state is
/// sampler `n`, its surface comes after the picture's. The level is given
/// (`sample_l`), so that the card need not find one.
const fn look_up(n: u32) -> [u32; 4] {
    let (length, back) = (3 << 25, 4 << 20);
    [
        SEND | 3 << 21 | SAMPLER << 24,
        0x2000_1fa9 | (FOUND as u32) << 21,
        0x8d_0000 | (PLACE as u32) << 5,
        length | back | 1 << 17 | 2 << 12 | n << 8 | (n + 1),
    ]
}
/// The same with a direction for a place.
const fn look_around(n: u32) -> [u32; 4] {
    let [op, kinds, _, what] = look_up(n);
    [
        op,
        kinds,
        0x8d_0000 | (DIRECTION as u32) << 5,
        what + (1 << 25),
    ]
}
/// The same for an entry of a buffer (`ld`), by its number alone: zeros
/// past the end.
const fn fetch(surface: u32) -> [u32; 4] {
    let [op, kinds, from, _] = look_up(0);
    [
        op,
        kinds,
        from,
        1 << 25 | 4 << 20 | 1 << 17 | 7 << 12 | surface,
    ]
}

/// Uniform numbers as the program reads them: which buffer, and whether
/// four words at a time or one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub buffer: u32,
    pub four: bool,
}

#[path = "gen7_eu_vertex.rs"]
pub mod vertex;

pub struct Kernel {
    pub words: Vec<u32>,
    /// How many textures it looks up, and buffers of uniform numbers it has.
    pub textures: u32,
    /// Which of the textures are cubes, bit by bit.
    pub cubes: u32,
    /// Words that are to hold how wide (0) or high (1) a texture is.
    pub sizes: Vec<(usize, u32, u32)>,
    pub buffers: u32,
    /// The surfaces after those.
    pub views: Vec<View>,
    /// Groups of four numbers it takes from the corners.
    pub groups: u32,
    /// The group with where in its point a pixel is.
    pub sprite: Option<u32>,
    /// The first register with those.
    pub numbers: u32,
    /// It wants to know how deep a pixel is.
    pub deep: bool,
    /// It leaves pixels out.
    pub kills: bool,
    /// What it uses that not every card need have right.
    pub uses: Uses,
}

impl Kernel {
    /// For a test: the message with its header, but every pixel stays.
    pub fn leave_nothing_out(&mut self) {
        // The last but one says who stays.
        if let (true, Some(at)) = (self.kills, self.words.len().checked_sub(8)) {
            let same = masks(MOV, Mask::Lit(HEAD + 1), Mask::Lit(1), None);
            self.words[at..at + 4].copy_from_slice(&same);
        }
    }
}

/// What a program wants from the card beyond sums and textures, each with
/// a test and an answer of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uses {
    /// Several ways through.
    pub ways: bool,
    /// Whole numbers, and steps to and from them.
    pub whole: bool,
    /// Functions of numbers with a fraction.
    pub functions: bool,
    pub uniforms: bool,
    pub kills: bool,
    /// Where a pixel is, how deep, on which side.
    pub place: bool,
    /// The numbers of the pixels beside one, also outside the triangle.
    pub neighbours: bool,
}

impl Uses {
    fn each(self) -> [(bool, &'static str); 7] {
        [
            (self.ways, "several ways through a program"),
            (self.whole, "whole numbers"),
            (self.functions, "functions"),
            (self.uniforms, "uniform numbers"),
            (self.kills, "pixels that are left out"),
            (self.place, "the pixel's own place or side"),
            (self.neighbours, "the pixels beside one"),
        ]
    }
    /// The first thing a card that has `right` right lacks for this.
    pub fn beyond(self, right: Self) -> Option<&'static str> {
        let mut both = self.each().into_iter().zip(right.each());
        both.find(|(want, has)| want.0 && !has.0).map(|b| b.0.1)
    }
    /// A picture of a program with these came out wrong. What came out right
    /// elsewhere is not to blame, unless nothing else is left; and what is
    /// known to be wrong explains it.
    pub fn blame(self, right: Self, wrong: Self) -> Self {
        if self.both(wrong) != Self::default() {
            return wrong;
        }
        // What came last builds on all the others.
        let last = Self {
            neighbours: self.neighbours,
            ..Self::default()
        };
        match self.both(right.not()) {
            new if new == Self::default() && self.neighbours => wrong.either(last),
            new if new == Self::default() => wrong.either(self),
            new => wrong.either(new),
        }
    }
    pub fn both(self, o: Self) -> Self {
        self.with(o, |a, b| a && b)
    }
    pub fn either(self, o: Self) -> Self {
        self.with(o, |a, b| a || b)
    }
    pub fn not(self) -> Self {
        self.with(self, |a, _| !a)
    }
    fn with(self, o: Self, f: fn(bool, bool) -> bool) -> Self {
        Self {
            ways: f(self.ways, o.ways),
            whole: f(self.whole, o.whole),
            functions: f(self.functions, o.functions),
            uniforms: f(self.uniforms, o.uniforms),
            kills: f(self.kills, o.kills),
            place: f(self.place, o.place),
            neighbours: f(self.neighbours, o.neighbours),
        }
    }
}

/// The blocks of a program as the card is to have them.
struct Shape {
    blocks: Vec<(Vec<Op>, End)>,
    /// Those of its numbers that never change.
    fixed: Vec<Option<u32>>,
    /// What the pixels start with.
    initial: Vec<(Reg, u32)>,
    /// Several ways through, or lists: numbers live longer than a block.
    several: bool,
}

impl Shape {
    fn new(p: &Program) -> Done<Self> {
        let mut fixed = vec![None; p.registers as usize];
        for &(r, bits) in &p.constants {
            fixed[r as usize] = Some(bits);
        }
        let list = |op: &Op| matches!(op, Op::Get { .. } | Op::Put { .. });
        let several = p.kills
            || p.blocks
                .iter()
                .any(|b| matches!(b.end, End::If(..)) || b.ops.iter().any(list));
        let unused = p.special_in.iter().filter(|s| s.0 == Special::Unused);
        let start = p
            .initial
            .iter()
            .copied()
            .chain(unused.map(|s| (s.1, 0)))
            .collect();
        let mut s = Self {
            blocks: Vec::new(),
            fixed,
            initial: start,
            several,
        };
        if several {
            s.blocks = (p.blocks.iter())
                .map(|b| (b.ops.clone(), b.end.clone()))
                .collect();
            let there = s.blocks.len();
            let all = s.blocks.iter().flat_map(|b| edges(&b.1));
            if there == 0 || all.into_iter().any(|e| e.to >= there) {
                return Err("a block that is not there");
            }
        } else {
            let ops = s.straight(p)?;
            s.blocks.push((ops, End::Done));
        }
        Ok(s)
    }

    /// The steps of a program that has one way through, in their order.
    /// What it starts with and what moves between its blocks become steps
    /// too.
    fn straight(&mut self, p: &Program) -> Done<Vec<Op>> {
        let mut ops = Vec::new();
        for (r, bits) in core::mem::take(&mut self.initial) {
            self.fixed.push(Some(bits));
            ops.push(Op::One(One::Copy, r, self.fixed.len() as Reg - 1));
        }
        let (mut here, mut seen) = (0, 0);
        loop {
            let block = p.blocks.get(here).ok_or("a block that is not there")?;
            ops.extend(block.ops.iter().cloned());
            seen += 1;
            match &block.end {
                End::Done => return Ok(ops),
                End::Jump(e) if seen < p.blocks.len() => {
                    // All read before any is written.
                    let first = self.fixed.len() as Reg;
                    self.fixed.extend(e.moves.iter().map(|_| None));
                    let between = e.moves.iter().zip(first..);
                    ops.extend(between.clone().map(|(m, n)| Op::One(One::Copy, n, m.1)));
                    ops.extend(between.map(|(m, n)| Op::One(One::Copy, m.0, n)));
                    here = e.to;
                }
                _ => return Err("a program that goes round for ever"),
            }
        }
    }

    /// Whether anything reads `r`.
    fn wants(&self, p: &Program, r: Reg) -> bool {
        let mut found = p.outputs.iter().any(|o| o.reg == r);
        for (ops, end) in &self.blocks {
            ops.iter().for_each(|op| reads(op, |x| found |= x == r));
            found |= matches!(end, End::If(c, ..) if *c == r);
            found |= edges(end).flat_map(|e| &e.moves).any(|m| m.1 == r);
        }
        found
    }

    /// The numbers that live longer than one block: from which block to
    /// which each keeps its register, and those that somebody might read
    /// before they were set. Those start as zeros: what another program
    /// left in a register is not for this one.
    ///
    /// Pixels wait at blocks further on while others go round again. So a
    /// number that lives anywhere in a loop keeps its register all of it.
    fn spans(&self, p: &Program, given: &[Reg]) -> (Vec<Option<(usize, usize)>>, Vec<Reg>) {
        let count = self.fixed.len();
        let words = count.div_ceil(64);
        let end = self.blocks.len();
        let mut span: Vec<Option<(usize, usize)>> = vec![None; count];
        // More than one block, or read there before it is written.
        let mut far = vec![false; count];
        let mut first_read: Vec<Vec<u64>> = Vec::new();
        let mut written: Vec<Vec<u64>> = Vec::new();
        for (n, (ops, last)) in self.blocks.iter().enumerate() {
            let (mut early, mut set) = (vec![0u64; words], vec![0u64; words]);
            let mut see = |r: Reg| {
                let s = span[r as usize].get_or_insert((n, n));
                far[r as usize] |= s.0 != n;
                s.1 = n;
            };
            let mut read = |set: &[u64], r: Reg| {
                see(r);
                let (w, bit) = (r as usize / 64, 1 << (r % 64));
                early[w] |= bit & !set[w];
            };
            for op in ops {
                reads(op, |r| read(&set, r));
                let (to, many) = writes(op);
                if !matches!(op, Op::Put { .. }) {
                    (to..to + many).for_each(|r| set[r as usize / 64] |= 1 << (r % 64));
                }
            }
            if let End::If(c, ..) = last {
                read(&set, *c);
            }
            for m in edges(last).flat_map(|e| &e.moves) {
                read(&set, m.1);
            }
            for op in ops {
                let (to, many) = writes(op);
                (to..to + many).for_each(&mut see);
            }
            // Written at the end of this block for another one.
            edges(last).flat_map(|e| &e.moves).for_each(|m| see(m.0));
            for m in edges(last).flat_map(|e| &e.moves) {
                far[m.0 as usize] = true;
            }
            first_read.push(early);
            written.push(set);
        }
        for (r, far) in far.iter_mut().enumerate() {
            let bit = 1u64 << (r % 64);
            *far |= first_read.iter().any(|e| e[r / 64] & bit != 0);
        }
        // What is still wanted where a block begins; the outputs at the end.
        let mut out = vec![0u64; words];
        for o in &p.outputs {
            out[o.reg as usize / 64] |= 1 << (o.reg % 64);
        }
        let mut live = vec![vec![0u64; words]; end];
        loop {
            let mut more = false;
            for n in (0..end).rev() {
                let last = &self.blocks[n].1;
                let mut after = vec![0u64; words];
                if *last == End::Done {
                    after.clone_from(&out);
                }
                for e in edges(last) {
                    let mut there = live[e.to].clone();
                    e.moves
                        .iter()
                        .for_each(|m| there[m.0 as usize / 64] &= !(1 << (m.0 % 64)));
                    after.iter_mut().zip(&there).for_each(|(a, t)| *a |= t);
                }
                for w in 0..words {
                    let now = first_read[n][w] | after[w] & !written[n][w];
                    more |= now != live[n][w];
                    live[n][w] = now;
                }
            }
            if !more {
                break;
            }
        }
        let is = |set: &[u64], r: usize| set[r / 64] >> (r % 64) & 1 != 0;
        let given = |r: usize| given.contains(&(r as Reg));
        let unset = (0..count).filter(|&r| {
            self.fixed[r].is_none() && is(&live[0], r) && !given(r) && {
                let mut start = self.initial.iter();
                !start.any(|i| i.0 as usize == r)
            }
        });
        let unset: Vec<Reg> = unset.map(|r| r as Reg).collect();
        for (r, s) in span.iter_mut().enumerate() {
            let output = is(&out, r);
            let begins = is(&live[0], r) || given(r);
            if self.fixed[r].is_some() || !(far[r] || output || begins) {
                *s = None;
                continue;
            }
            // A given number nobody wants has no register at all.
            if let Some((from, to)) = s {
                *from = if begins { 0 } else { *from };
                *to = if output { end } else { *to };
            } else if output {
                *s = Some((0, end));
            }
        }
        let back: Vec<(usize, usize)> = (self.blocks.iter().enumerate())
            .flat_map(|(n, b)| edges(&b.1).map(move |e| (e.to, n)))
            .filter(|(to, from)| to <= from)
            .collect();
        for (from, to) in span.iter_mut().flatten() {
            loop {
                let old = (*from, *to);
                for &(start, end) in &back {
                    if *from <= end && *to >= start {
                        (*from, *to) = ((*from).min(start), (*to).max(end));
                    }
                }
                if old == (*from, *to) {
                    break;
                }
            }
        }
        (span, unset)
    }
}

struct Writer {
    words: Vec<u32>,
    free: Vec<u8>,
    /// Registers of what the step at hand reads and nobody will after it:
    /// only what it makes may go there, as that is written last.
    held: Vec<u8>,
    /// Where each of the program's numbers is, and until which step of its
    /// block.
    place: Vec<Option<u8>>,
    last: Vec<usize>,
    fixed: Vec<Option<u32>>,
    /// Those that live longer than a block: written only for the pixels
    /// that are there.
    kept: Vec<bool>,
    /// In a program with several ways: the block of each pixel, whether
    /// that is this one, and where a number is made that is kept.
    ways: Option<[u8; 3]>,
    textures: u32,
    cubes: u32,
    sizes: Vec<(usize, u32, u32)>,
    views: Vec<View>,
    /// The four uniform numbers in `FOUND`: of which surface, from where.
    have: Option<(u32, u32)>,
    whole: bool,
    functions: bool,
}

/// For textures of one level each.
pub fn compile(p: &Program) -> Done<Kernel> {
    compile_for(p, 0)
}
/// `levels`: which of the program's textures have some, bit by bit, or are
/// looked at in another way where they are small. Only for those is it
/// worked out how small.
pub fn compile_for(p: &Program, levels: u32) -> Done<Kernel> {
    let p = &p.with_levels(levels);
    let neighbours = p.asks_neighbours();
    if p.special_out.iter().any(|s| s.0 != Special::Unused) {
        return Err("a depth from the program");
    }
    if p.inputs.iter().any(|i| i.flat) {
        return Err("numbers that are not blended");
    }
    if p.inputs.len() > MOST_INPUTS {
        return Err("too many numbers from the corners");
    }
    if p.outputs.iter().any(|o| o.location != 0) {
        return Err("more than one picture");
    }
    let shape = Shape::new(p)?;
    let find = |s: Special| {
        let mut all = p.special_in.iter();
        all.find(|x| x.0 == s).map(|x| x.1)
    };
    let part = |n: u32| find(Special::FragCoord).map(|r| r + n);
    let wanted = |r: Option<Reg>| r.filter(|&r| shape.wants(p, r));
    if wanted(part(3)).is_some() {
        return Err("how far a pixel is, one way or the other");
    }
    let [x, y, z] = [0, 1, 2].map(|n| wanted(part(n)));
    let side = wanted(find(Special::FrontFacing));
    let known = [
        Special::Unused,
        Special::FragCoord,
        Special::FrontFacing,
        Special::FragDepth,
        Special::PointCoord,
    ];
    if p.special_in.iter().any(|s| !known.contains(&s.0)) {
        return Err("something only corners have");
    }
    // A corner without numbers still has one group; where in a point a
    // pixel is comes as one more, which the card fills in.
    let within = [0, 1].map(|n| wanted(find(Special::PointCoord).map(|r| r + n)));
    let sprite = within.iter().any(Option::is_some);
    let own = p.inputs.len().div_ceil(4);
    let groups = (own + usize::from(sprite)).max(1) as u32;
    if groups > MOST_INPUTS as u32 / 4 {
        return Err("too many numbers from the corners");
    }
    let textures = p.textures.len() as u32;
    let read = |op: &Op| matches!(op, Op::Read { .. });
    let uniforms = shape.blocks.iter().any(|b| b.0.iter().any(read));
    let numbers = NUMBERS + u8::from(z.is_some());
    let mut end = match (textures, uniforms, p.kills) {
        (0, false, false) => COLOR,
        (0, false, true) => HEAD,
        _ if p.cubes != 0 => DIRECTION,
        _ => PLACE,
    };
    let ways = shape.several.then(|| {
        end -= 3;
        [end, end + 1, end + 2]
    });
    let start = numbers + groups as u8 * 2;
    let inputs = p.inputs.iter().filter(|i| shape.wants(p, i.reg));
    let mut given: Vec<Reg> = inputs.map(|i| i.reg).collect();
    given.extend([x, y, z, side].into_iter().chain(within).flatten());
    given.extend(shape.initial.iter().map(|i| i.0));
    let mut room = Room::new(p, &shape, &given, ways, start..end)?;
    let w = &mut room.writer;

    if let Some([place, ..]) = ways {
        let (zero, none) = (From::Bits(0), From::Nothing);
        if neighbours {
            // Whole squares of four, "to enable LOD calculations" (volume 2
            // part 1, 11.7, R1.7).
            w.all_started(place);
        } else {
            // Only pixels that are lit take part; the others of a square
            // may be anywhere outside.
            w.words.extend(masks(MOV, Mask::First, Mask::Lit(1), None));
            w.put(MOV, 0, BITS, place, From::Bits(OUT), none);
            w.step_where(SET, MOV, [BITS; 3], place, zero, none);
        }
    }
    let own_inputs = p.inputs.iter().map(|i| Some(i.reg)).enumerate();
    for (n, reg) in own_inputs.chain((own * 4..).zip(within)) {
        let Some(reg) = reg.filter(|&r| shape.wants(p, r)) else {
            continue;
        };
        let to = w.home(reg)?;
        let (group, part) = ((n / 4) as u8, n % 4);
        let numbers = numbers + group * 2 + part as u8 / 2;
        let a = From::One(numbers, part as u32 % 2 * 4);
        w.put(PLN, 0, FLOAT, to, a, From::Whole(TOWARDS, PLAIN));
    }
    // The upper left pixel of each square of four, as two halves of a word;
    // then the middle of each of the four.
    for (r, high, middle) in [(x, false, 0x3820_3820), (y, true, 0x3838_2020)] {
        let Some(r) = r else { continue };
        let to = w.home(r)?;
        let square = From::Fours(1, 2);
        match high {
            true => w.put(SHR, 0, BITS, to, square, From::Bits(16)),
            false => w.put(AND, 0, BITS, to, square, From::Bits(0xffff)),
        }
        let whole = From::Whole(to, PLAIN);
        w.turn(FLOAT, to, BITS, whole);
        let kinds = [FLOAT, FLOAT, FOUR];
        w.step_where(0, ADD, kinds, to, whole, From::Bits(middle));
    }
    if let Some(r) = z {
        let to = w.home(r)?;
        let deep = From::Whole(DEPTH, PLAIN);
        w.put(MOV, 0, FLOAT, to, deep, From::Nothing);
    }
    if let Some(r) = side {
        let to = w.home(r)?;
        w.put(AND, 0, BITS, to, From::One(0, 0), From::Bits(1 << 15));
        w.ask(EQUAL, BITS, to, From::Whole(to, PLAIN), From::Bits(0));
    }
    let mut w = room.carry_out(p, &shape)?;
    let mut color = [From::Bits(0); 4];
    for o in &p.outputs {
        *color.get_mut(o.component as usize).ok_or("a fifth color")? = w.from(o.reg)?;
    }
    for (n, from) in color.into_iter().enumerate() {
        w.put(MOV, 0, FLOAT, COLOR + n as u8, from, From::Nothing);
    }
    let mut last = send(COLOR.into());
    if let (true, Some([place, _, spare])) = (p.kills, ways) {
        // The thread's own first two registers, but for the pixels that
        // were left out.
        for n in 0..2 {
            let own = From::Whole(n, PLAIN);
            w.put(MOV, 0, BITS, HEAD + n, own, From::Nothing);
        }
        w.words.extend(nothing_else(HEAD));
        let stays = From::Whole(place, PLAIN);
        w.ask(NOT_EQUAL, BITS, spare, stays, From::Bits(LEFT_OUT));
        let (to, lit) = (Mask::Lit(HEAD + 1), Mask::Lit(1));
        w.words.extend(masks(AND, to, Mask::Second, Some(lit)));
        last = send_some();
    }
    last[0] |= w.bare();
    w.words.extend(last);
    Ok(Kernel {
        words: w.words,
        textures,
        cubes: p.cubes,
        sizes: w.sizes,
        buffers: p.buffers.len() as u32,
        groups,
        sprite: sprite.then_some(own as u32),
        numbers: numbers.into(),
        deep: z.is_some(),
        kills: p.kills,
        uses: Uses {
            ways: ways.is_some(),
            whole: w.whole,
            functions: w.functions,
            uniforms: !w.views.is_empty(),
            kills: p.kills,
            place: [x, y, z, side].iter().any(Option::is_some),
            neighbours,
        },
        views: w.views,
    })
}

/// A writer and the registers its program's numbers may have.
struct Room {
    writer: Writer,
    all: core::ops::Range<u8>,
    /// Those that are taken, block by block.
    lists: Vec<Vec<u8>>,
    /// Numbers that are to start as zeros.
    unset: Vec<Reg>,
}

impl Room {
    /// `given`: what is there before the first block.
    fn new(
        p: &Program,
        shape: &Shape,
        given: &[Reg],
        ways: Option<[u8; 3]>,
        all: core::ops::Range<u8>,
    ) -> Done<Self> {
        let count = shape.fixed.len();
        let (spans, unset) = match ways {
            Some(_) => shape.spans(p, given),
            None => (vec![None; count], Vec::new()),
        };
        let mut w = Writer {
            words: Vec::new(),
            free: all.clone().rev().collect(),
            held: Vec::new(),
            place: vec![None; count],
            last: vec![0; count],
            kept: spans.iter().map(|s| s.is_some()).collect(),
            fixed: shape.fixed.clone(),
            ways,
            textures: p.textures.len() as u32,
            cubes: p.cubes,
            sizes: Vec::new(),
            views: Vec::new(),
            have: None,
            whole: false,
            functions: false,
        };
        // The kept ones, by where they begin: each gets the first register
        // that no other has there.
        let mut order: Vec<usize> = (0..count).filter(|&r| spans[r].is_some()).collect();
        order.sort_by_key(|&r| spans[r]);
        let mut until = [None; 128];
        let mut lists = vec![Vec::new(); shape.blocks.len() + 1];
        for r in order {
            let Some((from, to)) = spans[r] else { continue };
            let mut free = all.clone();
            let at = free.find(|&g| until[g as usize].is_none_or(|u| u < from));
            let at = at.ok_or("too many numbers at once")?;
            until[at as usize] = Some(to);
            w.place[r] = Some(at);
            lists[from..=to].iter_mut().for_each(|l| l.push(at));
        }
        w.count_last(shape, 0, p);
        Ok(Self {
            writer: w,
            all,
            lists,
            unset,
        })
    }

    /// What the program starts with, then its steps.
    fn carry_out(self, p: &Program, shape: &Shape) -> Done<Writer> {
        let mut w = self.writer;
        let zeros = self.unset.iter().map(|&r| (r, 0));
        for (r, bits) in shape.initial.iter().copied().chain(zeros) {
            if w.place[r as usize].is_some() {
                let to = w.home(r)?;
                w.put(MOV, 0, BITS, to, From::Bits(bits), From::Nothing);
            }
        }
        if w.ways.is_some() {
            w.blocks(shape, &self.lists, self.all, p)?;
        } else {
            for (n, op) in shape.blocks[0].0.iter().enumerate() {
                w.step(n, op)?;
            }
        }
        Ok(w)
    }
}

impl Writer {
    /// In a program with several ways: all that the card has started wait at
    /// the first block, the others nowhere. No jump may come before this, so
    /// that the card's own mask still counts.
    fn all_started(&mut self, place: u8) {
        self.put(MOV, 0, BITS, place, From::Bits(OUT), From::Nothing);
        self.put(MOV, 0, BITS, place, From::Bits(0), From::Nothing);
        let at = self.words.len() - 4;
        self.words[at] &= !NO_MASK;
    }
    fn bare(&self) -> u32 {
        if self.ways.is_some() { NO_MASK } else { 0 }
    }
    /// The flag for questions: in a program with several ways the first
    /// says who takes part.
    fn flag(&self) -> u32 {
        if self.ways.is_some() { SECOND } else { 0 }
    }
    fn step_where(&mut self, only: u32, op: u32, kinds: [u32; 3], to: u8, a: From, b: From) {
        let step = Step {
            op,
            ask: 0,
            only,
            kinds,
            to,
            a,
            b,
        };
        let mut words = step.words();
        words[0] |= self.bare();
        self.words.extend(words);
    }
    fn put(&mut self, op: u32, ask: u32, kind: u32, to: u8, a: From, b: From) {
        self.step_where(0, op, [kind; 3], to, a, b);
        let at = self.words.len() - 4;
        self.words[at] |= ask << 24;
    }
    /// A comparison: all bits or none, and the flag for `choose` and `if_so`.
    fn ask(&mut self, ask: u32, kind: u32, to: u8, a: From, b: From) {
        self.put(CMP, ask, kind, to, a, b);
        let at = self.words.len() - 2;
        self.words[at] |= self.flag();
    }
    /// Where the last question was answered with yes (or with no) `a`, else
    /// `b`, which alone may be a value.
    fn choose(&mut self, only: u32, to: u8, a: From, b: From) {
        self.step_where(only, SEL, [BITS; 3], to, a, b);
        let at = self.words.len() - 2;
        self.words[at] |= self.flag();
    }
    /// Only where the last question was answered with yes.
    fn if_so(&mut self, to: u8, from: From) {
        self.step_where(SET, MOV, [BITS; 3], to, from, From::Nothing);
        // For a value the word is empty but for this.
        let at = self.words.len() - 2;
        self.words[at] |= self.flag();
    }
    /// A number of one kind as another.
    fn turn(&mut self, kind: u32, to: u8, from: u32, a: From) {
        self.step_where(0, MOV, [kind, from, from], to, a, From::Nothing);
    }
    fn take(&mut self) -> Done<u8> {
        self.free.pop().ok_or("too many numbers at once")
    }
    fn some<const N: usize>(&mut self) -> Done<[u8; N]> {
        let mut all = [0; N];
        for r in &mut all {
            *r = self.take()?;
        }
        Ok(all)
    }
    fn give<const N: usize>(&mut self, all: [u8; N]) {
        self.free.extend(all.into_iter().rev());
    }
    /// The register of a number that is about to be written.
    fn home(&mut self, r: Reg) -> Done<u8> {
        if self.fixed[r as usize].is_some() {
            return Err("a constant that is written");
        }
        if let Some(at) = self.place[r as usize] {
            return Ok(at);
        }
        let at = self.held.pop().map_or_else(|| self.take(), Ok)?;
        self.place[r as usize] = Some(at);
        Ok(at)
    }
    fn from(&self, r: Reg) -> Done<From> {
        let r = r as usize;
        let own = || self.place[r].map(|at| From::Whole(at, PLAIN));
        (self.fixed[r].map(From::Bits).or_else(own)).ok_or("a number that nobody set")
    }
    /// In a register, if need be in `spare`.
    fn whole(&mut self, from: From, spare: u8) -> From {
        if let From::Bits(_) = from {
            self.put(MOV, 0, BITS, spare, from, From::Nothing);
            return From::Whole(spare, PLAIN);
        }
        from
    }

    /// Until which step of block `n` its own numbers are wanted.
    fn count_last(&mut self, shape: &Shape, n: usize, p: &Program) {
        let (ops, end) = &shape.blocks[n];
        let last = &mut self.last;
        for op in ops {
            let (to, many) = writes(op);
            (to..to + many).for_each(|r| last[r as usize] = 0);
        }
        for (n, op) in ops.iter().enumerate() {
            reads(op, |r| last[r as usize] = n);
        }
        if let End::If(c, ..) = end {
            last[*c as usize] = usize::MAX;
        }
        for m in edges(end).flat_map(|e| &e.moves) {
            last[m.1 as usize] = usize::MAX;
        }
        if self.ways.is_none() {
            for o in &p.outputs {
                last[o.reg as usize] = usize::MAX;
            }
        }
        for (r, kept) in self.kept.iter().enumerate() {
            if *kept {
                last[r] = usize::MAX;
            }
        }
    }

    /// All blocks, in their order.
    fn blocks(
        &mut self,
        shape: &Shape,
        lists: &[Vec<u8>],
        all: core::ops::Range<u8>,
        p: &Program,
    ) -> Done {
        let [place, here, _] = self.ways.ok_or("one way")?;
        let mut starts = Vec::new();
        for (n, (ops, end)) in shape.blocks.iter().enumerate() {
            starts.push(self.words.len());
            self.have = None;
            self.free = all
                .clone()
                .rev()
                .filter(|r| !lists[n].contains(r))
                .collect();
            self.count_last(shape, n, p);
            // Who waits here? The first flag, and all bits or none.
            let (waits, me) = (From::Whole(place, PLAIN), From::Bits(n as u32));
            self.put(CMP, EQUAL, BITS, here, waits, me);
            let past = self.jump(NONE, 0);
            for (n, op) in ops.iter().enumerate() {
                self.step(n, op)?;
            }
            let there = |e: &Edge| Some(e.to).filter(|&to| to <= n);
            let mut back = [None; 2];
            match end {
                End::Jump(e) => {
                    self.go(e, 0)?;
                    back[0] = there(e).map(|to| (to, 0));
                }
                End::If(c, yes, no) => {
                    let c = self.from(*c)?;
                    let [t] = self.some()?;
                    // Both answers before any number moves.
                    let mine = From::Whole(here, PLAIN);
                    let t_now = From::Whole(t, PLAIN);
                    self.put(AND, 0, BITS, t, mine, c);
                    self.ask(NOT_EQUAL, BITS, t, t_now, From::Bits(0));
                    self.put(XOR, 0, BITS, t, mine, t_now);
                    self.put(CMP, NOT_EQUAL, BITS, t, t_now, From::Bits(0));
                    self.give([t]);
                    self.go(yes, SECOND)?;
                    self.go(no, 0)?;
                    back = [
                        there(yes).map(|to| (to, SECOND)),
                        there(no).map(|to| (to, 0)),
                    ];
                    // The block that comes first goes first.
                    back.sort();
                }
                End::Done | End::Kill => {
                    let to = if *end == End::Kill { LEFT_OUT } else { OUT };
                    self.wait_at(to, 0);
                }
            }
            for (to, flag) in back.into_iter().flatten() {
                let at = self.jump(ANY, flag);
                self.land(at, starts[to])?;
            }
            self.land(past, self.words.len())?;
            for (r, kept) in self.kept.iter().enumerate() {
                if !kept {
                    self.place[r] = None;
                }
            }
        }
        // For what follows only the kept ones matter.
        self.free.clear();
        Ok(())
    }

    /// The pixels of a flag go on at another block.
    fn wait_at(&mut self, block: u32, flag: u32) {
        if let Some([place, ..]) = self.ways {
            let to = From::Bits(block);
            self.step_where(SET, MOV, [BITS; 3], place, to, From::Nothing);
            let at = self.words.len() - 2;
            self.words[at] |= flag;
        }
    }

    /// The pixels of a flag take an edge: its numbers move, all read before
    /// any is written.
    fn go(&mut self, e: &Edge, flag: u32) -> Done {
        let mut moves = Vec::new();
        for &(to, from) in &e.moves {
            let (to, from) = (self.home(to)?, self.from(from)?);
            if from != From::Whole(to, PLAIN) {
                moves.push((to, from));
            }
        }
        let mut spare = Vec::new();
        while !moves.is_empty() {
            // One whose old number nobody else still wants.
            let free = moves.iter().position(|&(to, _)| {
                let old = From::Whole(to, PLAIN);
                moves.iter().all(|m| m.1 != old)
            });
            if let Some(n) = free {
                let (to, from) = moves.swap_remove(n);
                self.step_where(SET, MOV, [BITS; 3], to, from, From::Nothing);
                let at = self.words.len() - 2;
                self.words[at] |= flag;
                continue;
            }
            // They go round in a ring: one steps aside.
            let old = moves[0].1;
            let t = self.take()?;
            spare.push(t);
            self.put(MOV, 0, BITS, t, old, From::Nothing);
            let aside = From::Whole(t, PLAIN);
            moves
                .iter_mut()
                .filter(|m| m.1 == old)
                .for_each(|m| m.1 = aside);
        }
        self.free.extend(spare);
        self.wait_at(e.to as u32, flag);
        Ok(())
    }

    /// A jump that still has to `land`.
    fn jump(&mut self, only: u32, flag: u32) -> usize {
        let at = self.words.len();
        let ip = 0xa0u32;
        self.words.extend([
            JMPI | NO_MASK | only << 16,
            WHOLE << 2 | WHOLE << 7 | 3 << 10 | WHOLE << 12 | ip << 21 | 1 << 29,
            ip << 5 | flag,
            0,
        ]);
        at
    }
    /// Counted from the instruction after it, in halves of one.
    fn land(&mut self, jump: usize, to: usize) -> Done {
        let far = (to as i64 - (jump as i64 + 4)) / 2;
        let far = i16::try_from(far).map_err(|_| "a jump this far")?;
        self.words[jump + 3] = i32::from(far) as u32;
        Ok(())
    }

    /// Where a step is to leave number `r`.
    fn aim(&mut self, r: Reg) -> Done<u8> {
        match self.ways {
            Some([.., made]) if self.kept[r as usize] => Ok(made),
            _ => self.home(r),
        }
    }
    /// `r` is in its `aim`: if it is kept, only the pixels that are here
    /// may have it.
    fn landed(&mut self, r: Reg) -> Done {
        let Some([.., made]) = self.ways.filter(|_| self.kept[r as usize]) else {
            return Ok(());
        };
        let to = self.home(r)?;
        // The step that made it can do that itself, unless it uses a flag.
        let at = self.words.len() - 4;
        let [op, kinds, sides, _] = self.words[at..] else {
            return Err("no step");
        };
        let plain = !matches!(op & 127, CMP | SEL | SEND | JMPI) && op >> 16 & 31 == 0;
        if plain && kinds & 3 == 1 && kinds >> 21 & 255 == made.into() && sides & SECOND == 0 {
            self.words[at] |= SET << 16;
            self.words[at + 1] = kinds & !(255 << 21) | u32::from(to) << 21;
        } else {
            let from = From::Whole(made, PLAIN);
            self.step_where(SET, MOV, [BITS; 3], to, from, From::Nothing);
        }
        Ok(())
    }
    /// The numbers of `op` that nobody wants after step `n`.
    fn release(&mut self, n: usize, op: &Op) {
        reads(op, |r| {
            let r = r as usize;
            if self.last[r] == n
                && let Some(at) = self.place[r].take()
            {
                self.held.push(at);
            }
        });
    }
    /// `r` was written by step `n`, perhaps for nobody or the last time.
    fn written(&mut self, n: usize, r: Reg) {
        self.free.append(&mut self.held);
        if self.last[r as usize] <= n
            && let Some(at) = self.place[r as usize].take()
        {
            self.free.push(at);
        }
    }

    /// One step of the program. Its target may be the register of a number
    /// it reads, so that is written last.
    fn step(&mut self, n: usize, op: &Op) -> Done {
        match *op {
            Op::Sample {
                to,
                texture,
                at,
                deep,
                level,
            } => {
                if deep.is_some() != (self.cubes >> texture & 1 != 0) {
                    return Err("a place in another kind of texture");
                }
                let first = if deep.is_some() { DIRECTION } else { PLACE };
                let level = level.map_or(Ok(From::Bits(0)), |r| self.from(r))?;
                self.put(MOV, 0, BITS, first, level, From::Nothing);
                for (n, r) in (1..).zip(at.into_iter().chain(deep)) {
                    let from = self.from(r)?;
                    self.put(MOV, 0, BITS, first + n, from, From::Nothing);
                }
                self.message(match deep {
                    Some(_) => look_around(texture),
                    None => look_up(texture),
                });
                self.have = None;
                self.release(n, op);
                self.free.append(&mut self.held);
                for part in 0..4 {
                    self.found(n, to + part, part)?;
                }
                Ok(())
            }
            // The driver puts the number there for each draw.
            Op::Size { to, texture, axis } => {
                let at = self.aim(to)?;
                let one = From::Bits(1f32.to_bits());
                self.put(MOV, 0, FLOAT, at, one, From::Nothing);
                self.sizes.push((self.words.len() - 1, texture, axis));
                self.landed(to)?;
                self.written(n, to);
                Ok(())
            }
            Op::Read {
                to,
                buffer,
                offset,
                at,
            } => {
                let part = match at {
                    None => {
                        if offset % 4 != 0 {
                            return Err("a uniform number between two words");
                        }
                        let four = View { buffer, four: true };
                        let (surface, line) = (self.view(four)?, offset >> 4);
                        if self.have != Some((surface, line)) {
                            self.put(MOV, 0, BITS, PLACE, From::Bits(line), From::Nothing);
                            self.message(fetch(surface));
                            self.have = Some((surface, line));
                        }
                        offset >> 2 & 3
                    }
                    Some(at) => {
                        let surface = self.view(View {
                            buffer,
                            four: false,
                        })?;
                        let spare = self.take()?;
                        let at = self.from(at)?;
                        let at = self.whole(at, spare);
                        // Words from the start; in two parts, so that no
                        // place far outside comes round to one inside.
                        self.put(SHR, 0, BITS, PLACE, at, From::Bits(2));
                        let (first, more) = (From::Whole(PLACE, PLAIN), From::Bits(offset >> 2));
                        self.put(ADD, 0, BITS, PLACE, first, more);
                        self.give([spare]);
                        self.message(fetch(surface));
                        self.have = None;
                        0
                    }
                };
                self.release(n, op);
                self.free.append(&mut self.held);
                self.found(n, to, part)
            }
            Op::Get { to, base, len, at } => {
                if len > MOST_LIST {
                    return Err("a list this long");
                }
                let [index, spare] = self.some()?;
                let at = self.from(at)?;
                let at = self.whole(at, index);
                let to_at = self.aim(to)?;
                self.put(MOV, 0, BITS, spare, From::Bits(0), From::Nothing);
                let [asked] = self.some()?;
                for i in 0..len {
                    let from = self.from(base + i)?;
                    self.ask(EQUAL, BITS, asked, at, From::Bits(i));
                    self.if_so(spare, from);
                }
                let found = From::Whole(spare, PLAIN);
                self.put(MOV, 0, BITS, to_at, found, From::Nothing);
                self.landed(to)?;
                self.give([index, spare, asked]);
                self.release(n, op);
                self.written(n, to);
                Ok(())
            }
            Op::Put {
                from,
                base,
                len,
                at,
            } => {
                if len > MOST_LIST {
                    return Err("a list this long");
                }
                let [.., here, _] = self.ways.ok_or("a list in one way")?;
                let [index, spare] = self.some()?;
                let (from, at) = (self.from(from)?, self.from(at)?);
                // No place at all for the pixels that are not here.
                self.put(NOT, 0, BITS, index, From::Whole(here, PLAIN), From::Nothing);
                self.put(OR, 0, BITS, index, From::Whole(index, PLAIN), at);
                for i in 0..len {
                    let to = self.home(base + i)?;
                    let at = From::Whole(index, PLAIN);
                    self.ask(EQUAL, BITS, spare, at, From::Bits(i));
                    self.if_so(to, from);
                }
                self.give([index, spare]);
                self.release(n, op);
                self.free.append(&mut self.held);
                Ok(())
            }
            Op::One(o, to, a) => {
                let a = self.from(a)?;
                let spare = self.take()?;
                self.release(n, op);
                let at = self.aim(to)?;
                self.one(o, at, a, spare)?;
                self.finish(n, to, spare)
            }
            Op::Two(o, to, a, b) => {
                let (a, b) = (self.from(a)?, self.from(b)?);
                let spare = self.take()?;
                self.release(n, op);
                let at = self.aim(to)?;
                self.two(o, at, a, b, spare)?;
                self.finish(n, to, spare)
            }
            Op::Select(to, c, a, b) => {
                let [c, a, b] = [self.from(c)?, self.from(a)?, self.from(b)?];
                let spare = self.take()?;
                self.release(n, op);
                let at = self.aim(to)?;
                let c = self.whole(c, spare);
                self.ask(NOT_EQUAL, BITS, spare, c, From::Bits(0));
                // The value in the instruction comes second.
                match (a, b) {
                    (From::Bits(_), From::Whole(..)) => self.choose(UNSET, at, b, a),
                    _ => {
                        let a = self.whole(a, spare);
                        self.choose(SET, at, a, b);
                    }
                }
                self.finish(n, to, spare)
            }
        }
    }
    fn finish(&mut self, n: usize, to: Reg, spare: u8) -> Done {
        self.landed(to)?;
        self.free.push(spare);
        self.written(n, to);
        Ok(())
    }
    fn message(&mut self, mut words: [u32; 4]) {
        words[0] |= self.bare();
        self.words.extend(words);
    }
    /// Number `part` of what came back is the program's `r`, if anybody
    /// wants it.
    fn found(&mut self, n: usize, r: Reg, part: u32) -> Done {
        if self.last[r as usize] > n {
            let at = self.aim(r)?;
            let found = From::Whole(FOUND + part as u8, PLAIN);
            self.put(MOV, 0, BITS, at, found, From::Nothing);
            self.landed(r)?;
        }
        Ok(())
    }
    /// The surface of a view of a buffer.
    fn view(&mut self, v: View) -> Done<u32> {
        let first = 1 + self.textures;
        let n = match self.views.iter().position(|o| *o == v) {
            Some(n) => n,
            None => {
                self.views.push(v);
                self.views.len() - 1
            }
        };
        let surface = first + n as u32;
        (surface < MOST_SURFACES)
            .then_some(surface)
            .ok_or("this many buffers")
    }

    fn one(&mut self, o: One, to: u8, a: From, spare: u8) -> Done {
        if o == One::Copy {
            self.put(MOV, 0, BITS, to, a, From::Nothing);
            return Ok(());
        }
        let From::Whole(r, _) = self.whole(a, spare) else {
            return Err("a step for later");
        };
        match o {
            // As old as the compiler.
            One::Neg | One::Abs | One::Sqrt | One::Floor | One::Ceil | One::Not => {}
            One::ToInt | One::ToUint | One::FromInt | One::FromUint => self.whole = true,
            One::INeg | One::IAbs | One::ISign => self.whole = true,
            One::Across | One::Down => {
                let next = if o == One::Across { 1 } else { 2 };
                let (next, first) = (From::Square(r, next, PLAIN), From::Square(r, 0, NEG));
                self.put(ADD, 0, FLOAT, to, next, first);
                return Ok(());
            }
            _ => self.functions = true,
        }
        let mut put = |op, ask, kind, to, r, sign| {
            self.put(op, ask, kind, to, From::Whole(r, sign), From::Nothing);
        };
        match o {
            One::Copy => {}
            One::Neg => put(MOV, 0, FLOAT, to, r, NEG),
            One::Abs => put(MOV, 0, FLOAT, to, r, ABS),
            One::Sqrt => put(MATH, SQRT, FLOAT, to, r, PLAIN),
            One::Sin => put(MATH, SIN, FLOAT, to, r, PLAIN),
            One::Cos => put(MATH, COS, FLOAT, to, r, PLAIN),
            One::Exp2 => put(MATH, EXP, FLOAT, to, r, PLAIN),
            One::Log2 => put(MATH, LOG, FLOAT, to, r, PLAIN),
            One::Floor => put(RNDD, 0, FLOAT, to, r, PLAIN),
            One::Ceil => {
                put(RNDD, 0, FLOAT, to, r, NEG);
                put(MOV, 0, FLOAT, to, to, NEG);
            }
            One::Not => put(NOT, 0, BITS, to, r, PLAIN),
            One::INeg => put(MOV, 0, WHOLE, to, r, NEG),
            One::IAbs => put(MOV, 0, WHOLE, to, r, ABS),
            _ => return self.made_of_several(o, to, r),
        }
        Ok(())
    }

    /// Functions without an instruction of their own, or with one the
    /// manual leaves doubts about: the same steps as in sefar-3d's `lanes`.
    fn made_of_several(&mut self, o: One, to: u8, r: u8) -> Done {
        let x = From::Whole(r, PLAIN);
        let size = From::Whole(r, ABS);
        let [s, t] = self.some()?;
        let (s_now, t_now) = (From::Whole(s, PLAIN), From::Whole(t, PLAIN));
        let bits = From::Bits;
        let one = 1f32.to_bits();
        match o {
            // Down from its size, then its sign again.
            One::Trunc => {
                self.put(AND, 0, BITS, s, x, bits(SIGN));
                self.put(MOV, 0, FLOAT, t, size, From::Nothing);
                self.put(RNDD, 0, FLOAT, t, t_now, From::Nothing);
                self.put(OR, 0, BITS, to, t_now, s_now);
            }
            // Where a number of this size has no bits left for fractions;
            // larger ones have none anyway.
            One::Round => {
                let magic = 8388608f32;
                self.put(ADD, 0, FLOAT, t, size, bits(magic.to_bits()));
                self.put(ADD, 0, FLOAT, t, t_now, bits((-magic).to_bits()));
                self.put(AND, 0, BITS, s, x, bits(SIGN));
                self.put(OR, 0, BITS, t, t_now, s_now);
                self.ask(LESS, FLOAT, s, size, bits(magic.to_bits()));
                self.choose(SET, to, t_now, x);
            }
            One::Sign => {
                self.put(AND, 0, BITS, s, x, bits(SIGN));
                self.put(OR, 0, BITS, s, s_now, bits(one));
                self.ask(GREATER, FLOAT, t, size, bits(0));
                self.put(AND, 0, BITS, to, s_now, t_now);
            }
            One::IsNan | One::IsInf => {
                let ask = if o == One::IsNan { GREATER } else { EQUAL };
                self.put(AND, 0, BITS, s, x, bits(!SIGN));
                self.ask(ask, BITS, to, s_now, bits(0x7f80_0000));
            }
            One::ToInt => self.turn(WHOLE, to, FLOAT, x),
            One::ToUint => self.turn(BITS, to, FLOAT, x),
            One::FromInt => self.turn(FLOAT, to, WHOLE, x),
            One::FromUint => self.turn(FLOAT, to, BITS, x),
            // Yes is -1.
            One::ISign => {
                self.ask(LESS, WHOLE, s, x, bits(0));
                self.ask(GREATER, WHOLE, t, x, bits(0));
                self.put(ADD, 0, WHOLE, to, s_now, From::Whole(t, NEG));
            }
            _ => return Err("a function the compiler does not know yet"),
        }
        self.give([s, t]);
        Ok(())
    }

    fn two(&mut self, o: Two, to: u8, a: From, b: From, spare: u8) -> Done {
        // The operation, its question, and the question the other way round.
        let (op, ask, turned, kind) = match o {
            Two::Add | Two::Sub => (ADD, 0, 0, FLOAT),
            Two::Mul => (MUL, 0, 0, FLOAT),
            Two::Min => (SEL, LESS, LESS, FLOAT),
            Two::Max => (SEL, GREATER_EQUAL, GREATER_EQUAL, FLOAT),
            Two::Eq => (CMP, EQUAL, EQUAL, FLOAT),
            Two::Lt => (CMP, LESS, GREATER, FLOAT),
            Two::Le => (CMP, LESS_EQUAL, GREATER_EQUAL, FLOAT),
            Two::And => (AND, 0, 0, BITS),
            Two::Or => (OR, 0, 0, BITS),
            Two::Xor => (XOR, 0, 0, BITS),
            Two::IAdd | Two::ISub => (ADD, 0, 0, WHOLE),
            Two::IEq => (CMP, EQUAL, EQUAL, WHOLE),
            Two::SLt => (CMP, LESS, GREATER, WHOLE),
            Two::SLe => (CMP, LESS_EQUAL, GREATER_EQUAL, WHOLE),
            Two::ULt => (CMP, LESS, GREATER, BITS),
            Two::ULe => (CMP, LESS_EQUAL, GREATER_EQUAL, BITS),
            Two::Div => {
                let a = self.whole(a, spare);
                let other = self.take()?;
                let b = self.whole(b, other);
                self.put(MATH, DIVIDE, FLOAT, to, a, b);
                self.free.push(other);
                return Ok(());
            }
            _ => {
                match o {
                    Two::Atan2 => self.functions = true,
                    _ => self.whole = true,
                }
                return self.whole_numbers(o, to, a, b, spare);
            }
        };
        self.whole |= matches!(kind, WHOLE) || matches!(o, Two::ULt | Two::ULe);
        let b = match b {
            From::Bits(v) if o == Two::Sub => From::Bits(v ^ SIGN),
            From::Bits(v) if o == Two::ISub => From::Bits(v.wrapping_neg()),
            From::Whole(r, _) if matches!(o, Two::Sub | Two::ISub) => From::Whole(r, NEG),
            b => b,
        };
        // The value in the instruction comes second.
        let (ask, a, b) = match (a, b) {
            (From::Bits(_), From::Whole(..)) => (turned, b, a),
            _ => (ask, self.whole(a, spare), b),
        };
        if op == CMP {
            self.ask(ask, kind, to, a, b);
        } else {
            self.put(op, ask, kind, to, a, b);
        }
        Ok(())
    }

    fn whole_numbers(&mut self, o: Two, to: u8, a: From, b: From, spare: u8) -> Done {
        let now = |r: u8| From::Whole(r, PLAIN);
        let bits = From::Bits;
        let shift = match o {
            Two::Shl => Some((SHL, BITS)),
            Two::Shr => Some((SHR, BITS)),
            Two::Sar => Some((ASR, WHOLE)),
            _ => None,
        };
        if let Some((op, kind)) = shift {
            let a = self.whole(a, spare);
            let [n] = self.some()?;
            // Only the low five bits count.
            let b = match b {
                From::Bits(v) => bits(v & 31),
                b => {
                    self.put(AND, 0, BITS, n, b, bits(31));
                    now(n)
                }
            };
            self.put(op, 0, kind, to, a, b);
            self.give([n]);
            return Ok(());
        }
        let [s, t, u] = self.some()?;
        match o {
            Two::Atan2 => {
                let [y, x] = [self.whole(a, spare), self.whole(b, u)];
                self.angle(to, y, x)?;
            }
            // Only 16 bits of the second side are taken at a time.
            Two::IMul => {
                let (a, b) = match (a, b) {
                    (From::Bits(_), From::Whole(..)) => (b, a),
                    _ => (self.whole(a, spare), b),
                };
                let (low, high) = match b {
                    From::Bits(v) => (bits(v & 0xffff), bits(v >> 16)),
                    b => {
                        self.put(AND, 0, BITS, s, b, bits(0xffff));
                        self.put(SHR, 0, BITS, t, b, bits(16));
                        (now(s), now(t))
                    }
                };
                self.put(MUL, 0, BITS, u, a, high);
                self.put(SHL, 0, BITS, u, now(u), bits(16));
                self.put(MUL, 0, BITS, t, a, low);
                self.put(ADD, 0, BITS, to, now(t), now(u));
            }
            Two::UDiv | Two::UMod | Two::SDiv | Two::SRem | Two::SMod => {
                let kind = match o {
                    Two::UDiv | Two::UMod => BITS,
                    _ => WHOLE,
                };
                let ask = match o {
                    Two::UDiv | Two::SDiv => QUOTIENT,
                    _ => REMAINDER,
                };
                let zero = b == bits(0);
                let safe = matches!(b, From::Bits(_)) && !zero;
                let (a, b) = (self.whole(a, spare), self.whole(b, s));
                if safe && o != Two::SMod {
                    self.put(MATH, ask, kind, to, a, b);
                } else {
                    // By zero: zero, whatever the card thinks of it.
                    self.put(MATH, ask, kind, t, a, b);
                    self.ask(NOT_EQUAL, BITS, u, b, bits(0));
                    if o != Two::SMod {
                        self.put(AND, 0, BITS, to, now(t), now(u));
                    } else {
                        // With the sign of the second: once more that, if
                        // there is a rest and the signs differ.
                        self.put(AND, 0, BITS, t, now(t), now(u));
                        let [v] = self.some()?;
                        self.put(XOR, 0, BITS, u, now(t), b);
                        self.ask(LESS, WHOLE, u, now(u), bits(0));
                        self.put(AND, 0, BITS, u, now(u), b);
                        self.ask(NOT_EQUAL, BITS, v, now(t), bits(0));
                        self.put(AND, 0, BITS, u, now(u), now(v));
                        self.put(ADD, 0, WHOLE, to, now(t), now(u));
                        self.give([v]);
                    }
                }
            }
            _ => return Err("an operation the compiler does not know yet"),
        }
        self.give([s, t, u]);
        Ok(())
    }

    /// The angle whose tangent is y / x, in all four quarters, step for
    /// step as `lanes::atan2` has it: the card has no function for it.
    fn angle(&mut self, to: u8, y: From, x: From) -> Done {
        use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let (From::Whole(y, _), From::Whole(x, _)) = (y, x) else {
            return Err("a step for later");
        };
        let now = |r: u8| From::Whole(r, PLAIN);
        let less = |r: u8| From::Whole(r, NEG);
        let float = |v: f32| From::Bits(v.to_bits());
        let [ay, ax, t, far, s, r] = self.some()?;
        self.put(MOV, 0, FLOAT, ay, From::Whole(y, ABS), From::Nothing);
        self.put(MOV, 0, FLOAT, ax, From::Whole(x, ABS), From::Nothing);
        // The smaller through the larger; nothing through nothing is 0.
        self.put(SEL, LESS, FLOAT, s, now(ay), now(ax));
        self.put(SEL, GREATER_EQUAL, FLOAT, r, now(ay), now(ax));
        self.put(MATH, DIVIDE, FLOAT, t, now(s), now(r));
        self.ask(NOT_EQUAL, FLOAT, s, now(r), From::Bits(0));
        self.put(AND, 0, BITS, t, now(t), now(s));
        // Around an eighth of a turn, from there.
        self.put(ADD, 0, FLOAT, s, now(t), float(-1.0));
        self.put(ADD, 0, FLOAT, r, now(t), float(1.0));
        self.put(MATH, DIVIDE, FLOAT, s, now(s), now(r));
        self.ask(GREATER, FLOAT, far, now(t), float(0.414_213_57));
        self.choose(SET, t, now(s), now(t));
        self.put(MUL, 0, FLOAT, s, now(t), now(t));
        self.put(MOV, 0, FLOAT, r, float(1.0 / 13.0), From::Nothing);
        for c in [
            -1.0 / 11.0,
            1.0 / 9.0,
            -1.0 / 7.0,
            1.0 / 5.0,
            -1.0 / 3.0,
            1.0,
        ] {
            self.put(MUL, 0, FLOAT, r, now(r), now(s));
            self.put(ADD, 0, FLOAT, r, now(r), float(c));
        }
        self.put(MUL, 0, FLOAT, r, now(r), now(t));
        self.put(AND, 0, BITS, far, now(far), float(FRAC_PI_4));
        self.put(ADD, 0, FLOAT, r, now(r), now(far));
        // Steep: from a quarter turn back; to the left: from a half.
        self.put(ADD, 0, FLOAT, s, less(r), float(FRAC_PI_2));
        self.ask(LESS, FLOAT, t, now(ax), now(ay));
        self.choose(SET, r, now(s), now(r));
        self.put(ADD, 0, FLOAT, s, less(r), float(PI));
        self.ask(LESS, WHOLE, t, now(x), From::Bits(0));
        self.choose(SET, r, now(s), now(r));
        self.put(AND, 0, BITS, s, now(y), From::Bits(SIGN));
        self.put(OR, 0, BITS, to, now(r), now(s));
        self.give([ay, ax, t, far, s, r]);
        Ok(())
    }
}

#[cfg(test)]
#[path = "gen7_eu_tests.rs"]
pub mod tests;
