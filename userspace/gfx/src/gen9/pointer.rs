// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The pointer: a small picture the display lays over the screen, so that
//! moving it draws nothing.
//!
//! The firmware's setup knows no pointer (volume 12, "Display Buffer
//! Allocation ... prior to OS boot"), so ours brings its own part of the
//! display's buffer and its own watermark. The part is one no plane uses;
//! the picture keeps what it has. Before the pointer is trusted the card
//! must say that it shows it and that no pixels came too late.
use super::{Done, Io, copy::POINTER_AT};

// Volume 2c. One pipe is 0x1000 after the other.
const CTL: u32 = 0x7_0080;
const BASE: u32 = 0x7_0084;
const POS: u32 = 0x7_0088;
/// What the display really reads now.
const LIVE: u32 = 0x7_00ac;
/// Eight watermarks, then the one for changes.
const WATERMARK: u32 = 0x7_0140;
const WATERMARK_CHANGE: u32 = 0x7_0168;
/// Which blocks of the display's buffer: last << 16 | first.
const BUFFER: u32 = 0x7_017c;
/// The same of planes 1 to 3: 0x100 apart, from here.
const PLANE_BUFFER: u32 = 0x7_027c;
const PLANE_CTL: u32 = 0x7_0180;
const FRAMES: u32 = 0x7_0040;
/// Events of a pipe (0x10 apart): which are kept, and those that were.
const EVENTS_OFF: u32 = 0x4_4404;
const EVENTS: u32 = 0x4_4408;
/// Pixels came too late; the pointer's address leads nowhere.
const TOO_LATE: u32 = 1 << 31;
const NO_PAGE: u32 = 1 << 11;

/// 64 x 64, 32 bits with opacity.
const ON: u32 = 0x27;
/// The buffer has 892 blocks; volume 12 gives the pointer 32.
const BLOCKS: u32 = 892;
const OURS: u32 = 32;
/// One line of the pointer is 2 blocks. Volume 12 comes to at most 5 for
/// the monitors this driver knows; asking for more memory earlier is safe.
const EARLY: u32 = 1 << 31 | 1 << 14 | 16;
const FRAME_US: u64 = 100_000;

/// Take our pointer off the screen, also one a dead driver left there.
/// Returns whether there was one; it is gone from the next frame on.
pub fn hide(io: &mut impl Io) -> bool {
    let mut found = false;
    for pipe in 0..3 {
        let at = pipe * 0x1000;
        if io.reg(BASE + at) == POINTER_AT {
            io.write(CTL + at, 0);
            io.write(BASE + at, 0);
            // Events are forgotten again, as the firmware had it.
            let v = io.reg(EVENTS_OFF + pipe * 0x10);
            io.write(EVENTS_OFF + pipe * 0x10, v | TOO_LATE | NO_PAGE);
            let _ = frame(io, at);
            found = true;
        }
    }
    found
}

fn frame(io: &impl Io, at: u32) -> Done {
    let (count, start) = (io.reg(FRAMES + at), io.now());
    while io.reg(FRAMES + at) == count {
        if io.now().wrapping_sub(start) >= FRAME_US {
            return Err("the screen shows no new frames");
        }
        core::hint::spin_loop();
    }
    Ok(())
}

/// Blocks that no plane which is on uses, at one end of the buffer.
fn room(io: &impl Io) -> Done<u32> {
    let ends = [BLOCKS - OURS, 0];
    let free = |&first: &u32| {
        (0..9).all(|n| {
            let r = n / 3 * 0x1000 + n % 3 * 0x100;
            if io.reg(PLANE_CTL + r) >> 31 == 0 {
                return true;
            }
            let v = io.reg(PLANE_BUFFER + r);
            let (from, to) = (v & 0x3ff, v >> 16 & 0x3ff);
            from < to && to < BLOCKS && (to < first || from >= first + OURS)
        })
    };
    ends.into_iter()
        .find(free)
        .ok_or("the display's buffer has no room for a pointer")
}

/// Show the pointer with its top left corner at `x`, `y` of the picture.
/// The display takes a new place at its next frame; only the first call
/// waits. After an error the pointer is off.
pub fn show(io: &mut impl Io, pipe: u32, x: u32, y: u32) -> Done {
    let done = place(io, pipe, x, y);
    if done.is_err() {
        hide(io);
    }
    done
}

fn place(io: &mut impl Io, pipe: u32, x: u32, y: u32) -> Done {
    let (at, events) = (pipe * 0x1000, pipe * 0x10);
    let place = (y & 0xfff) << 16 | x & 0x1fff;
    let first = io.reg(BASE + at) != POINTER_AT;
    if first {
        if io.reg(CTL + at) & 0x3f != 0 {
            return Err("somebody else's pointer is on");
        }
        let blocks = room(io)?;
        let blocks = (blocks + OURS - 1) << 16 | blocks;
        io.write(BUFFER + at, blocks);
        io.write(WATERMARK + at, EARLY);
        for level in 1..8 {
            io.write(WATERMARK + at + level * 4, 0);
        }
        io.write(WATERMARK_CHANGE + at, 0);
        if io.reg(BUFFER + at) != blocks || io.reg(WATERMARK + at) != EARLY {
            return Err("the display does not take the pointer's buffer");
        }
        // Kept, not reported: the interrupt itself stays off.
        let v = io.reg(EVENTS_OFF + events);
        io.write(EVENTS_OFF + events, v & !(TOO_LATE | NO_PAGE));
        io.write(EVENTS + events, TOO_LATE | NO_PAGE);
        io.write(CTL + at, ON);
    }
    io.write(POS + at, place);
    // Writing the address makes the others count.
    io.write(BASE + at, POINTER_AT);
    if first {
        // The second frame is the first that had the pointer from its top.
        frame(io, at)?;
        frame(io, at)?;
        if io.reg(LIVE + at) != POINTER_AT {
            return Err("the display does not show the pointer");
        }
        io.say(format_args!(
            "pointer on: buffer {:#x} beside the picture's {:#x}, workaround 1142 {:#x} {:#x}",
            io.reg(BUFFER + at),
            io.reg(PLANE_BUFFER + at),
            io.reg(0x4_2080),
            io.reg(0x4_2084)
        ));
    }
    let bad = io.reg(EVENTS + events) & (TOO_LATE | NO_PAGE);
    if bad != 0 || io.reg(BASE + at) != POINTER_AT || io.reg(CTL + at) & 0x3f != ON {
        io.say(format_args!("pointer: events {:#x}", bad));
        return Err("the display has trouble with the pointer");
    }
    Ok(())
}
