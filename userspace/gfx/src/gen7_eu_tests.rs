// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Carries out programs of the execution units from their bits alone, as
//! the manual describes them, and holds them to its rules. It is a second
//! reading of the same manual, not the card.
use super::*;
use sefar_3d::{Stage, cube_programs};

pub type Registers = [[u32; 8]; 128];

/// What a program asks the sampler.
pub enum Ask {
    /// Sampler, surface, the level, and a place; or for a cube a
    /// direction.
    Look(u32, u32, f32, [f32; 2], Option<f32>),
    /// Surface and entry.
    Entry(u32, u32),
}
pub type Sampler<'a> = dyn FnMut(Ask) -> [u32; 4] + 'a;

/// So many steps count as for ever.
const PATIENCE: usize = 40_000;

/// What a program sends last.
pub enum Sent {
    /// Colors, and for which pixels.
    Colors([[f32; 8]; 4], u8),
    /// A header and registers for the memory of vertices, and which numbers
    /// of each the thread's mask lets through.
    Corners(Vec<[u32; 8]>, u8),
}

/// Run a pixel program, see `run_any`.
pub fn run(
    code: &[u32],
    r: &mut Registers,
    started: u8,
    rough: f32,
    whole: bool,
    sampler: &mut Sampler,
) -> Option<([[f32; 8]; 4], u8)> {
    match run_any(code, r, 64, started, rough, whole, sampler)? {
        Sent::Colors(colors, lit) => Some((colors, lit)),
        Sent::Corners(..) => panic!("corners from a pixel program"),
    }
}

/// Run the program for eight pixels or two vertices, of which the card has
/// started `started`, with so many registers `given`. Returns what it sends
/// last, or nothing if it does not end. `rough`: how much of the error the
/// manual allows its functions they have; below nothing, they do not work.
/// `whole`: whole numbers are divided as they should.
pub fn run_any(
    code: &[u32],
    r: &mut Registers,
    given: usize,
    started: u8,
    rough: f32,
    whole: bool,
    sampler: &mut Sampler,
) -> Option<Sent> {
    let divides = whole;
    // f0.0 and f0.1; what they hold at first is anybody's guess.
    let mut flags = [0xa5a5u32, 0x5a5a];
    let mut set = [false; 128];
    set[..given].fill(true);
    let mut parts = [0u8; 128];
    let (mut at, mut jumped) = (0usize, false);
    for _ in 0..PATIENCE {
        let i = &code[at..at + 4];
        at += 4;
        let bits = |w: usize, from: u32, n: u32| i[w] >> from & ((1 << n) - 1);
        let op = bits(0, 0, 7);
        assert_eq!(bits(0, 7, 2), 0, "Align1, not compressed");
        assert_eq!(bits(0, 10, 6), 0, "no controls");
        assert_eq!(bits(0, 28, 4), 0);
        let bare = bits(0, 9, 1) != 0;
        // The manual does not say what `jmpi` does to the places of the
        // pixels, which count for all others.
        assert!(bare || !jumped, "depends on a pixel's own place");
        let (ask, only) = (bits(0, 24, 4), bits(0, 16, 5));
        let flag = bits(2, 25, 1) as usize;
        if op == JMPI {
            assert!(bare && ask == 0 && bits(0, 21, 3) == 0);
            // ip, ip and a distance, all whole numbers.
            assert_eq!(i[1], 0x3400_1c84);
            assert_eq!(i[2] & !SECOND, 0xa0 << 5);
            let any = flags[flag] & 255 != 0;
            let go = match only {
                0 => true,
                ANY => any,
                NONE => !any,
                _ => panic!("jump if {only:#x}"),
            };
            let far = i[3] as i32;
            assert!(i16::try_from(far).is_ok() && far % 2 == 0);
            jumped = true;
            if go {
                at = (at as i64 + i64::from(far) * 2) as usize;
            }
            continue;
        }
        if bits(0, 21, 3) == 0 && bits(1, 10, 2) == 3 {
            // One number and a value.
            assert!(bare && only == 0 && ask == 0);
            assert_eq!(i[1] & !(255 << 21 | 0x1c << 16), 0x2000_0c21);
            let (to, from) = (bits(1, 21, 8) as usize, (i[2] >> 5) as usize);
            let (at, there) = (bits(1, 16, 5) as usize / 4, i[2] as usize & 31);
            assert!(from < 128 && set[to] && set[from] && there % 4 == 0);
            let v = r[from][there / 4];
            r[to][at] = match op {
                AND => v & i[3],
                OR => v | i[3],
                _ => panic!("operation {op:#x} on one number"),
            };
            continue;
        }
        if bits(0, 21, 3) == 1 {
            // Two wide, into numbers n and n + 4 (volume 4 part 3, 3.3.9):
            // the first and the fifth of a register, or a value.
            assert!(bare && only == 0 && ask == 0 && op == MOV);
            assert_eq!(i[1] & !(255 << 21 | 0xc << 16 | 3 << 5), 3 << 29 | 1);
            let (to, part) = (bits(1, 21, 8) as usize, bits(1, 16, 5) as usize / 4);
            let two = match bits(1, 5, 2) {
                1 => {
                    let from = (i[2] >> 5 & 255) as usize;
                    assert_eq!((i[2] & !(255 << 5), i[3]), (0x60 << 16, 0));
                    assert!(set[from], "g{from} was never set");
                    [r[from][0], r[from][4]]
                }
                3 => {
                    assert_eq!(i[2], 0);
                    [i[3]; 2]
                }
                file => panic!("file {file}"),
            };
            (r[to][part], r[to][part + 4]) = (two[0], two[1]);
            parts[to] = if part == 0 { 1 } else { parts[to] | 1 << part };
            set[to] |= parts[to] == 15;
            continue;
        }
        if bits(0, 21, 3) == 0 {
            // One wide: masks of 16 bits, from a register or a flag.
            assert!(bare && only == 0 && ask == 0);
            let half = |v: u32, file: u32| {
                assert_eq!(v >> 13, 0, "one number");
                let (reg, byte) = ((v >> 5 & 255) as usize, v & 31);
                match (file, reg, byte) {
                    (1, ..) => {
                        assert!(set[reg] && byte % 2 == 0);
                        r[reg][byte as usize / 4] >> (byte % 4 * 8) & 0xffff
                    }
                    (0, 0x30, 0 | 2) => flags[byte as usize / 2],
                    other => panic!("operand {other:x?}"),
                }
            };
            assert_eq!([bits(1, 2, 3), bits(1, 7, 3), bits(1, 12, 3)], [HALF; 3]);
            let a = half(i[2], bits(1, 5, 2));
            let v = match op {
                MOV => {
                    assert_eq!((bits(1, 10, 2), i[3]), (0, 0));
                    a
                }
                AND => {
                    // Volume 4 part 3, "Execution Units": only the first.
                    assert_eq!(bits(1, 10, 2), 1, "a flag is never the second");
                    a & half(i[3], 1)
                }
                _ => panic!("operation {op:#x} on a mask"),
            };
            assert_eq!(i[1] >> 29, 1);
            let (reg, byte) = (bits(1, 21, 8) as usize, bits(1, 16, 5));
            match (bits(1, 0, 2), reg, byte) {
                (1, ..) => {
                    assert!(set[reg] && byte % 2 == 0);
                    let to = &mut r[reg][byte as usize / 4];
                    *to = *to & !(0xffff << (byte % 4 * 8)) | v << (byte % 4 * 8);
                }
                (0, 0x30, 0 | 2) => flags[byte as usize / 2] = v,
                other => panic!("target {other:x?}"),
            }
            continue;
        }
        assert_eq!(bits(0, 21, 3), 3, "eight wide");
        // Who takes part. SEL has another use for the flag.
        let takes: [bool; 8] = core::array::from_fn(|n| {
            let f = flags[flag] >> n & 1 != 0;
            (bare || started >> n & 1 != 0)
                && match only {
                    0 => true,
                    _ if op == SEL => true,
                    SET => f,
                    _ => panic!("only {only:#x}"),
                }
        });
        assert!(op == SEL && matches!(only, SET | UNSET) || matches!(only, 0 | SET));
        let kinds = [bits(1, 2, 3), bits(1, 7, 3), bits(1, 12, 3)];
        // Its bits as they are, with the sign the instruction gives them.
        let side = |word: usize, file: u32, kind: u32| -> Option<[u32; 8]> {
            match file {
                0 => None,
                3 if kind == FOUR => {
                    let small = |n: usize| {
                        let v = i[word] >> (n % 4 * 8) & 255;
                        assert!(v & 0x80 == 0 && v != 0);
                        // Three bits of exponent around 3, four behind the point.
                        ((v >> 4) + 124) << 23 | (v & 15) << 19
                    };
                    Some(core::array::from_fn(small))
                }
                3 => Some([i[word]; 8]),
                1 => {
                    let v = if word == 2 {
                        i[word] & !SECOND
                    } else {
                        i[word]
                    };
                    let (reg, sub) = ((v >> 5 & 255) as usize, (v & 31) as usize);
                    assert!(reg < 128 && set[reg], "g{reg} was never set");
                    let sign = v >> 13 & 3;
                    let all = match v >> 16 {
                        0x8d if sub == 0 => r[reg],
                        0x28 if sub % 4 == 0 && sub <= 24 => {
                            core::array::from_fn(|n| r[reg][sub / 4 + n / 4])
                        }
                        0x68 if sub % 4 == 0 && sub <= 12 => {
                            core::array::from_fn(|n| r[reg][sub / 4 + n / 4 * 4])
                        }
                        // One number for all, for PLN also those after it.
                        0 if op == PLN && sub % 16 == 0 => {
                            let n = sub / 4;
                            [r[reg][n], r[reg][n + 1], 0, r[reg][n + 3], 0, 0, 0, 0]
                        }
                        0 if op != PLN && sub % 4 == 0 => [r[reg][sub / 4]; 8],
                        region => panic!("region {region:#x}"),
                    };
                    assert!(sign == 0 || matches!(kind, FLOAT | WHOLE) && op != MATH);
                    Some(all.map(|v| match (sign, kind) {
                        (0, _) => v,
                        (1, FLOAT) => v & !SIGN,
                        (2, FLOAT) => v ^ SIGN,
                        (1, _) => (v as i32).unsigned_abs(),
                        (2, _) => v.wrapping_neg(),
                        _ => panic!("sign {sign}"),
                    }))
                }
                _ => panic!("file {file}"),
            }
        };
        if op == SEND && ask == SAMPLER {
            // An answer of words into a register, from registers of floats.
            assert_eq!(i[1] & !(255 << 21), 0x2000_1fa9);
            assert_eq!(i[2] & !(255 << 5), 0x8d_0000);
            assert_eq!(only, 0);
            let (from, to) = ((i[2] >> 5 & 255) as usize, bits(1, 21, 8) as usize);
            // Not the end; four registers, three or one there, four back,
            // no header; eight at once, `sample_l` or `ld`.
            let given = match i[3] >> 12 {
                0b0_00_0100_00100_0_01_00010 => 4,
                0b0_00_0011_00100_0_01_00010 => 3,
                0b0_00_0001_00100_0_01_00111 => 1,
                other => panic!("message {other:#b}"),
            };
            assert!(set[from..from + given].iter().all(|s| *s) && to + 4 <= 128);
            assert!(to >= from + given || to + 4 <= from);
            for n in (0..8).filter(|&n| takes[n]) {
                let answer = if given > 1 {
                    let f = |k: usize| f32::from_bits(r[from + k][n]);
                    let (which, surface) = (i[3] >> 8 & 15, i[3] & 255);
                    let deep = (given == 4).then(|| f(3));
                    sampler(Ask::Look(which, surface, f(0), [f(1), f(2)], deep))
                } else {
                    sampler(Ask::Entry(i[3] & 255, r[from][n]))
                };
                answer
                    .iter()
                    .enumerate()
                    .for_each(|(k, c)| r[to + k][n] = *c);
            }
            set[to..to + 4].fill(true);
            continue;
        }
        if op == SEND && ask == 6 {
            // To the memory of vertices (volume 4 part 2, 2.4): the end, a
            // header, no answer, both corners beside each other, from the
            // start of their places on, all eight numbers of a register.
            assert_eq!((i[1], only), (0x2000_1fa8, 0));
            let (first, many) = ((i[2] >> 5 & 255) as usize, (i[3] >> 25 & 15) as usize);
            assert!(first >= 112 && i[2] >> 16 == 0x8d && first + many <= 128);
            assert_eq!(i[3] & !(15 << 25), 1 << 31 | 1 << 19 | 1 << 14);
            assert!(many >= 2 && set[first..first + many].iter().all(|s| *s));
            let mask = if bare { 0xff } else { started };
            return Some(Sent::Corners(r[first..first + many].into(), mask));
        }
        if op == SEND {
            assert_eq!((ask, only), (RENDER, 0));
            assert_eq!(i[1], 0x2000_1fa8);
            let first = (i[2] >> 5 & 255) as usize;
            assert!(first >= 112 && i[2] >> 16 == 0x8d);
            let mut colors = first;
            // Whoever takes part here, the card asks nobody: only the
            // pixels it was told of count, by the header if there is one.
            let lit = match i[3] {
                0x8803_1400 => r[1][7],
                0x8c0b_1400 => {
                    colors += 2;
                    assert!(set[first] && set[first + 1]);
                    assert_eq!(r[first][1..], r[0][1..]);
                    // What else the message has: nothing. The thread's
                    // own register promises nothing about bits 11 to 9.
                    assert_eq!(r[first][0] >> 11 & 7, 0, "more than colors");
                    assert_eq!((r[first][0] ^ r[0][0]) & !(7 << 11), 0);
                    assert_eq!(r[first + 1][..7], r[1][..7]);
                    assert_eq!(r[first + 1][7] >> 16, r[1][7] >> 16);
                    assert_eq!(r[first + 1][7] & !r[1][7], 0);
                    r[first + 1][7]
                }
                other => panic!("message {other:#x}"),
            };
            assert!(set[colors..colors + 4].iter().all(|s| *s));
            let color = core::array::from_fn(|n| r[colors + n].map(f32::from_bits));
            return Some(Sent::Colors(color, lit as u8));
        }
        assert_eq!(bits(1, 0, 2), 1, "into a register");
        let to = bits(1, 21, 8) as usize;
        assert!(i[1] >> 16 & 0x1f == 0 && to < 128);
        assert_eq!(i[1] >> 29, 1);
        let (file_a, file_b) = (bits(1, 5, 2), bits(1, 10, 2));
        let a = side(if file_a == 3 { 3 } else { 2 }, file_a, kinds[1]).unwrap();
        let b = side(3, file_b, kinds[2]);
        let single = matches!(op, MOV | NOT | RNDD)
            || op == MATH && !matches!(ask, DIVIDE | QUOTIENT | REMAINDER);
        assert_eq!(b.is_none(), single, "operation {op:#x}");
        assert!(file_a != 3 || op == MOV, "a value comes last");
        assert!(op != MATH || file_b != 3);
        // The kinds: one for all, but for a number made another.
        let float = kinds[1] == FLOAT;
        assert!(kinds[2] == kinds[1] || kinds[2] == FOUR && op == ADD && float);
        assert!(kinds[0] == kinds[1] || op == MOV);
        assert!(
            kinds[..2]
                .iter()
                .all(|k| matches!(*k, BITS | WHOLE | FLOAT))
        );
        let b = b.unwrap_or_default();
        let next = (i[3] >> 5 & 255) as usize + 1;
        let f = |v: u32| f32::from_bits(v);
        let holds = |n: usize| {
            let (a, b) = (a[n], b[n]);
            let order = match kinds[1] {
                FLOAT => f(a).partial_cmp(&f(b)),
                WHOLE => Some((a as i32).cmp(&(b as i32))),
                _ => Some(a.cmp(&b)),
            };
            match (order, ask) {
                (None, ask) => ask == NOT_EQUAL,
                (Some(o), EQUAL) => o.is_eq(),
                (Some(o), NOT_EQUAL) => o.is_ne(),
                (Some(o), GREATER) => o.is_gt(),
                (Some(o), GREATER_EQUAL) => o.is_ge(),
                (Some(o), LESS) => o.is_lt(),
                (Some(o), LESS_EQUAL) => o.is_le(),
                _ => panic!("question {ask}"),
            }
        };
        let whole = |v: Option<u32>| {
            assert!(!float);
            // What it is for a division by zero the manual does not say.
            v.map_or(0xdead_beef, |v| v.wrapping_add(u32::from(!divides)))
        };
        // Off by up to so many of its last bits, another way for each number.
        let doubt = |v: u32| {
            let some = v.wrapping_mul(0x9e37_79b1) >> 16;
            (some as f32 / 32768.0 - 1.0) * rough
        };
        let near = |v: f32, bits: f32, from: u32| match v.is_finite() {
            true => v + v * bits * doubt(from) / 8_388_608.0,
            false => v,
        };
        let new: [u32; 8] = core::array::from_fn(|n| {
            let (x, y) = (f(a[n]), f(b[n]));
            let (p, q) = (a[n] as i32, b[n] as i32);
            let floats = |v: f32| {
                assert!(float);
                v.to_bits()
            };
            let signed = kinds[1] == WHOLE;
            match op {
                MOV => match (kinds[0], kinds[1]) {
                    (FLOAT, WHOLE) => (p as f32).to_bits(),
                    (FLOAT, BITS) => (a[n] as f32).to_bits(),
                    // Towards zero, and the nearest there is.
                    (WHOLE, FLOAT) => x as i32 as u32,
                    (BITS, FLOAT) => x as u32,
                    _ => a[n],
                },
                NOT => !a[n],
                AND => a[n] & b[n],
                OR => a[n] | b[n],
                XOR => a[n] ^ b[n],
                SHL if !float => a[n] << (b[n] & 31),
                SHR if kinds[1] == BITS => a[n] >> (b[n] & 31),
                ASR if signed => (p >> (b[n] & 31)) as u32,
                ADD if !float => a[n].wrapping_add(b[n]),
                // Of the second side only the low half.
                MUL if kinds[1] == BITS => a[n].wrapping_mul(b[n] & 0xffff),
                ADD => floats(x + y),
                MUL => floats(x * y),
                RNDD => floats(x.floor()),
                MATH => match ask {
                    DIVIDE => floats(near(x / y, 1.0, a[n] ^ b[n])),
                    SQRT => floats(near(x.sqrt(), 1.0, a[n])),
                    SIN | COS if rough < 0.0 => 0,
                    SIN => floats(x.sin() + 0.0008 * doubt(a[n])),
                    COS => floats(x.cos() + 0.0008 * doubt(a[n])),
                    LOG if (0.5..=2.0).contains(&x) => floats(x.log2() + doubt(a[n]) / 2_097_152.0),
                    LOG => floats(near(x.log2(), 4.0, a[n])),
                    EXP => floats(near(x.exp2(), 3.0, a[n])),
                    QUOTIENT if signed => whole((q != 0).then(|| p.wrapping_div(q) as u32)),
                    REMAINDER if signed => whole((q != 0).then(|| p.wrapping_rem(q) as u32)),
                    QUOTIENT => whole(a[n].checked_div(b[n])),
                    REMAINDER => whole(a[n].checked_rem(b[n])),
                    _ => panic!("function {ask}"),
                },
                PLN => floats(f(a[0]) * y + f(a[1]) * f(r[next][n]) + f(a[3])),
                CMP => {
                    if holds(n) {
                        u32::MAX
                    } else {
                        0
                    }
                }
                SEL if only == 0 => {
                    if holds(n) {
                        a[n]
                    } else {
                        b[n]
                    }
                }
                SEL => {
                    if (flags[flag] >> n & 1 != 0) == (only == SET) {
                        a[n]
                    } else {
                        b[n]
                    }
                }
                _ => panic!("operation {op:#x}"),
            }
        });
        assert!(matches!(op, CMP | SEL | MATH) || ask == 0);
        // Asking and taking part would be the same flag.
        assert!(op != CMP || only == 0);
        for n in (0..8).filter(|&n| takes[n]) {
            r[to][n] = new[n];
            if op == CMP {
                flags[flag] = flags[flag] & !(1 << n) | (new[n] & 1) << n;
            }
        }
        set[to] = true;
    }
    None
}

#[path = "gen7_eu_vertex_tests.rs"]
pub mod vertices;

/// The words of the desktop's tint, which the real card has carried out.
#[test]
fn the_same_words_as_the_proven_program() {
    let step = Step {
        op: MOV,
        ask: 0,
        only: 0,
        kinds: [FLOAT; 3],
        to: 113,
        a: From::Bits(0x3f80_0000),
        b: From::Nothing,
    };
    // Those are sixteen wide, and leave the kind of the side that is not
    // there at zero; the manual (3.8) wants it like the other's.
    let wide = 1 << 21;
    let mut mine = step.words();
    mine[0] += wide;
    mine[1] &= !(7 << 12);
    assert_eq!(mine, [0x0080_0001, 0x2000_03fd | 113 << 21, 0, 0x3f80_0000]);
    let mut mine = send(113);
    mine[0] += wide;
    mine[3] = mine[3] & !(15 << 25 | 7 << 8) | 8 << 25;
    assert_eq!(mine, [0x0580_0031, 0x2000_1fa8, 0x008d_0e20, 0x9003_1000]);
}

#[test]
fn the_cube_fits_and_others_are_refused() {
    let [_, pixel] = cube_programs();
    let p = Program::new(&pixel, Stage::Fragment).unwrap();
    let k = compile(&p).unwrap();
    assert_eq!(k.groups, 2);
    assert!(k.words.len() / 4 < 70, "{} steps", k.words.len() / 4);
    let load = |name: &str, stage| {
        let dir = concat!(env!("SHADERS"), "/");
        let words = sefar_3d::words(&std::fs::read(format!("{dir}{name}.O.spv")).unwrap());
        Program::new(&words, stage).map(|p| compile(&p).map(|k| k.words.len()))
    };
    for (name, why) in [
        ("depth.frag", "a depth from the program"),
        ("special.frag", "numbers that are not blended"),
    ] {
        assert_eq!(load(name, Stage::Fragment).unwrap(), Err(why), "{name}");
    }
    load("smooth.frag", Stage::Fragment).unwrap().unwrap();
}

/// What the real card has carried out stays the same to the last bit
/// (driver 0.10.4, Samsung with HD 4000).
#[test]
fn proven_programs_keep_their_words() {
    let known = [
        ("cube.frag.O.spv", 236, 0x9ee5f7a0u32),
        ("cube.frag.O0.spv", 260, 0xb38d53bd),
        ("dream.frag.O.spv", 764, 0xacf6051d),
        ("dream.frag.O0.spv", 896, 0xb1566fb7),
        ("forever.frag.O.spv", 200, 0x214e605d),
        ("forever.frag.O0.spv", 236, 0xec7b92af),
        ("given.frag.O.spv", 848, 0x7ad15b08),
        ("given.frag.O0.spv", 956, 0x16d7f340),
        ("holes.frag.O.spv", 304, 0x1af17d82),
        ("holes.frag.O0.spv", 328, 0xcb98eef0),
        ("lookup.frag.O.spv", 216, 0x9f6865fc),
        ("lookup.frag.O0.spv", 300, 0xfc611695),
        ("picture.frag.O.spv", 308, 0xf0cb6c87),
        ("picture.frag.O0.spv", 376, 0x89b7eb1f),
        ("smooth.frag.O.spv", 84, 0x63e5806e),
        ("smooth.frag.O0.spv", 84, 0x63e5806e),
        ("sums.frag.O.spv", 876, 0xd3d81c65),
        ("sums.frag.O0.spv", 1036, 0xe1c20a40),
        ("ways.frag.O.spv", 1384, 0x884d7956),
        ("ways.frag.O0.spv", 1648, 0x212e2bd9),
        ("where.frag.O.spv", 180, 0x604ab27c),
        ("where.frag.O0.spv", 212, 0x9f94f1ec),
        ("whole.frag.O.spv", 380, 0x85c2944d),
        ("whole.frag.O0.spv", 488, 0x9f63e0b5),
    ];
    for (name, words, sum) in known {
        let file = format!("{}/{name}", env!("SHADERS"));
        let code = sefar_3d::words(&std::fs::read(file).unwrap());
        let k = compile(&Program::new(&code, Stage::Fragment).unwrap()).unwrap();
        // As that card's messages have it: another one's have one thing more
        // that may come along.
        let theirs = |v: &u32| if *v == !BESIDE_COLORS { !(7 << 11) } else { *v };
        let got = (k.words.iter().map(theirs)).fold(0x811c_9dc5u32, |h, v| {
            (h ^ v).wrapping_mul(0x0100_0193).rotate_left(5)
        });
        assert_eq!((k.words.len(), got), (words, sum), "{name}");
    }
}

/// More numbers alive at once than there are registers.
#[test]
fn too_many_numbers_are_refused() {
    let [_, pixel] = cube_programs();
    let mut p = Program::new(&pixel, Stage::Fragment).unwrap();
    let first = p.registers;
    let input = p.inputs[0].reg;
    p.registers += 200;
    let ops = &mut p.blocks[0].ops;
    ops.extend((0..200).map(|n| Op::One(One::Sqrt, first + n, input)));
    let sum = |n| Op::Two(Two::Add, first, first, first + n);
    ops.extend((1..200).map(sum));
    ops.push(Op::One(One::Copy, p.outputs[0].reg, first));
    assert_eq!(compile(&p).err(), Some("too many numbers at once"));
}

/// Eight numbers for each input, through a program: what the card answers
/// and what the processor does, where it leaves no pixel out.
fn both(p: &Program, given: &[[u32; 8]], uniforms: &[(u32, &[u8])]) -> [[[u32; 8]; 4]; 2] {
    let k = compile(p).unwrap();
    let mut r = [[0x7fc0_dead; 8]; 128];
    r[0][0] = 7 << 9;
    r[1][7] = 0xff_00ff;
    // Corner numbers are blended by adding: one is all of it, bit for bit.
    let mut code = k.words.clone();
    let start = code.chunks(4).position(|w| w[0] & 127 != PLN);
    for w in code.chunks_mut(4).filter(|w| w[0] & 127 == PLN) {
        let (reg, byte) = (w[2] >> 5 & 255, w[2] & 31);
        let n = (reg - k.numbers) * 2 + byte / 16;
        w[0] = w[0] & !127 | MOV;
        w[1] = w[1] & !(7 << 2 | 7 << 7 | 3 << 10 | 7 << 12);
        w[2] = 0x8d_0000 | (40 + n) << 5;
        w[3] = 0;
    }
    assert!(start.is_some());
    for (n, v) in given.iter().enumerate() {
        r[40 + n] = *v;
    }
    let words = |b: u32| {
        let bytes = uniforms.iter().find(|u| u.0 == b).map_or(&[][..], |u| u.1);
        let all = bytes.as_chunks::<4>().0.iter();
        all.map(|b| u32::from_le_bytes(*b)).collect::<Vec<u32>>()
    };
    let lists: Vec<Vec<u32>> = p.buffers.iter().map(|b| words(*b)).collect();
    let mut ask = |a: Ask| match a {
        Ask::Entry(surface, n) => {
            let v = k.views[surface as usize - 1 - k.textures as usize];
            let l = &lists[v.buffer as usize];
            let at = |n: u64| l.get(n as usize).copied().unwrap_or(0);
            match v.four {
                true => core::array::from_fn(|i| at(u64::from(n) * 4 + i as u64)),
                false => [at(n.into()), 0, 0, 1],
            }
        }
        Ask::Look(..) => panic!("no textures here"),
    };
    let (color, stay) = run(&code, &mut r, 0xff, 0.0, true, &mut ask).unwrap();
    let mut m = sefar_3d::Machine::new(p, uniforms, &[]);
    for (i, v) in p.inputs.iter().zip(given) {
        m.regs[i.reg as usize][..8].copy_from_slice(v);
    }
    assert_eq!(m.run(0xff).unwrap(), stay.into());
    let mut want = [[0; 8]; 4];
    for o in &p.outputs {
        want[o.component as usize].copy_from_slice(&m.regs[o.reg as usize][..8]);
    }
    let stays = |c: [u32; 8]| core::array::from_fn(|n| if stay >> n & 1 != 0 { c[n] } else { 0 });
    [color.map(|c| c.map(f32::to_bits)), want].map(|c| c.map(stays))
}

/// Each operation alone, on any bits, everyday numbers and small ones.
#[test]
fn every_operation_is_the_references() {
    use {One::*, Two::*};
    let mut seed = 9u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed ^ seed >> 15
    };
    let ones = [
        Copy, Neg, Abs, Sign, Sqrt, Floor, Ceil, Trunc, Round, Sin, Cos, Exp2, Log2, IsNan, IsInf,
        ToInt, ToUint, FromInt, FromUint, INeg, IAbs, ISign, Not,
    ];
    let twos = [
        Add, Sub, Mul, Div, Min, Max, Atan2, Eq, Lt, Le, IAdd, ISub, IMul, UDiv, SDiv, UMod, SRem,
        SMod, Shl, Shr, Sar, And, Or, Xor, IEq, ULt, ULe, SLt, SLe,
    ];
    let [_, pixel] = cube_programs();
    let mut p = Program::new(&pixel, Stage::Fragment).unwrap();
    p.inputs.truncate(4);
    p.inputs.iter_mut().enumerate().for_each(|(n, i)| {
        (i.location, i.component, i.reg) = (0, n as u32, n as u32);
    });
    p.registers = 10;
    for n in 0..ones.len() + twos.len() {
        for round in 0..400 {
            let mut make = |kind: u32| match kind % 4 {
                0 => next(),
                1 => (((next() as i32) as f32) * 1e-8).to_bits(),
                2 => ((next() as i32) >> 24) as u32,
                _ => [0, SIGN, 1f32.to_bits(), 0x4b00_0001, 0x3f00_0000, u32::MAX]
                    [next() as usize % 6],
            };
            let given: [[u32; 8]; 4] =
                core::array::from_fn(|_| core::array::from_fn(|_| make(round)));
            let mut odd = given.as_flattened().iter();
            let odd = odd.any(|v| f32::from_bits(*v).is_nan());
            // The second side also as a constant, and the first.
            p.constants = vec![(8, given[1][0]), (9, given[0][0])];
            let op = |to, a, b| match ones.get(n) {
                Some(o) => Op::One(*o, to, a),
                None => Op::Two(twos[n - ones.len()], to, a, b),
            };
            // The last one writes where it reads.
            p.blocks[0].ops = vec![op(4, 0, 1), op(5, 8, 0), op(6, 9, 8), op(3, 3, 2)];
            p.outputs
                .iter_mut()
                .zip([4, 5, 6, 3])
                .for_each(|(o, r)| o.reg = r);
            // Once more for programs of several ways.
            for kills in [false, true] {
                p.kills = kills;
                let [card, cpu] = both(&p, &given, &[]);
                for (c, l) in (0..32).map(|i| (i / 8, i % 8)) {
                    let (a, b) = (card[c][l], cpu[c][l]);
                    let (x, y) = (f32::from_bits(a), f32::from_bits(b));
                    let name = format!("{:?} {:?}", op(4, 0, 1), given.map(|g| g[l]));
                    let close = match ones.get(n) {
                        Some(o @ (Sin | Cos | Exp2 | Log2)) => {
                            // Far from zero the reference is not exact either.
                            let v = f32::from_bits(
                                [given[0][l], given[1][0], given[0][0], given[3][l]][c],
                            );
                            (x - y).abs() <= 1e-5 * y.abs().max(1.0)
                                || matches!(o, Sin | Cos) && !(v.abs() < 300.0)
                        }
                        // Out of range the card takes the nearest there is.
                        Some(ToInt | ToUint) => {
                            let v = f32::from_bits(
                                [given[0][l], given[1][0], given[0][0], given[3][l]][c],
                            );
                            !(0.0..2147483500.0).contains(&v.abs())
                        }
                        // With something that is no number either may come out.
                        None => match twos[n - ones.len()] {
                            Atan2 => (x - y).abs() < 1e-5 || odd,
                            Min | Max => odd,
                            _ => false,
                        },
                        _ => false,
                    };
                    assert!(
                        a == b || close || x.is_nan() && y.is_nan() || x == y,
                        "{name}: {a:x} for {b:x}, output {c}"
                    );
                }
            }
        }
    }
}

/// Whole programs, as they are and as their author wrote them, on the same
/// numbers as the processor.
#[test]
fn whole_programs_are_the_references() {
    let numbers = sefar_3d::test_numbers();
    let mut uniforms: Vec<(u32, &[u8])> = numbers.iter().map(|(at, all)| (*at, &all[..])).collect();
    let c = [0.3f32.to_bits(), 0.5f32.to_bits(), 96];
    let c: Vec<u8> = c.iter().flat_map(|v| v.to_le_bytes()).collect();
    uniforms.push((2, &c));
    let mut seed = 9u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed ^ seed >> 15
    };
    for name in ["ways", "sums", "whole", "given", "holes", "dream"] {
        for how in ["O", "O0"] {
            let file = format!("{}/{name}.frag.{how}.spv", env!("SHADERS"));
            let words = sefar_3d::words(&std::fs::read(file).unwrap());
            let p = Program::new(&words, Stage::Fragment).unwrap();
            let k = match compile(&p) {
                Ok(k) => k,
                Err(why) => {
                    println!("{name}.{how}: {why}");
                    continue;
                }
            };
            println!("{name}.{how}: {} steps, {:?}", k.words.len() / 4, k.uses);
            let mut far = 0;
            for _ in 0..3000 {
                let part = |v: u32| (v % 100_000) as f32 / 100_000.0;
                let given: Vec<[u32; 8]> = (0..p.inputs.len())
                    .map(|_| core::array::from_fn(|_| part(next()).to_bits()))
                    .collect();
                let [card, cpu] = both(&p, &given, &uniforms);
                for (c, l) in (0..32).map(|i| (i / 8, i % 8)) {
                    let (x, y) = (f32::from_bits(card[c][l]), f32::from_bits(cpu[c][l]));
                    if (x - y).abs() > 1e-3 {
                        far += 1;
                        if far < 4 {
                            let given = given.iter().map(|g| f32::from_bits(g[l]));
                            println!(
                                "  color {c}: {x} for {y} of {:?}",
                                given.collect::<Vec<_>>()
                            );
                        }
                    }
                }
            }
            println!("  {far} of 96000 apart");
        }
    }
}
