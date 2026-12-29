// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The programs of `gen7_eu.rs` in this card's instructions.
//!
//! The units of both cards do the same with the same registers; the fields
//! of an instruction lie elsewhere (volume 7, "EU Instruction Format"; the
//! older card's volume 4 part 3). Each form the compiler makes was looked up
//! there. Anything else is refused: a program that means something else here
//! could hang the engine.
use super::Done;

const JUMP: u32 = 0x20;
const SEND: u32 = 0x31;
const MATH: u32 = 0x38;

// Who a message goes to.
const SAMPLER: u32 = 2;
const RENDER: u32 = 5;
const VERTICES: u32 = 6;

/// Eight numbers beside each other.
const EIGHT: u32 = 0x8d;
/// A register file for an instruction's own number.
const NUMBER: u32 = 3;
const GENERAL: u32 = 1;
/// Registers for messages, which this card has not.
const MESSAGES: u32 = 2;

/// Instructions with one source, and with two. All have the same number and
/// meaning on both cards.
const ONE: [u32; 3] = [0x01, 0x04, 0x45];
const TWO: [u32; 11] = [
    0x02, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0c, 0x10, 0x40, 0x41, 0x5a,
];

/// A program of whole instructions, and zeros after it.
pub(super) fn recode(words: &mut [u32]) -> Done {
    let (all, rest) = words.as_chunks_mut::<4>();
    if !rest.is_empty() {
        return Err("half an instruction");
    }
    for w in all.iter_mut().filter(|w| **w != [0; 4]) {
        *w = instruction(*w)?;
    }
    Ok(())
}

fn instruction([op, kinds, from, last]: [u32; 4]) -> Done<[u32; 4]> {
    const NO: &str = "an instruction this card may not know";
    let code = op & 127;
    // What stays 0: bits 7, 8 (sixteen bytes at a time), 10 and 11 (hazards
    // left to the program), 12 to 15 (other quarters), 28 to 31.
    if op & (1 << 7 | 1 << 8 | 0xfc << 8 | 0xf << 28) != 0 {
        return Err(NO);
    }
    let [to, kind_to, a, kind_a, b, kind_b] =
        [(0, 3), (2, 7), (5, 3), (7, 7), (10, 3), (12, 7)].map(|(at, m)| kinds >> at & m);
    // Bit 15 is another half of a quarter, bit 31 an address from a
    // register; so is bit 15 of a source.
    if kinds & (1 << 15 | 1 << 31) != 0 || from & (1 << 15 | 0xf8 << 24) != 0 {
        return Err(NO);
    }
    let far = b == GENERAL && last & (1 << 15 | 0xfe << 24) != 0;
    if far || a == NUMBER && from & 0x1ff_ffff != 0 {
        return Err(NO);
    }
    if [to, a, b].contains(&MESSAGES) {
        return Err(NO);
    }
    // For and, or, xor and not a sign means every bit turned round here,
    // another thing than there ("Source Modifier").
    let sign = |v: u32| v >> 13 & 3 != 0;
    if (0x04..=0x07).contains(&code) && (sign(from) || b == GENERAL && sign(last)) {
        return Err(NO);
    }
    // "Function Control": of one number, of two.
    let one = match (code, op >> 24 & 15) {
        (MATH, 1..=7) => true,
        (MATH, 9 | 10 | 12 | 13) => false,
        (MATH, _) => return Err(NO),
        _ => ONE.contains(&code),
    };
    // Only the last may be a number.
    if a == NUMBER && !one {
        return Err(NO);
    }
    let (mut op, mut from, mut last) = (op, from, last);
    let mut kind_b = kind_b;
    match code {
        // Who is not there is the null register, of the first one's kind
        // ("Non-present Operands").
        _ if one => {
            if (b, kind_b) != (0, kind_a) || a != NUMBER && last != 0 {
                return Err(NO);
            }
        }
        // Counted in bytes here, in halves of an instruction there; both
        // from the next one on.
        JUMP => {
            if (b, kind_b) != (NUMBER, 1) || op >> 21 & 7 != 0 || op & 1 << 9 == 0 {
                return Err(NO);
            }
            if last % 2 != 0 {
                return Err("a jump into an instruction");
            }
            last = (last as i32).checked_mul(8).ok_or("a jump this long")? as u32;
        }
        SEND => {
            // From the beginning of a register on, all of it.
            if (b, kind_b) != (NUMBER, 1) || a != GENERAL || from & !(255 << 5) != EIGHT << 16 {
                return Err(NO);
            }
            last = message(op >> 24 & 15, last)?;
            // How it is read and the second one's kind are not asked for;
            // those bits are the upper half of the message's second word
            // here ("send / sendc" in "Instruction Format for Specific
            // Instructions"), which has nothing in it.
            (from, kind_b) = (from & 255 << 5, 0);
        }
        // Flags and other registers of the unit are never the second.
        _ if (code == MATH || TWO.contains(&code)) && b != 0 => {}
        _ => return Err(NO),
    }
    // Everybody takes part, whoever is lit.
    let whoever = op >> 9 & 1;
    op &= !(1 << 9);
    Ok([
        op,
        // Which flag: bits 25 and 26 of the first source there.
        kinds & 0xffff_0000
            | kind_a << 11
            | a << 9
            | kind_to << 5
            | to << 3
            | whoever << 2
            | from >> 25 & 3,
        kind_b << 27 | b << 25 | from & 0x1ff_ffff,
        last,
    ])
}

/// What a message asks for: its bits, but for those that say how long it
/// and the answer are (28:25, 24:20), and that it is the last (31).
fn message(whom: u32, what: u32) -> Done<u32> {
    // Bits 29 and 30 are nobody's.
    let ask = what & (3 << 29 | 0xf_ffff);
    let known = match whom {
        // Eight pixels: `sample_l`, `ld`. The same bits on both.
        SAMPLER => ask & !0xfff == 1 << 17 | 2 << 12 || ask & !0xff == 1 << 17 | 7 << 12,
        // Eight pixels' colors, the last there are; with a header or not.
        RENDER => ask & !(1 << 19) == 12 << 14 | 1 << 12 | 4 << 8,
        // URB_WRITE_HWORD for two vertices beside each other, with its
        // header. That they are is bit 14 there, bit 15 here.
        // One to eight registers after the header.
        VERTICES if ask == 1 << 19 | 1 << 14 && (2..=9).contains(&(what >> 25 & 15)) => {
            return Ok(what ^ 1 << 14 ^ 1 << 15);
        }
        _ => false,
    };
    known
        .then_some(what)
        .ok_or("a message this card may not know")
}
