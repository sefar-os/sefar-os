// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reads a SPIR-V program (Khronos SPIR-V specification, version 1) and
//! turns it into plain steps on 32-bit registers: vectors and matrices
//! become their numbers, functions are put in place of their calls, and
//! variables become registers. What the steps cannot say is refused here,
//! before anything runs.
use crate::texture::MOST_TEXTURES;
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};

pub type Reg = u32;
type Done<T = ()> = Result<T, &'static str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Fragment,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum One {
    Copy,
    Neg,
    Abs,
    Sign,
    Sqrt,
    Floor,
    Ceil,
    Trunc,
    Round,
    Sin,
    Cos,
    Exp2,
    Log2,
    IsNan,
    IsInf,
    ToInt,
    ToUint,
    FromInt,
    FromUint,
    INeg,
    IAbs,
    ISign,
    Not,
    /// Of the two by two pixels a pixel is one of: the right one less the
    /// left one, above; the lower one less the upper one, on the left. The
    /// same for all four; pixels that wait elsewhere in the program give
    /// what they had last.
    Across,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Two {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    Atan2,
    Eq,
    Lt,
    Le,
    IAdd,
    ISub,
    IMul,
    UDiv,
    SDiv,
    UMod,
    SRem,
    SMod,
    Shl,
    Shr,
    Sar,
    And,
    Or,
    Xor,
    IEq,
    ULt,
    ULe,
    SLt,
    SLe,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    One(One, Reg, Reg),
    Two(Two, Reg, Reg, Reg),
    /// to, condition, if true, if false
    Select(Reg, Reg, Reg, Reg),
    /// `to` = register `base` + `at`, where that is one of `len`; else 0.
    Get {
        to: Reg,
        base: Reg,
        len: u32,
        at: Reg,
    },
    Put {
        from: Reg,
        base: Reg,
        len: u32,
        at: Reg,
    },
    /// 4 bytes of uniform buffer `buffer`; 0 past its end.
    Read {
        to: Reg,
        buffer: u32,
        offset: u32,
        at: Option<Reg>,
    },
    /// Four numbers from `to` on: the program's texture number `texture` at
    /// a place, 0 to 1 over the picture.
    Sample {
        to: Reg,
        texture: u32,
        at: [Reg; 2],
        /// For a cube: `at` and this are a direction whose largest number
        /// is 1 or -1.
        deep: Option<Reg>,
        /// How small the picture is there, as a power of two; none: as
        /// large as it is.
        level: Option<Reg>,
    },
    /// How wide (0) or high (1) a texture is, as an `f32`.
    Size {
        to: Reg,
        texture: u32,
        axis: u32,
    },
}

/// Every register an operation reads.
pub fn reads(op: &Op, mut f: impl FnMut(Reg)) {
    match *op {
        Op::One(_, _, a) => f(a),
        Op::Two(_, _, a, b) => [a, b].into_iter().for_each(f),
        Op::Select(_, c, a, b) => [c, a, b].into_iter().for_each(f),
        Op::Sample {
            at, deep, level, ..
        } => at.into_iter().chain(deep).chain(level).for_each(f),
        Op::Size { .. } => {}
        Op::Read { at, .. } => at.into_iter().for_each(f),
        Op::Get { base, len, at, .. } => (base..base + len).chain([at]).for_each(f),
        // What is not hit stays as it was.
        Op::Put {
            from,
            base,
            len,
            at,
        } => {
            f(from);
            f(at);
            (base..base + len).for_each(f);
        }
    }
}
/// The registers it writes: the first, and how many.
pub fn writes(op: &Op) -> (Reg, u32) {
    match *op {
        Op::One(_, to, _) | Op::Two(_, to, ..) | Op::Select(to, ..) => (to, 1),
        Op::Sample { to, .. } => (to, 4),
        Op::Read { to, .. } | Op::Get { to, .. } | Op::Size { to, .. } => (to, 1),
        Op::Put { base, len, .. } => (base, len),
    }
}
pub fn edges(end: &End) -> impl Iterator<Item = &Edge> {
    let (a, b) = match end {
        End::Jump(e) => (Some(e), None),
        End::If(_, a, b) => (Some(a), Some(b)),
        _ => (None, None),
    };
    a.into_iter().chain(b)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    pub to: usize,
    /// All read before any is written.
    pub moves: Vec<(Reg, Reg)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Jump(Edge),
    If(Reg, Edge, Edge),
    Done,
    Kill,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub ops: Vec<Op>,
    pub end: End,
}

/// A number that comes in or goes out: which of a location's four, and
/// where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Port {
    pub location: u32,
    pub component: u32,
    pub reg: Reg,
    /// Not blended between the corners.
    pub flat: bool,
}

/// What the pipeline itself provides or takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Position,
    VertexIndex,
    InstanceIndex,
    FragCoord,
    FrontFacing,
    FragDepth,
    /// How wide a point is, in pixels.
    PointSize,
    /// Where in its point a pixel is, from 0 to 1, from the left and from
    /// above. Nothing certain in lines and triangles.
    PointCoord,
    /// Read as 0 and written for nothing.
    Unused,
}

/// Where a uniform buffer is bound: `set << 16 | binding`, or [`PUSH`].
pub const PUSH: u32 = u32::MAX;

/// A program ready to run.
#[derive(Clone, Debug)]
pub struct Program {
    pub stage: Stage,
    pub blocks: Vec<Block>,
    pub registers: u32,
    /// Set once, never written by a step.
    pub constants: Vec<(Reg, u32)>,
    /// Set before every run.
    pub initial: Vec<(Reg, u32)>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub special_in: Vec<(Special, Reg)>,
    pub special_out: Vec<(Special, Reg)>,
    /// The bindings `Op::Read` counts.
    pub buffers: Vec<u32>,
    /// The bindings `Op::Sample` counts.
    pub textures: Vec<u32>,
    /// Which of those are cubes, bit by bit.
    pub cubes: u32,
    pub kills: bool,
}

/// Most registers, steps and blocks of one program, calls put in place.
const MOST_REGISTERS: u32 = 1 << 16;
const MOST_STEPS: usize = 1 << 17;
const MOST_CALLS: u32 = 32;

// Storage classes.
const UNIFORM_CONSTANT: u32 = 0;
const INPUT: u32 = 1;
const UNIFORM: u32 = 2;
const OUTPUT: u32 = 3;
const PRIVATE: u32 = 6;
const FUNCTION: u32 = 7;
const PUSH_CONSTANT: u32 = 9;

// Decorations.
const BUFFER_BLOCK: u32 = 3;
const ROW_MAJOR: u32 = 4;
const ARRAY_STRIDE: u32 = 6;
const MATRIX_STRIDE: u32 = 7;
const BUILT_IN: u32 = 11;
const FLAT: u32 = 14;
const LOCATION: u32 = 30;
const COMPONENT: u32 = 31;
const BINDING: u32 = 33;
const SET: u32 = 34;
const OFFSET: u32 = 35;

#[derive(Clone, Debug)]
enum Type {
    Void,
    Bool,
    Int,
    Float,
    Vector(u32, u32),
    Matrix(u32, u32),
    Array(u32, u32),
    Struct(Vec<u32>),
    Pointer(u32, u32),
    /// A plain picture of two directions, or a cube, and one with its
    /// sampler.
    Image(bool),
    Texture(bool),
    Other,
}

/// A place in registers or in a uniform buffer.
#[derive(Clone, Debug)]
struct Pointer {
    ty: u32,
    place: Place,
    /// Added to it: registers, or bytes.
    at: Option<Reg>,
}
#[derive(Clone, Debug)]
enum Place {
    Registers {
        base: Reg,
        len: u32,
        first: u32,
    },
    Buffer {
        index: u32,
        offset: u32,
        /// Bytes from one number of a vector to the next.
        step: u32,
        /// Of the matrix this is or holds.
        stride: u32,
        rows: bool,
    },
}

#[derive(Clone, Debug)]
enum Value {
    Numbers(Vec<Reg>),
    Pointer(Pointer),
    /// Which of the program's textures: it, or a pointer to it.
    Texture(u32),
}

/// Which level of a texture is wanted: what the pixels beside this one
/// say, and so much more; this one; or what these steps right and down say.
enum Level {
    Own(Option<Reg>),
    Given(Reg),
    Slopes(Vec<Reg>, Vec<Reg>),
}

struct Function<'a> {
    parameters: Vec<u32>,
    result: u32,
    body: Vec<(u32, &'a [u32])>,
}

/// A jump whose target and moves are filled in at the end.
struct Pending {
    block: usize,
    /// 0: the first or only one.
    side: usize,
    from: u32,
    to: u32,
}

struct Reader<'a> {
    /// Each with how deep it is made of others.
    types: BTreeMap<u32, (Type, u32)>,
    /// (id, member or MAX, decoration) and its first word.
    marks: BTreeMap<(u32, u32, u32), u32>,
    globals: BTreeMap<u32, Value>,
    known: BTreeMap<u32, u32>,
    functions: BTreeMap<u32, Function<'a>>,
    glsl: u32,
    k: BTreeMap<u32, Reg>,
    p: Program,
    ops: Vec<Op>,
    steps: usize,
}

const WHOLE: u32 = u32::MAX;

impl Program {
    /// Read `words`, whose entry point is `main` or the only one of its
    /// stage.
    pub fn new(words: &[u32], stage: Stage) -> Done<Self> {
        if words.len() < 5 || words[0] != 0x0723_0203 {
            return Err("not SPIR-V");
        }
        let mut code = Vec::new();
        let mut rest = &words[5..];
        while let Some(&first) = rest.first() {
            let len = (first >> 16) as usize;
            let i = rest.get(1..len).ok_or("cut short")?;
            if i.len() < fewest(first & 0xffff) {
                return Err("cut short");
            }
            code.push((first & 0xffff, i));
            rest = &rest[len..];
        }
        let mut r = Reader {
            types: BTreeMap::new(),
            marks: BTreeMap::new(),
            globals: BTreeMap::new(),
            known: BTreeMap::new(),
            functions: BTreeMap::new(),
            glsl: 0,
            k: BTreeMap::new(),
            p: Program {
                stage,
                blocks: Vec::new(),
                registers: 0,
                constants: Vec::new(),
                initial: Vec::new(),
                inputs: Vec::new(),
                outputs: Vec::new(),
                special_in: Vec::new(),
                special_out: Vec::new(),
                buffers: Vec::new(),
                textures: Vec::new(),
                cubes: 0,
                kills: false,
            },
            ops: Vec::new(),
            steps: 0,
        };
        let (main, used) = r.module(&code)?;
        r.interface(&code, &used)?;
        r.call(main, &[], None, 0)?;
        r.p.blocks.push(Block {
            ops: Vec::new(),
            end: End::Done,
        });
        Ok(r.p)
    }

    /// Whether pixels ask their neighbours for numbers: then those of a
    /// square of two by two all have to run, also outside the triangle.
    pub fn asks_neighbours(&self) -> bool {
        let mut ops = self.blocks.iter().flat_map(|b| &b.ops);
        ops.any(|op| matches!(op, Op::One(One::Across | One::Down, ..)))
    }

    /// Which of its textures, bit by bit, are looked at in another way where
    /// they are small.
    pub fn small_ones(&self, given: &[(u32, crate::Texture)]) -> u32 {
        let small = |b: &u32| given.iter().any(|t| t.0 == *b && t.1.has_levels());
        let all = self.textures.iter().enumerate();
        all.fold(0, |bits, (n, b)| bits | u32::from(small(b)) << n)
    }

    /// The program with what it finds in its textures in another order: for
    /// red, green, blue and opacity of each which of them it is, or 4 for
    /// 0 and 5 for 1.
    pub fn swizzled(&self, all: &[[u8; 4]]) -> Self {
        const PLAIN: [u8; 4] = [0, 1, 2, 3];
        let mut p = self.clone();
        if all.iter().all(|s| *s == PLAIN) {
            return p;
        }
        let first = p.registers;
        p.registers += 6;
        let (zero, one) = (first + 4, first + 5);
        p.constants.extend([(zero, 0), (one, 1f32.to_bits())]);
        for b in &mut p.blocks {
            let mut ops = Vec::with_capacity(b.ops.len());
            for op in b.ops.drain(..) {
                let found = match op {
                    Op::Sample { to, texture, .. } => all.get(texture as usize).map(|s| (to, *s)),
                    _ => None,
                };
                ops.push(op);
                let Some((to, order)) = found.filter(|f| f.1 != PLAIN) else {
                    continue;
                };
                ops.extend((0..4).map(|n| Op::One(One::Copy, first + n, to + n)));
                ops.extend((0..4).map(|n| {
                    let from = match order[n as usize] {
                        4 => zero,
                        5 => one,
                        n => first + u32::from(n),
                    };
                    Op::One(One::Copy, to + n, from)
                }));
            }
            b.ops = ops;
        }
        p
    }

    /// The same program for textures of which only those in `levels` (bit
    /// by bit) have any, or another look where they are small. Nothing is
    /// worked out for the others that makes no difference.
    pub fn with_levels(&self, levels: u32) -> Self {
        let mut p = self.clone();
        for op in p.blocks.iter_mut().flat_map(|b| &mut b.ops) {
            if let Op::Sample { texture, level, .. } = op
                && levels >> *texture & 1 == 0
            {
                *level = None;
            }
        }
        p.drop_unused();
        p
    }

    /// Steps whose numbers nobody wants, in the end, are left away.
    fn drop_unused(&mut self) {
        let mut wanted = vec![false; self.registers as usize];
        for r in self.outputs.iter().map(|o| o.reg) {
            wanted[r as usize] = true;
        }
        for &(s, r) in self.special_out.iter().filter(|s| s.0 != Special::Unused) {
            let many = if s == Special::Position { 4 } else { 1 };
            (r..r + many).for_each(|r| wanted[r as usize] = true);
        }
        for b in &self.blocks {
            if let End::If(c, ..) = b.end {
                wanted[c as usize] = true;
            }
        }
        let is = |wanted: &[bool], op: &Op| {
            let (to, n) = writes(op);
            (to..to + n).any(|r| wanted[r as usize])
        };
        loop {
            let mut more = false;
            let mut want = |wanted: &mut [bool], r: Reg| {
                more |= !core::mem::replace(&mut wanted[r as usize], true);
            };
            for b in &self.blocks {
                for op in &b.ops {
                    if is(&wanted, op) {
                        reads(op, |r| want(&mut wanted, r));
                    }
                }
                for m in edges(&b.end).flat_map(|e| &e.moves) {
                    if wanted[m.0 as usize] {
                        want(&mut wanted, m.1);
                    }
                }
            }
            if !more {
                break;
            }
        }
        for b in &mut self.blocks {
            b.ops.retain(|op| is(&wanted, op));
            let keep = |e: &mut Edge| e.moves.retain(|m| wanted[m.0 as usize]);
            match &mut b.end {
                End::Jump(e) => keep(e),
                End::If(_, a, b) => {
                    keep(a);
                    keep(b);
                }
                _ => {}
            }
        }
        self.initial.retain(|i| wanted[i.0 as usize]);
    }
}

/// Words after the first that an instruction has at least, so that its
/// fields can be read without asking each time.
fn fewest(op: u32) -> usize {
    match op {
        15 => 3,
        12 => 4,
        11 | 22 | 30 | 41 | 42 | 46 | 48 | 49 | 71 | 80 | 1 | 245 => 2,
        21 | 23 | 24 | 28 | 32 | 43 | 50 | 57 | 59 | 61 | 65 | 66 | 72 | 81 | 250 => 3,
        54 | 87 | 91 => 4,
        25 => 8,
        27 => 2,
        88 | 92 => 6,
        207..=209 | 213..=215 => 3,
        55 | 62 | 251 => 2,
        77..=79 | 82 | 169 => 4,
        83 | 84 | 109..=112 | 124 | 126 | 127 | 154..=157 | 168 | 200 | 400 => 3,
        128..=148 | 164..=167 | 170..=199 => 4,
        19 | 20 | 246..=249 | 254 => 1,
        _ if typed(op) => 2,
        _ => 0,
    }
}

/// The instructions that begin with their result's type and its id.
fn typed(op: u32) -> bool {
    matches!(op, 1 | 12 | 41..=46 | 48..=51 | 54 | 55 | 57 | 59 | 61 | 65 | 66 | 77..=84
        | 87 | 88 | 91 | 92 | 109..=148 | 154..=200 | 207..=215 | 245 | 400)
}

impl<'a> Reader<'a> {
    fn mark(&self, id: u32, member: u32, what: u32) -> Option<u32> {
        self.marks.get(&(id, member, what)).copied()
    }
    fn ty(&self, id: u32) -> Done<&Type> {
        self.types.get(&id).map(|t| &t.0).ok_or("an unknown type")
    }
    fn fresh(&mut self, n: u32) -> Done<Reg> {
        let first = self.p.registers;
        self.p.registers = first
            .checked_add(n)
            .filter(|&n| n <= MOST_REGISTERS)
            .ok_or("too many numbers in a program")?;
        Ok(first)
    }
    /// A register that holds `bits` for good.
    fn constant(&mut self, bits: u32) -> Done<Reg> {
        if let Some(&r) = self.k.get(&bits) {
            return Ok(r);
        }
        let r = self.fresh(1)?;
        self.k.insert(bits, r);
        self.p.constants.push((r, bits));
        Ok(r)
    }
    fn float(&mut self, v: f32) -> Done<Reg> {
        self.constant(v.to_bits())
    }

    /// How many numbers a type has.
    fn size(&self, id: u32) -> Done<u32> {
        let n = match self.ty(id)? {
            Type::Bool | Type::Int | Type::Float => 1,
            Type::Vector(_, n) => *n,
            Type::Matrix(of, n) | Type::Array(of, n) => self
                .size(*of)?
                .checked_mul(*n)
                .ok_or("too large a variable")?,
            Type::Struct(of) => {
                let mut sum = 0u32;
                for &m in of {
                    sum = sum.checked_add(self.size(m)?).ok_or("too large")?;
                }
                sum
            }
            _ => return Err("a variable of this type is not supported"),
        };
        if n == 0 || n > MOST_REGISTERS {
            return Err("an empty or too large variable");
        }
        Ok(n)
    }

    /// Everything outside functions, and where each function begins.
    fn module(&mut self, code: &[(u32, &'a [u32])]) -> Done<(u32, Vec<u32>)> {
        let mut entry = None;
        let mut inside: Option<(u32, Function<'a>)> = None;
        for &(op, i) in code {
            if let Some((id, mut f)) = inside.take() {
                match op {
                    55 => f.parameters.push(i[1]),
                    56 => {
                        self.functions.insert(id, f);
                        continue;
                    }
                    _ => f.body.push((op, i)),
                }
                if typed(op) {
                    self.marks.insert((i[1], WHOLE, MADE_AS), i[0]);
                }
                inside = Some((id, f));
                continue;
            }
            if typed(op) {
                self.marks.insert((i[1], WHOLE, MADE_AS), i[0]);
            }
            match op {
                11 => {
                    if i[1..] == *name("GLSL.std.450") {
                        self.glsl = i[0];
                    }
                }
                15 => {
                    let model = match self.p.stage {
                        Stage::Vertex => 0,
                        Stage::Fragment => 4,
                    };
                    if i[0] == model {
                        let end = i[2..]
                            .iter()
                            .position(|w| w.to_le_bytes().contains(&0))
                            .ok_or("cut short")?;
                        entry = entry.or(Some((i[1], i[3 + end..].to_vec())));
                    }
                }
                71 => {
                    self.marks
                        .insert((i[0], WHOLE, i[1]), i.get(2).copied().unwrap_or(1));
                }
                72 => {
                    self.marks
                        .insert((i[0], i[1], i[2]), i.get(3).copied().unwrap_or(1));
                }
                19 => self.new_type(i[0], Type::Void)?,
                20 => self.new_type(i[0], Type::Bool)?,
                21 if i[1] == 32 => self.new_type(i[0], Type::Int)?,
                22 if i[1] == 32 => self.new_type(i[0], Type::Float)?,
                21 | 22 => return Err("only 32-bit numbers"),
                23 => {
                    if !(2..=4).contains(&i[2]) || self.size(i[1])? != 1 {
                        return Err("a vector of this size");
                    }
                    self.new_type(i[0], Type::Vector(i[1], i[2]))?;
                }
                24 => {
                    if !(2..=4).contains(&i[2]) || !matches!(self.ty(i[1])?, Type::Vector(..)) {
                        return Err("a matrix of this size");
                    }
                    self.new_type(i[0], Type::Matrix(i[1], i[2]))?;
                }
                28 => {
                    let n = *self.known.get(&i[2]).ok_or("an array of unknown length")?;
                    self.new_type(i[0], Type::Array(i[1], n))?;
                }
                30 => self.new_type(i[0], Type::Struct(i[1..].to_vec()))?,
                32 => self.new_type(i[0], Type::Pointer(i[1], i[2]))?,
                // Two directions or a cube; no depths, no array, one sample
                // a texel, and to be looked up with a sampler.
                25 if matches!(self.ty(i[1])?, Type::Float)
                    && matches!(i[2], 1 | 3)
                    && i[3] != 1
                    && i[4..7] == [0, 0, 1] =>
                {
                    self.new_type(i[0], Type::Image(i[2] == 3))?;
                }
                27 if matches!(self.ty(i[1])?, Type::Image(_)) => {
                    let &Type::Image(cube) = self.ty(i[1])? else {
                        return Err("a texture of this kind");
                    };
                    self.new_type(i[0], Type::Texture(cube))?;
                }
                25..=27 | 29 | 31 | 33 | 39 => self.new_type(i[0], Type::Other)?,
                41 | 48 => self.new_constant(i[1], u32::MAX)?,
                42 | 49 => self.new_constant(i[1], 0)?,
                43 | 50 => self.new_constant(i[1], i[2])?,
                44 | 51 => {
                    let mut all = Vec::new();
                    for v in &i[2..] {
                        all.extend(self.numbers(&BTreeMap::new(), *v)?);
                    }
                    self.globals.insert(i[1], Value::Numbers(all));
                }
                46 | 1 => {
                    let n = self.size(i[0])? as usize;
                    let zero = self.constant(0)?;
                    self.globals.insert(i[1], Value::Numbers(vec![zero; n]));
                }
                52 => return Err("a computed specialization constant"),
                59 => self.variable(i)?,
                54 => {
                    inside = Some((
                        i[1],
                        Function {
                            parameters: Vec::new(),
                            result: i[0],
                            body: Vec::new(),
                        },
                    ));
                }
                _ => {}
            }
        }
        entry.ok_or("no entry point for this stage")
    }
    /// A type is made of earlier ones only, so that none holds itself.
    fn new_type(&mut self, id: u32, t: Type) -> Done {
        let of: &[u32] = match &t {
            Type::Vector(of, _) | Type::Matrix(of, _) | Type::Array(of, _) => &[*of],
            Type::Struct(of) => of,
            _ => &[],
        };
        let mut depth = 0;
        for of in of {
            depth = depth.max(self.types.get(of).ok_or("an unknown type")?.1 + 1);
        }
        if depth > 32 || self.types.insert(id, (t, depth)).is_some() {
            return Err("a type made twice, or too deep");
        }
        Ok(())
    }
    fn new_constant(&mut self, id: u32, bits: u32) -> Done {
        let r = self.constant(bits)?;
        self.known.insert(id, bits);
        self.globals.insert(id, Value::Numbers(vec![r]));
        Ok(())
    }

    fn binding(&self, id: u32) -> u32 {
        let set = self.mark(id, WHOLE, SET).unwrap_or(0);
        set << 16 | self.mark(id, WHOLE, BINDING).unwrap_or(0) & 0xffff
    }

    /// A variable outside functions.
    fn variable(&mut self, i: &[u32]) -> Done {
        let &Type::Pointer(class, ty) = self.ty(i[0])? else {
            return Err("a variable without a pointer");
        };
        let id = i[1];
        let place = match class {
            INPUT | OUTPUT | PRIVATE => {
                let len = self.size(ty)?;
                let base = self.fresh(len)?;
                let start = match i.get(3) {
                    Some(&v) => self.numbers(&BTreeMap::new(), v)?,
                    None => Vec::new(),
                };
                // Inputs are set from outside.
                for n in 0..if class == INPUT { 0 } else { len } {
                    let from = start.get(n as usize);
                    let bits = from.and_then(|r| self.p.constants.iter().find(|c| c.0 == *r));
                    let bits = bits.map_or(0, |c| c.1);
                    self.p.initial.push((base + n, bits));
                }
                Place::Registers {
                    base,
                    len,
                    first: 0,
                }
            }
            UNIFORM | PUSH_CONSTANT => {
                if self.mark(ty, WHOLE, BUFFER_BLOCK).is_some()
                    || !matches!(self.ty(ty)?, Type::Struct(_))
                {
                    return Err("only plain uniform blocks");
                }
                let binding = if class == PUSH_CONSTANT {
                    PUSH
                } else {
                    self.binding(id)
                };
                let known = self.p.buffers.iter().position(|&b| b == binding);
                let index = known.unwrap_or_else(|| {
                    self.p.buffers.push(binding);
                    self.p.buffers.len() - 1
                });
                Place::Buffer {
                    index: index as u32,
                    offset: 0,
                    step: 4,
                    stride: 0,
                    rows: false,
                }
            }
            UNIFORM_CONSTANT => {
                let &Type::Texture(cube) = self.ty(ty)? else {
                    return Err("a texture of this kind");
                };
                let binding = self.binding(id);
                let known = self.p.textures.iter().position(|&b| b == binding);
                let index = known.unwrap_or(self.p.textures.len());
                if index == MOST_TEXTURES {
                    return Err("too many textures");
                }
                if known.is_none() {
                    self.p.textures.push(binding);
                    self.p.cubes |= u32::from(cube) << index;
                } else if self.p.cubes >> index & 1 != u32::from(cube) {
                    return Err("two textures at one place");
                }
                self.globals.insert(id, Value::Texture(index as u32));
                return Ok(());
            }
            _ => return Err("a variable of this kind"),
        };
        let pointer = Pointer {
            ty,
            place,
            at: None,
        };
        self.globals.insert(id, Value::Pointer(pointer));
        Ok(())
    }

    /// The entry point's inputs and outputs by location, and the special
    /// ones.
    fn interface(&mut self, code: &[(u32, &[u32])], used: &[u32]) -> Done {
        for &(_, i) in code.iter().filter(|c| c.0 == 59) {
            let Ok(&Type::Pointer(class, ty)) = self.ty(i[0]) else {
                continue;
            };
            if !used.contains(&i[1]) || ![INPUT, OUTPUT].contains(&class) {
                continue;
            }
            let Some(Value::Pointer(Pointer {
                place: Place::Registers { base, .. },
                ..
            })) = self.globals.get(&i[1])
            else {
                continue;
            };
            let base = *base;
            if let Some(b) = self.mark(i[1], WHOLE, BUILT_IN) {
                self.special(class, b, base)?;
                continue;
            }
            let flat = self.mark(i[1], WHOLE, FLAT).is_some();
            let first = self.mark(i[1], WHOLE, LOCATION);
            let mut ports = Vec::new();
            if let Type::Struct(members) = self.ty(ty)?.clone() {
                let (mut reg, mut next) = (base, first);
                for (n, &m) in members.iter().enumerate() {
                    let n = n as u32;
                    if let Some(b) = self.mark(ty, n, BUILT_IN) {
                        self.special(class, b, reg)?;
                    } else {
                        let own = self.mark(ty, n, LOCATION).or(next);
                        let own = own.ok_or("an input or output without its location")?;
                        let flat = flat || self.mark(ty, n, FLAT).is_some();
                        let part = self.mark(ty, n, COMPONENT).unwrap_or(0);
                        next = Some(self.ports(m, own, part, reg, flat, &mut ports)?);
                    }
                    reg += self.size(m)?;
                }
            } else {
                let first = first.ok_or("an input or output without its location")?;
                let part = self.mark(i[1], WHOLE, COMPONENT).unwrap_or(0);
                self.ports(ty, first, part, base, flat, &mut ports)?;
            }
            if class == INPUT {
                self.p.inputs.extend(ports);
            } else {
                self.p.outputs.extend(ports);
            }
        }
        Ok(())
    }
    fn special(&mut self, class: u32, built_in: u32, reg: Reg) -> Done {
        let s = match (self.p.stage, class, built_in) {
            (Stage::Vertex, OUTPUT, 0) => Special::Position,
            (Stage::Vertex, OUTPUT, 1) => Special::PointSize,
            // Clip and cull distances.
            (_, _, 1 | 3 | 4) => Special::Unused,
            (Stage::Vertex, INPUT, 42) => Special::VertexIndex,
            (Stage::Vertex, INPUT, 43) => Special::InstanceIndex,
            (Stage::Fragment, INPUT, 15) => Special::FragCoord,
            (Stage::Fragment, INPUT, 16) => Special::PointCoord,
            (Stage::Fragment, INPUT, 17) => Special::FrontFacing,
            (Stage::Fragment, OUTPUT, 22) => Special::FragDepth,
            _ => return Err("a built-in variable that is not supported"),
        };
        if class == INPUT {
            self.p.special_in.push((s, reg));
        } else {
            self.p.special_out.push((s, reg));
        }
        Ok(())
    }
    /// Returns the location after `ty`.
    fn ports(
        &self,
        ty: u32,
        at: u32,
        part: u32,
        reg: Reg,
        flat: bool,
        to: &mut Vec<Port>,
    ) -> Done<u32> {
        match *self.ty(ty)? {
            Type::Matrix(of, n) | Type::Array(of, n) => {
                let size = self.size(of)?;
                let mut at = at;
                for i in 0..n {
                    at = self.ports(of, at, part, reg + i * size, flat, to)?;
                }
                Ok(at)
            }
            Type::Struct(_) => Err("a structure inside an input or output"),
            _ => {
                let n = self.size(ty)?;
                if part + n > 4 || at > 255 {
                    return Err("a location out of range");
                }
                to.extend((0..n).map(|i| Port {
                    location: at,
                    component: part + i,
                    reg: reg + i,
                    flat,
                }));
                Ok(at + 1)
            }
        }
    }

    // ---- Values ----

    fn value(&self, local: &BTreeMap<u32, Value>, id: u32) -> Done<Value> {
        local
            .get(&id)
            .or_else(|| self.globals.get(&id))
            .cloned()
            .ok_or("a value before it was made")
    }
    fn numbers(&self, local: &BTreeMap<u32, Value>, id: u32) -> Done<Vec<Reg>> {
        match self.value(local, id)? {
            Value::Numbers(v) if !v.is_empty() => Ok(v),
            _ => Err("a pointer where a number belongs"),
        }
    }
    fn pointer(&self, local: &BTreeMap<u32, Value>, id: u32) -> Done<Pointer> {
        match self.value(local, id)? {
            Value::Pointer(p) => Ok(p),
            _ => Err("a number where a pointer belongs"),
        }
    }

    fn emit(&mut self, op: Op) -> Done {
        self.steps += 1;
        if self.steps > MOST_STEPS {
            return Err("too long a program");
        }
        self.ops.push(op);
        Ok(())
    }
    fn one(&mut self, o: One, a: Reg) -> Done<Reg> {
        let to = self.fresh(1)?;
        self.emit(Op::One(o, to, a))?;
        Ok(to)
    }
    fn two(&mut self, o: Two, a: Reg, b: Reg) -> Done<Reg> {
        let to = self.fresh(1)?;
        self.emit(Op::Two(o, to, a, b))?;
        Ok(to)
    }
    fn select(&mut self, c: Reg, a: Reg, b: Reg) -> Done<Reg> {
        let to = self.fresh(1)?;
        self.emit(Op::Select(to, c, a, b))?;
        Ok(to)
    }
    fn dot(&mut self, a: &[Reg], b: &[Reg]) -> Done<Reg> {
        let mut sum = None;
        for (&a, &b) in a.iter().zip(b) {
            let m = self.two(Two::Mul, a, b)?;
            sum = Some(match sum {
                None => m,
                Some(s) => self.two(Two::Add, s, m)?,
            });
        }
        sum.ok_or("an empty vector")
    }

    /// One step into `p`: member, element, column or number `index`.
    fn step(&mut self, p: Pointer, index: u32, local: &BTreeMap<u32, Value>) -> Done<Pointer> {
        let fixed = self.known.get(&index).copied();
        let ty = self.ty(p.ty)?.clone();
        // The part's type, how many there are, and how far apart.
        let (of, count, apart) = match (&ty, &p.place) {
            (Type::Struct(members), _) => {
                let n = fixed.ok_or("a member that is not constant")?;
                let of = *members.get(n as usize).ok_or("no such member")?;
                let place = match p.place {
                    Place::Registers { base, len, first } => {
                        let mut before = 0;
                        for &m in &members[..n as usize] {
                            before += self.size(m)?;
                        }
                        Place::Registers {
                            base,
                            len,
                            first: first + before,
                        }
                    }
                    Place::Buffer {
                        index,
                        offset,
                        step,
                        ..
                    } => Place::Buffer {
                        index,
                        offset: offset
                            .checked_add(self.mark(p.ty, n, OFFSET).ok_or("no offset")?)
                            .ok_or("an offset out of range")?,
                        step,
                        stride: self.mark(p.ty, n, MATRIX_STRIDE).unwrap_or(0),
                        rows: self.mark(p.ty, n, ROW_MAJOR).is_some(),
                    },
                };
                return Ok(Pointer {
                    ty: of,
                    place,
                    at: p.at,
                });
            }
            (Type::Array(of, n), Place::Buffer { .. }) => (
                *of,
                *n,
                self.mark(p.ty, WHOLE, ARRAY_STRIDE).ok_or("no stride")?,
            ),
            (Type::Matrix(of, n), Place::Buffer { stride, rows, .. }) => {
                (*of, *n, if *rows { 4 } else { *stride })
            }
            (Type::Vector(of, n), Place::Buffer { step, .. }) => (*of, *n, *step),
            (Type::Array(of, n) | Type::Matrix(of, n) | Type::Vector(of, n), _) => {
                (*of, *n, self.size(*of)?)
            }
            _ => return Err("an index into a single number"),
        };
        let mut p = Pointer { ty: of, ..p };
        // The numbers of a column stored by rows lie a row apart.
        if let (
            Type::Matrix(..),
            Place::Buffer {
                step, stride, rows, ..
            },
        ) = (&ty, &mut p.place)
            && *rows
        {
            *step = *stride;
        }
        match fixed {
            Some(n) if n < count => {
                let more = n.checked_mul(apart).ok_or("an offset out of range")?;
                match &mut p.place {
                    Place::Registers { first, .. } => *first += more,
                    Place::Buffer { offset, .. } => {
                        *offset = offset.checked_add(more).ok_or("an offset out of range")?;
                    }
                }
            }
            Some(_) => return Err("an index out of range"),
            None => {
                // What is out of range becomes the last: never another
                // variable, nor another part of the same.
                let i = self.numbers(local, index)?[0];
                let last = self.constant(count.wrapping_sub(1))?;
                let below = self.two(Two::ULt, i, last)?;
                let i = self.select(below, i, last)?;
                let apart = self.constant(apart)?;
                let i = self.two(Two::IMul, i, apart)?;
                p.at = Some(match p.at {
                    None => i,
                    Some(at) => self.two(Two::IAdd, at, i)?,
                });
            }
        }
        Ok(p)
    }

    /// Where each number of `p`'s type is, in order: a register's place in
    /// its variable, or a byte's in its buffer.
    fn places(&self, p: &Pointer, to: &mut Vec<u32>) -> Done {
        let many = |of: u32, n: u32, apart: u32, to: &mut Vec<u32>| -> Done {
            for i in 0..n {
                let mut q = Pointer {
                    ty: of,
                    ..p.clone()
                };
                match &mut q.place {
                    Place::Registers { first, .. } => *first += i * apart,
                    Place::Buffer {
                        offset,
                        step,
                        stride,
                        rows,
                        ..
                    } => {
                        *offset = i
                            .checked_mul(apart)
                            .and_then(|o| offset.checked_add(o))
                            .ok_or("an offset out of range")?;
                        if *rows && matches!(self.ty(p.ty)?, Type::Matrix(..)) {
                            *step = *stride;
                        }
                    }
                }
                self.places(&q, to)?;
            }
            Ok(())
        };
        if to.len() > MOST_REGISTERS as usize {
            return Err("too large a variable");
        }
        match (self.ty(p.ty)?, &p.place) {
            (Type::Struct(members), _) => {
                let mut before = 0;
                for (n, &m) in members.iter().enumerate() {
                    let n = n as u32;
                    let mut q = Pointer { ty: m, ..p.clone() };
                    match &mut q.place {
                        Place::Registers { first, .. } => *first += before,
                        Place::Buffer {
                            offset,
                            stride,
                            rows,
                            ..
                        } => {
                            let o = self.mark(p.ty, n, OFFSET).ok_or("no offset")?;
                            *offset = offset.checked_add(o).ok_or("an offset out of range")?;
                            *stride = self.mark(p.ty, n, MATRIX_STRIDE).unwrap_or(0);
                            *rows = self.mark(p.ty, n, ROW_MAJOR).is_some();
                        }
                    }
                    self.places(&q, to)?;
                    before += self.size(m)?;
                }
                Ok(())
            }
            (Type::Array(of, n), Place::Buffer { .. }) => {
                let apart = self.mark(p.ty, WHOLE, ARRAY_STRIDE).ok_or("no stride")?;
                many(*of, *n, apart, to)
            }
            (Type::Matrix(of, n), Place::Buffer { stride, rows, .. }) => {
                many(*of, *n, if *rows { 4 } else { *stride }, to)
            }
            (Type::Vector(of, n), Place::Buffer { step, .. }) => many(*of, *n, *step, to),
            (Type::Array(of, n) | Type::Matrix(of, n) | Type::Vector(of, n), _) => {
                many(*of, *n, self.size(*of)?, to)
            }
            (_, Place::Registers { first, .. }) => {
                to.push(*first);
                Ok(())
            }
            (_, Place::Buffer { offset, .. }) => {
                to.push(*offset);
                Ok(())
            }
        }
    }

    fn load(&mut self, p: &Pointer) -> Done<Vec<Reg>> {
        self.size(p.ty)?;
        let mut places = Vec::new();
        self.places(p, &mut places)?;
        let mut all = Vec::with_capacity(places.len());
        for n in places {
            let to = self.fresh(1)?;
            self.emit(match (&p.place, p.at) {
                (Place::Registers { base, .. }, None) => Op::One(One::Copy, to, base + n),
                (Place::Registers { base, len, .. }, Some(at)) => Op::Get {
                    to,
                    base: base + n,
                    len: len - n,
                    at,
                },
                (Place::Buffer { index, .. }, at) => Op::Read {
                    to,
                    buffer: *index,
                    offset: n,
                    at,
                },
            })?;
            all.push(to);
        }
        Ok(all)
    }
    fn store(&mut self, p: &Pointer, v: &[Reg]) -> Done {
        let Place::Registers { base, len, .. } = p.place else {
            return Err("writing to a uniform");
        };
        let mut places = Vec::new();
        self.places(p, &mut places)?;
        if places.len() != v.len() {
            return Err("a value of another size than its variable");
        }
        for (n, &from) in places.into_iter().zip(v) {
            self.emit(match p.at {
                None => Op::One(One::Copy, base + n, from),
                Some(at) => Op::Put {
                    from,
                    base: base + n,
                    len: len - n,
                    at,
                },
            })?;
        }
        Ok(())
    }

    // ---- Functions ----

    /// End the block being written.
    fn end(&mut self, end: End) {
        let ops = core::mem::take(&mut self.ops);
        self.p.blocks.push(Block { ops, end });
    }

    /// Put function `id` here. A value it returns goes to `result`. After
    /// it, the steps go on in a new block.
    fn call(&mut self, id: u32, args: &[Value], result: Option<&[Reg]>, depth: u32) -> Done {
        let f = self.functions.get(&id).ok_or("no such function")?;
        self.steps += f.body.len();
        if depth > MOST_CALLS || self.steps > MOST_STEPS {
            return Err("calls too deep or too many");
        }
        let (parameters, body) = (f.parameters.clone(), f.body.clone());
        if parameters.len() != args.len() {
            return Err("a call with other arguments");
        }
        let mut local: BTreeMap<u32, Value> =
            parameters.into_iter().zip(args.iter().cloned()).collect();
        // Blocks by label; each one's phis: their registers and sources.
        type Phi = (Vec<Reg>, Vec<(u32, u32)>);
        let mut labels: BTreeMap<u32, usize> = BTreeMap::new();
        let mut phis: BTreeMap<u32, Vec<Phi>> = BTreeMap::new();
        let mut pending: Vec<Pending> = Vec::new();
        let mut leaves: Vec<usize> = Vec::new();
        let mut here = 0;
        let mut open = false;
        for (op, i) in body {
            if !open && ![248, 8, 317].contains(&op) {
                return Err("a step outside a block");
            }
            let block = self.p.blocks.len();
            let mut jump = |side, from, to| {
                pending.push(Pending {
                    block,
                    side,
                    from,
                    to,
                })
            };
            match op {
                // Label
                248 => {
                    if open {
                        return Err("a block without an end");
                    }
                    if !self.ops.is_empty() {
                        // What came before the call goes first.
                        self.end(End::Jump(Edge {
                            to: block + 1,
                            moves: Vec::new(),
                        }));
                    }
                    here = i[0];
                    labels.insert(here, self.p.blocks.len());
                    open = true;
                    continue;
                }
                // Merge hints, lines, names of variables' ends.
                246 | 247 | 8 | 317 | 0 | 256 | 257 => continue,
                249 => {
                    jump(0, here, i[0]);
                    self.end(End::Jump(Edge::default()));
                }
                250 => {
                    let c = self.numbers(&local, i[0])?[0];
                    jump(0, here, i[1]);
                    jump(1, here, i[2]);
                    self.end(End::If(c, Edge::default(), Edge::default()));
                }
                251 => {
                    // One comparison after the other.
                    let v = self.numbers(&local, i[0])?[0];
                    for case in i[2..].as_chunks::<2>().0 {
                        let k = self.constant(case[0])?;
                        let c = self.two(Two::IEq, v, k)?;
                        let block = self.p.blocks.len();
                        pending.push(Pending {
                            block,
                            side: 0,
                            from: here,
                            to: case[1],
                        });
                        let next = Edge {
                            to: block + 1,
                            moves: Vec::new(),
                        };
                        self.end(End::If(c, Edge::default(), next));
                    }
                    pending.push(Pending {
                        block: self.p.blocks.len(),
                        side: 0,
                        from: here,
                        to: i[1],
                    });
                    self.end(End::Jump(Edge::default()));
                }
                252 | 4416 => {
                    if self.p.stage != Stage::Fragment {
                        return Err("discard outside a pixel program");
                    }
                    self.p.kills = true;
                    self.end(End::Kill);
                }
                // Never reached: as good as the end.
                255 => self.end(End::Done),
                253 | 254 => {
                    if op == 254 {
                        let v = self.numbers(&local, i[0])?;
                        let to = result.ok_or("a value nobody takes")?;
                        for (&to, from) in to.iter().zip(v) {
                            self.emit(Op::One(One::Copy, to, from))?;
                        }
                    }
                    leaves.push(block);
                    self.end(End::Jump(Edge::default()));
                }
                245 => {
                    let n = self.size(i[0])?;
                    let first = self.fresh(n)?;
                    let regs: Vec<Reg> = (first..first + n).collect();
                    let from = i[2..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| (c[0], c[1]))
                        .collect();
                    phis.entry(here).or_default().push((regs.clone(), from));
                    local.insert(i[1], Value::Numbers(regs));
                    continue;
                }
                57 => {
                    let f = self.functions.get(&i[2]).ok_or("no such function")?;
                    let n = match self.ty(f.result)? {
                        Type::Void => 0,
                        _ => self.size(f.result)?,
                    };
                    let first = self.fresh(n)?;
                    let regs: Vec<Reg> = (first..first + n).collect();
                    let args = i[3..].iter().map(|&a| self.value(&local, a));
                    let args = args.collect::<Done<Vec<Value>>>()?;
                    let next = Edge {
                        to: block + 1,
                        moves: Vec::new(),
                    };
                    self.end(End::Jump(next));
                    self.call(i[2], &args, Some(&regs), depth + 1)?;
                    local.insert(i[1], Value::Numbers(regs));
                    continue;
                }
                59 => {
                    let &Type::Pointer(FUNCTION, ty) = self.ty(i[0])? else {
                        return Err("a variable of this kind");
                    };
                    let len = self.size(ty)?;
                    let base = self.fresh(len)?;
                    let p = Pointer {
                        ty,
                        place: Place::Registers {
                            base,
                            len,
                            first: 0,
                        },
                        at: None,
                    };
                    if let Some(&v) = i.get(3) {
                        let v = self.numbers(&local, v)?;
                        self.store(&p, &v)?;
                    }
                    local.insert(i[1], Value::Pointer(p));
                    continue;
                }
                62 => {
                    let (p, v) = (self.pointer(&local, i[0])?, self.numbers(&local, i[1])?);
                    self.store(&p, &v)?;
                    continue;
                }
                63 => {
                    let [to, from, ..] = *i else {
                        return Err("cut short");
                    };
                    let (to, from) = (self.pointer(&local, to)?, self.pointer(&local, from)?);
                    let v = self.load(&from)?;
                    self.store(&to, &v)?;
                    continue;
                }
                65 | 66 => {
                    let mut p = self.pointer(&local, i[2])?;
                    for &index in &i[3..] {
                        p = self.step(p, index, &local)?;
                    }
                    local.insert(i[1], Value::Pointer(p));
                    continue;
                }
                61 if matches!(self.value(&local, i[2])?, Value::Texture(_)) => {
                    let texture = self.value(&local, i[2])?;
                    local.insert(i[1], texture);
                    continue;
                }
                _ => {
                    let v = self.compute(op, i, &local)?;
                    if v.len() != self.size(i[0])? as usize {
                        return Err("a result of another size than its type");
                    }
                    local.insert(i[1], Value::Numbers(v));
                    continue;
                }
            }
            open = false;
        }
        if open {
            return Err("a block without an end");
        }
        // Now every value and label is known.
        for p in pending {
            let mut moves = Vec::new();
            for (to, from) in phis.get(&p.to).into_iter().flatten() {
                let (v, _) = from
                    .iter()
                    .find(|f| f.1 == p.from)
                    .ok_or("a choice without this way")?;
                let v = self.numbers(&local, *v)?;
                if v.len() != to.len() {
                    return Err("a choice between sizes");
                }
                moves.extend(to.iter().copied().zip(v));
            }
            let to = *labels.get(&p.to).ok_or("a jump to nowhere")?;
            let edge = Edge { to, moves };
            match (&mut self.p.blocks[p.block].end, p.side) {
                (End::Jump(e), _) | (End::If(_, e, _), 0) | (End::If(_, _, e), _) => *e = edge,
                _ => return Err("a jump from nowhere"),
            }
        }
        let after = self.p.blocks.len();
        for b in leaves {
            if let End::Jump(e) = &mut self.p.blocks[b].end {
                e.to = after;
            }
        }
        Ok(())
    }

    /// Everything that makes numbers from numbers.
    fn compute(&mut self, op: u32, i: &[u32], local: &BTreeMap<u32, Value>) -> Done<Vec<Reg>> {
        let arg = |r: &Self, n: usize| r.numbers(local, *i.get(n).ok_or("cut short")?);
        if op == 1 {
            let zero = self.constant(0)?;
            return Ok(vec![zero; self.size(i[0])? as usize]);
        }
        if op == 61 {
            let p = self.pointer(local, i[2])?;
            return self.load(&p);
        }
        if matches!(op, 87 | 88 | 91 | 92) {
            let Value::Texture(texture) = self.value(local, i[2])? else {
                return Err("a texture that is none");
            };
            let neighbours = self.p.stage == Stage::Fragment;
            let level = match (op, i.get(4)) {
                (87 | 91, None | Some(0)) if neighbours => Level::Own(None),
                (87 | 91, Some(1)) if neighbours && i.len() > 5 => {
                    Level::Own(arg(self, 5)?.first().copied())
                }
                (88 | 92, Some(2)) => Level::Given(arg(self, 5)?[0]),
                (88 | 92, Some(4)) => Level::Slopes(arg(self, 5)?, arg(self, 6)?),
                _ => return Err("a texture looked up in another way"),
            };
            let mut at = arg(self, 3)?;
            if op > 88 {
                // Divided by the last number.
                let by = at.pop().ok_or("a place without numbers")?;
                for v in &mut at {
                    *v = self.two(Two::Div, *v, by)?;
                }
            }
            return self.look_up(texture, &at, level);
        }
        if op > 206 && op < 216 {
            if self.p.stage != Stage::Fragment {
                return Err("a difference between pixels");
            }
            let a = arg(self, 2)?;
            let all = a.into_iter().map(|a| match op {
                207 | 213 => self.one(One::Across, a),
                208 | 214 => self.one(One::Down, a),
                209 | 215 => {
                    let (x, y) = (self.one(One::Across, a)?, self.one(One::Down, a)?);
                    let (x, y) = (self.one(One::Abs, x)?, self.one(One::Abs, y)?);
                    self.two(Two::Add, x, y)
                }
                _ => Err("a finer difference between pixels"),
            });
            return all.collect();
        }
        if op == 12 {
            if i[2] != self.glsl {
                return Err("an unknown library");
            }
            let args = i[4..].iter().map(|&a| self.numbers(local, a));
            let args = args.collect::<Done<Vec<_>>>()?;
            return self.library(i[3], &args);
        }
        if op == 80 {
            let mut all = Vec::new();
            for &v in &i[2..] {
                all.extend(self.numbers(local, v)?);
            }
            return Ok(all);
        }
        let a = arg(self, 2)?;
        // Number by number.
        let ones = |r: &mut Self, o: One| a.iter().map(|&a| r.one(o, a)).collect();
        let twos = |r: &mut Self, o: Two, swap: bool, not: bool| -> Done<Vec<Reg>> {
            let b = arg(r, 3)?;
            if a.len() != b.len() {
                return Err("vectors of different sizes");
            }
            let mut all = Vec::new();
            for (&a, &b) in a.iter().zip(&b) {
                let (a, b) = if swap { (b, a) } else { (a, b) };
                let v = r.two(o, a, b)?;
                all.push(if not { r.one(One::Not, v)? } else { v });
            }
            Ok(all)
        };
        match op {
            // Parts of a value, by constant places.
            81 | 82 => {
                let composite = if op == 81 { 2 } else { 3 };
                let whole = arg(self, composite)?;
                let ty = if op == 82 { Some(i[0]) } else { None };
                let path = &i[composite + 1..];
                let (first, n) = match ty.or_else(|| self.type_of(i[2])) {
                    Some(t) => self.part(t, path)?,
                    None => return Err("a part of an unknown value"),
                };
                let (first, end) = (first as usize, (first + n) as usize);
                if end > whole.len() {
                    return Err("a part out of range");
                }
                if op == 81 {
                    return Ok(whole[first..end].to_vec());
                }
                let mut whole = whole;
                if a.len() != end - first {
                    return Err("a part of another size");
                }
                whole[first..end].copy_from_slice(&a);
                Ok(whole)
            }
            79 => {
                let b = arg(self, 3)?;
                let zero = self.constant(0)?;
                let pick = |&n: &u32| {
                    if n == u32::MAX {
                        return Ok(zero);
                    }
                    let all = a.iter().chain(&b);
                    all.copied().nth(n as usize).ok_or("a part out of range")
                };
                i[4..].iter().map(pick).collect()
            }
            77 | 78 => {
                let index = arg(self, if op == 77 { 3 } else { 4 })?[0];
                let new = if op == 78 { arg(self, 3)?[0] } else { 0 };
                let mut found = self.constant(0)?;
                let mut all = Vec::new();
                for (n, &a) in a.iter().enumerate() {
                    let n = self.constant(n as u32)?;
                    let here = self.two(Two::IEq, index, n)?;
                    if op == 77 {
                        found = self.select(here, a, found)?;
                    } else {
                        all.push(self.select(here, new, a)?);
                    }
                }
                Ok(if op == 77 { vec![found] } else { all })
            }
            83 | 124 | 400 => Ok(a),
            109 => ones(self, One::ToUint),
            110 => ones(self, One::ToInt),
            111 => ones(self, One::FromInt),
            112 => ones(self, One::FromUint),
            126 => ones(self, One::INeg),
            127 => ones(self, One::Neg),
            128 => twos(self, Two::IAdd, false, false),
            129 => twos(self, Two::Add, false, false),
            130 => twos(self, Two::ISub, false, false),
            131 => twos(self, Two::Sub, false, false),
            132 => twos(self, Two::IMul, false, false),
            133 => twos(self, Two::Mul, false, false),
            134 => twos(self, Two::UDiv, false, false),
            135 => twos(self, Two::SDiv, false, false),
            136 => twos(self, Two::Div, false, false),
            137 => twos(self, Two::UMod, false, false),
            138 => twos(self, Two::SRem, false, false),
            139 => twos(self, Two::SMod, false, false),
            140 | 141 => {
                let b = arg(self, 3)?;
                let whole = if op == 140 { One::Trunc } else { One::Floor };
                a.iter()
                    .zip(b)
                    .map(|(&a, b)| self.rest(a, b, whole))
                    .collect()
            }
            // A vector or a matrix, times one number.
            142 | 143 => {
                let b = arg(self, 3)?[0];
                a.iter().map(|&a| self.two(Two::Mul, a, b)).collect()
            }
            // vector * matrix
            144 => {
                let m = arg(self, 3)?;
                if !m.len().is_multiple_of(a.len()) {
                    return Err("vectors of different sizes");
                }
                m.chunks(a.len()).map(|c| self.dot(&a, c)).collect()
            }
            // matrix * vector, matrix * matrix
            145 | 146 => {
                let b = arg(self, 3)?;
                let rows = match self.type_of(i[2]).map(|t| self.ty(t)) {
                    Some(Ok(&Type::Matrix(column, _))) => self.size(column)? as usize,
                    _ => return Err("not a matrix"),
                };
                let columns = a.len() / rows;
                if columns == 0 || !b.len().is_multiple_of(columns) {
                    return Err("vectors of different sizes");
                }
                let mut all = Vec::new();
                for b in b.chunks(columns) {
                    for row in 0..rows {
                        let r: Vec<Reg> = (0..columns).map(|c| a[c * rows + row]).collect();
                        all.push(self.dot(&r, b)?);
                    }
                }
                Ok(all)
            }
            147 => {
                let b = arg(self, 3)?;
                let mut all = Vec::new();
                for &b in &b {
                    for &a in &a {
                        all.push(self.two(Two::Mul, a, b)?);
                    }
                }
                Ok(all)
            }
            84 => {
                let Type::Matrix(column, _) = *self.ty(i[0])? else {
                    return Err("not a matrix");
                };
                let columns = self.size(column)? as usize;
                let rows = a.len() / columns;
                Ok((0..rows * columns)
                    .map(|n| a[(n % columns) * rows + n / columns])
                    .collect())
            }
            148 => Ok(vec![self.dot(&a, &arg(self, 3)?)?]),
            154 | 155 => {
                let o = if op == 154 { Two::Or } else { Two::And };
                let mut r = a[0];
                for &v in &a[1..] {
                    r = self.two(o, r, v)?;
                }
                Ok(vec![r])
            }
            156 => ones(self, One::IsNan),
            157 => ones(self, One::IsInf),
            164 | 170 => twos(self, Two::IEq, false, false),
            165 | 171 => twos(self, Two::IEq, false, true),
            166 | 197 => twos(self, Two::Or, false, false),
            167 | 199 => twos(self, Two::And, false, false),
            168 | 200 => ones(self, One::Not),
            198 => twos(self, Two::Xor, false, false),
            194 => twos(self, Two::Shr, false, false),
            195 => twos(self, Two::Sar, false, false),
            196 => twos(self, Two::Shl, false, false),
            169 => {
                let (b, c) = (arg(self, 3)?, arg(self, 4)?);
                if b.len() != c.len() || a.len() != 1 && a.len() != b.len() {
                    return Err("vectors of different sizes");
                }
                let which = |n: usize| if a.len() == 1 { a[0] } else { a[n] };
                (0..b.len())
                    .map(|n| self.select(which(n), b[n], c[n]))
                    .collect()
            }
            172 => twos(self, Two::ULt, true, false),
            173 => twos(self, Two::SLt, true, false),
            174 => twos(self, Two::ULe, true, false),
            175 => twos(self, Two::SLe, true, false),
            176 => twos(self, Two::ULt, false, false),
            177 => twos(self, Two::SLt, false, false),
            178 => twos(self, Two::ULe, false, false),
            179 => twos(self, Two::SLe, false, false),
            // Ordered: false with a NaN. Unordered: true.
            180 => twos(self, Two::Eq, false, false),
            183 => twos(self, Two::Eq, false, true),
            181 | 182 => {
                // Equal or a NaN, and the opposite.
                let less = twos(self, Two::Lt, false, false)?;
                let more = twos(self, Two::Lt, true, false)?;
                let both = less.into_iter().zip(more);
                both.map(|(a, b)| {
                    let v = self.two(Two::Or, a, b)?;
                    if op == 182 {
                        Ok(v)
                    } else {
                        self.one(One::Not, v)
                    }
                })
                .collect()
            }
            184 => twos(self, Two::Lt, false, false),
            186 => twos(self, Two::Lt, true, false),
            188 => twos(self, Two::Le, false, false),
            190 => twos(self, Two::Le, true, false),
            185 => twos(self, Two::Le, true, true),
            187 => twos(self, Two::Le, false, true),
            189 => twos(self, Two::Lt, true, true),
            191 => twos(self, Two::Lt, false, true),
            _ => Err("an instruction that is not supported"),
        }
    }

    /// a - b * whole(a / b)
    fn rest(&mut self, a: Reg, b: Reg, whole: One) -> Done<Reg> {
        let q = self.two(Two::Div, a, b)?;
        let q = self.one(whole, q)?;
        let q = self.two(Two::Mul, b, q)?;
        self.two(Two::Sub, a, q)
    }

    /// The type a value was made with.
    fn type_of(&self, id: u32) -> Option<u32> {
        self.marks.get(&(id, WHOLE, MADE_AS)).copied()
    }

    /// First number and count of the part of `ty` at `path`.
    fn part(&self, mut ty: u32, path: &[u32]) -> Done<(u32, u32)> {
        let mut first = 0;
        for &n in path {
            let of = match self.ty(ty)? {
                Type::Struct(m) => {
                    let of = *m.get(n as usize).ok_or("a part out of range")?;
                    for &m in &m[..n as usize] {
                        first += self.size(m)?;
                    }
                    of
                }
                Type::Vector(of, count) | Type::Matrix(of, count) | Type::Array(of, count)
                    if n < *count =>
                {
                    first += n * self.size(*of)?;
                    *of
                }
                _ => return Err("a part out of range"),
            };
            ty = of;
        }
        Ok((first, self.size(ty)?))
    }

    /// GLSL.std.450.
    fn library(&mut self, f: u32, args: &[Vec<Reg>]) -> Done<Vec<Reg>> {
        let a = args.first().ok_or("cut short")?.clone();
        let needs = match f {
            25 | 26 | 37..=42 | 48 | 67 | 68 | 71 | 79 | 80 => 2,
            43..=46 | 49 | 50 | 70 | 72 | 81 => 3,
            _ => 1,
        };
        // Only the last of refract is a single number.
        let same = args.iter().take(if f == 72 { 2 } else { 3 });
        if args.len() < needs || same.into_iter().any(|v| v.len() != a.len()) {
            return Err("arguments of other sizes");
        }
        let get = |n: usize, i: usize| args[n][i];
        let each = 0..a.len();
        let ones = |r: &mut Self, o: One| a.iter().map(|&a| r.one(o, a)).collect();
        let twos = |r: &mut Self, o: Two| {
            let each = 0..a.len();
            each.map(|i| r.two(o, get(0, i), get(1, i))).collect()
        };
        let times = |r: &mut Self, k: f32| -> Done<Vec<Reg>> {
            let k = r.float(k)?;
            a.iter().map(|&a| r.two(Two::Mul, a, k)).collect()
        };
        use core::f32::consts::{LN_2, LOG2_E, PI};
        match f {
            1 | 2 => ones(self, One::Round),
            3 => ones(self, One::Trunc),
            4 => ones(self, One::Abs),
            5 => ones(self, One::IAbs),
            6 => ones(self, One::Sign),
            7 => ones(self, One::ISign),
            8 => ones(self, One::Floor),
            9 => ones(self, One::Ceil),
            10 => each
                .map(|i| {
                    let whole = self.one(One::Floor, a[i])?;
                    self.two(Two::Sub, a[i], whole)
                })
                .collect(),
            11 => times(self, PI / 180.0),
            12 => times(self, 180.0 / PI),
            13 => ones(self, One::Sin),
            14 => ones(self, One::Cos),
            15 => each
                .map(|i| {
                    let (s, c) = (self.one(One::Sin, a[i])?, self.one(One::Cos, a[i])?);
                    self.two(Two::Div, s, c)
                })
                .collect(),
            16 | 17 => each
                .map(|i| {
                    // sin = a, so cos = sqrt((1 - a)(1 + a)).
                    let one = self.float(1.0)?;
                    let less = self.two(Two::Sub, one, a[i])?;
                    let more = self.two(Two::Add, one, a[i])?;
                    let c = self.two(Two::Mul, less, more)?;
                    let c = self.one(One::Sqrt, c)?;
                    if f == 16 {
                        self.two(Two::Atan2, a[i], c)
                    } else {
                        self.two(Two::Atan2, c, a[i])
                    }
                })
                .collect(),
            18 => {
                let one = self.float(1.0)?;
                each.map(|i| self.two(Two::Atan2, a[i], one)).collect()
            }
            25 => twos(self, Two::Atan2),
            26 => each
                .map(|i| {
                    let l = self.one(One::Log2, a[i])?;
                    let l = self.two(Two::Mul, l, get(1, i))?;
                    self.one(One::Exp2, l)
                })
                .collect(),
            27 => {
                let a = times(self, LOG2_E)?;
                a.iter().map(|&a| self.one(One::Exp2, a)).collect()
            }
            28 => {
                let k = self.float(LN_2)?;
                each.map(|i| {
                    let l = self.one(One::Log2, a[i])?;
                    self.two(Two::Mul, l, k)
                })
                .collect()
            }
            29 => ones(self, One::Exp2),
            30 => ones(self, One::Log2),
            31 => ones(self, One::Sqrt),
            32 => {
                let one = self.float(1.0)?;
                each.map(|i| {
                    let s = self.one(One::Sqrt, a[i])?;
                    self.two(Two::Div, one, s)
                })
                .collect()
            }
            37 | 79 => twos(self, Two::Min),
            40 | 80 => twos(self, Two::Max),
            38 | 39 | 41 | 42 => each
                .map(|i| {
                    let (a, b) = (a[i], get(1, i));
                    let less = if f == 38 || f == 41 {
                        Two::ULt
                    } else {
                        Two::SLt
                    };
                    let c = self.two(less, a, b)?;
                    if f < 40 {
                        self.select(c, a, b)
                    } else {
                        self.select(c, b, a)
                    }
                })
                .collect(),
            43 | 81 => each
                .map(|i| self.clamp(a[i], get(1, i), get(2, i)))
                .collect(),
            44 | 45 => each
                .map(|i| {
                    let less = if f == 44 { Two::ULt } else { Two::SLt };
                    let (low, high) = (get(1, i), get(2, i));
                    let c = self.two(less, a[i], low)?;
                    let v = self.select(c, low, a[i])?;
                    let c = self.two(less, high, v)?;
                    self.select(c, high, v)
                })
                .collect(),
            46 => each
                .map(|i| {
                    // a * (1 - t) + b * t: exact at both ends.
                    let one = self.float(1.0)?;
                    let (b, t) = (get(1, i), get(2, i));
                    let rest = self.two(Two::Sub, one, t)?;
                    let a = self.two(Two::Mul, a[i], rest)?;
                    let b = self.two(Two::Mul, b, t)?;
                    self.two(Two::Add, a, b)
                })
                .collect(),
            48 => {
                let (zero, one) = (self.constant(0)?, self.float(1.0)?);
                each.map(|i| {
                    let c = self.two(Two::Lt, get(1, i), a[i])?;
                    self.select(c, zero, one)
                })
                .collect()
            }
            49 => {
                let (zero, one) = (self.constant(0)?, self.float(1.0)?);
                let (two, three) = (self.float(2.0)?, self.float(3.0)?);
                each.map(|i| {
                    let x = self.two(Two::Sub, get(2, i), a[i])?;
                    let w = self.two(Two::Sub, get(1, i), a[i])?;
                    let t = self.two(Two::Div, x, w)?;
                    let t = self.clamp(t, zero, one)?;
                    let s = self.two(Two::Mul, two, t)?;
                    let s = self.two(Two::Sub, three, s)?;
                    let s = self.two(Two::Mul, t, s)?;
                    self.two(Two::Mul, t, s)
                })
                .collect()
            }
            50 => each
                .map(|i| {
                    let m = self.two(Two::Mul, a[i], get(1, i))?;
                    self.two(Two::Add, m, get(2, i))
                })
                .collect(),
            // Whole numbers in one, lowest first, as parts of the largest.
            60 | 61 | 63 | 64 if a.len() == 1 => {
                let (signed, bits) = (f == 60 || f == 63, if f < 62 { 16 } else { 8 });
                let shift = if signed { Two::Sar } else { Two::Shr };
                let from = if signed { One::FromInt } else { One::FromUint };
                let most = (1u32 << (bits - u32::from(signed))) - 1;
                let (most, least) = (self.float(most as f32)?, self.float(-1.0)?);
                let down = self.constant(32 - bits)?;
                (1..=32 / bits)
                    .map(|n| {
                        let up = self.constant(32 - n * bits)?;
                        let v = self.two(Two::Shl, a[0], up)?;
                        let v = self.two(shift, v, down)?;
                        let v = self.one(from, v)?;
                        let v = self.two(Two::Div, v, most)?;
                        self.two(Two::Max, v, least)
                    })
                    .collect()
            }
            66 => Ok(vec![self.length(&a)?]),
            67 => {
                let d = twos(self, Two::Sub)?;
                Ok(vec![self.length(&d)?])
            }
            68 if a.len() == 3 => {
                let b = &args[1];
                [(1, 2), (2, 0), (0, 1)]
                    .into_iter()
                    .map(|(m, n)| {
                        let x = self.two(Two::Mul, a[m], b[n])?;
                        let y = self.two(Two::Mul, a[n], b[m])?;
                        self.two(Two::Sub, x, y)
                    })
                    .collect()
            }
            69 => {
                let l = self.length(&a)?;
                a.iter().map(|&a| self.two(Two::Div, a, l)).collect()
            }
            70 => {
                // N, turned against I as seen from Nref.
                let d = self.dot(&args[2], &args[1])?;
                let zero = self.constant(0)?;
                let c = self.two(Two::Lt, d, zero)?;
                each.map(|i| {
                    let turned = self.one(One::Neg, a[i])?;
                    self.select(c, a[i], turned)
                })
                .collect()
            }
            71 => {
                let n = args[1].clone();
                let d = self.dot(&n, &a)?;
                let d = self.two(Two::Add, d, d)?;
                each.map(|i| {
                    let m = self.two(Two::Mul, d, n[i])?;
                    self.two(Two::Sub, a[i], m)
                })
                .collect()
            }
            72 => {
                let (n, eta) = (args[1].clone(), args[2][0]);
                let (zero, one) = (self.constant(0)?, self.float(1.0)?);
                let d = self.dot(&n, &a)?;
                let k = self.two(Two::Mul, d, d)?;
                let k = self.two(Two::Sub, one, k)?;
                let square = self.two(Two::Mul, eta, eta)?;
                let k = self.two(Two::Mul, square, k)?;
                let k = self.two(Two::Sub, one, k)?;
                let none = self.two(Two::Lt, k, zero)?;
                let root = self.one(One::Sqrt, k)?;
                let m = self.two(Two::Mul, eta, d)?;
                let m = self.two(Two::Add, m, root)?;
                each.map(|i| {
                    let v = self.two(Two::Mul, eta, a[i])?;
                    let w = self.two(Two::Mul, m, n[i])?;
                    let v = self.two(Two::Sub, v, w)?;
                    self.select(none, zero, v)
                })
                .collect()
            }
            _ => Err("a library function that is not supported"),
        }
    }
    fn clamp(&mut self, v: Reg, low: Reg, high: Reg) -> Done<Reg> {
        let v = self.two(Two::Max, v, low)?;
        self.two(Two::Min, v, high)
    }
    /// Which level of a texture a pixel wants is worked out here, from its
    /// neighbours, with the sums Vulkan and WebGL give. What a card would
    /// work out by itself is its own affair, and not the same everywhere.
    fn look_up(&mut self, texture: u32, at: &[Reg], level: Level) -> Done<Vec<Reg>> {
        let cube = self.p.cubes >> texture & 1 != 0;
        if at.len() != if cube { 3 } else { 2 } {
            return Err("a place in a texture with other numbers");
        }
        let slopes =
            |r: &mut Self, o: One| -> Done<Vec<Reg>> { at.iter().map(|&a| r.one(o, a)).collect() };
        let (steps, given, bias) = match level {
            Level::Given(level) => (None, Some(level), None),
            Level::Own(bias) => {
                let steps = [slopes(self, One::Across)?, slopes(self, One::Down)?];
                (Some(steps), None, bias)
            }
            Level::Slopes(x, y) if x.len() == at.len() && y.len() == at.len() => {
                (Some([x, y]), None, None)
            }
            Level::Slopes(..) => return Err("slopes of another size"),
        };
        let size = |r: &mut Self, axis| {
            let to = r.fresh(1)?;
            r.emit(Op::Size { to, texture, axis })?;
            Ok(to)
        };
        let mut place = at.to_vec();
        // How many texels each step goes, squared.
        let mut lengths = Vec::new();
        if cube {
            // The side is where the largest number is. There it is 1.
            let mut all = Vec::new();
            for &a in at {
                all.push(self.one(One::Abs, a)?);
            }
            let most = self.two(Two::Max, all[1], all[2])?;
            let most = self.two(Two::Max, all[0], most)?;
            let one = self.float(1.0)?;
            let less = self.two(Two::Div, one, most)?;
            for v in &mut place {
                *v = self.two(Two::Mul, *v, less)?;
            }
            if let Some(steps) = &steps {
                let first = self.two(Two::Le, most, all[0])?;
                let second = self.two(Two::Le, most, all[1])?;
                // Half a side is 1 long.
                let (half, side) = (self.float(0.5)?, size(self, 0)?);
                let half = self.two(Two::Mul, side, half)?;
                let texels = self.two(Two::Mul, half, less)?;
                let square = self.two(Two::Mul, texels, texels)?;
                for step in steps {
                    // What goes away from the middle of the cube makes the
                    // rest smaller.
                    let mut away = Vec::new();
                    for (&s, &p) in step.iter().zip(&place) {
                        away.push(self.two(Two::Mul, s, p)?);
                    }
                    let out = self.select(second, away[1], away[2])?;
                    let out = self.select(first, away[0], out)?;
                    let mut left = Vec::new();
                    for (&s, &p) in step.iter().zip(&place) {
                        let back = self.two(Two::Mul, p, out)?;
                        left.push(self.two(Two::Sub, s, back)?);
                    }
                    let sum = self.dot(&left, &left)?;
                    lengths.push(self.two(Two::Mul, sum, square)?);
                }
            }
        } else if let Some(steps) = &steps {
            let sizes = [size(self, 0)?, size(self, 1)?];
            for step in steps {
                let mut texels = Vec::new();
                for (&s, n) in step.iter().zip(sizes) {
                    texels.push(self.two(Two::Mul, s, n)?);
                }
                lengths.push(self.dot(&texels, &texels)?);
            }
        }
        let level = match (given, &lengths[..]) {
            (Some(level), _) => level,
            (_, &[x, y]) => {
                let most = self.two(Two::Max, x, y)?;
                // Where nothing changes the logarithm would have no end.
                let least = self.float(1e-9)?;
                let most = self.two(Two::Max, most, least)?;
                let twice = self.one(One::Log2, most)?;
                let half = self.float(0.5)?;
                let level = self.two(Two::Mul, twice, half)?;
                match bias {
                    Some(b) => self.two(Two::Add, level, b)?,
                    None => level,
                }
            }
            _ => return Err("a level without slopes"),
        };
        let to = self.fresh(4)?;
        self.emit(Op::Sample {
            to,
            texture,
            at: [place[0], place[1]],
            deep: place.get(2).copied(),
            level: Some(level),
        })?;
        Ok((to..to + 4).collect())
    }

    fn length(&mut self, v: &[Reg]) -> Done<Reg> {
        let d = self.dot(v, v)?;
        self.one(One::Sqrt, d)
    }
}

/// Kept with the decorations, which are smaller numbers: the type of each
/// value.
const MADE_AS: u32 = u32::MAX;

/// A name as SPIR-V writes it: bytes, then zeros to a whole word.
fn name(s: &str) -> Box<[u32]> {
    let mut b = s.as_bytes().to_vec();
    b.resize(s.len() / 4 * 4 + 4, 0);
    b.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}
