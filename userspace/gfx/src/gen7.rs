// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The drawing engines of Intel's Ivy Bridge graphics (HD Graphics 4000):
//! the blitter copies, the render engine tints and fills. Any picture size
//! the engines can address. Written from Intel's Ivy Bridge PRM: volume 1
//! parts 2 (GGTT), 4 (blitter), 5 (rings), volume 2 (3D pipeline), 4 (EU).
//!
//! The driver owns the graphics address space above the CPU's window. What
//! the card can reach through it is decided by the kernel (VT-d): this
//! driver's pages, the banks of the picture, the firmware's memory. Each
//! job runs alone and is finished when the call returns.

#[cfg(test)]
extern crate alloc;
#[path = "gen7_apps.rs"]
pub mod apps;
#[path = "gen7_clock.rs"]
pub mod clock;
#[path = "gen7_eu.rs"]
mod eu;
#[path = "gen7_private.rs"]
pub mod private;
#[path = "gen7_put.rs"]
mod put;
#[path = "gen7_speed.rs"]
pub mod speed;
#[path = "gen7_threads.rs"]
pub mod threads;
#[path = "gen7_3d.rs"]
pub mod three;
#[path = "gen7_times.rs"]
mod times;
use threads::Crew;
use times::lap;
pub use times::{Stages, Step};

pub type Done<T = ()> = Result<T, &'static str>;

/// What the files that know no card ask of the driver of one.
const NAME: &str = "HD Graphics 4000";
/// In the header of a message with colors: that a second color, depths or a
/// mask come along (volume 4 part 1, "Render Target Write").
const BESIDE_COLORS: u32 = 7 << 11;
/// What only a build that asks for it does, until a real card has shown it.
struct Built {
    vertices: bool,
    together: bool,
    threads: bool,
    clock: bool,
    four: bool,
}
const BUILT: Built = Built {
    vertices: cfg!(test) || option_env!("SEFAR_GEN7_VERTICES").is_some(),
    together: cfg!(test) || option_env!("SEFAR_GEN7_TOGETHER").is_some(),
    threads: cfg!(test) || option_env!("SEFAR_GEN7_THREADS").is_some(),
    clock: cfg!(test) || option_env!("SEFAR_GEN7_CLOCK").is_some(),
    four: cfg!(test) && option_env!("SEFAR_NO_FOUR").is_none()
        || option_env!("SEFAR_GEN7_FOUR").is_some(),
};
/// 50 MHz each, as `clock` says.
const STEPS: clock::Steps = clock::Steps {
    asked: 25,
    now: (8, 127),
    each: 1,
    limits: (24, 16),
    between: false,
};
/// Commands that go in front of a job's own.
type Ahead = [u32; 6];

const PAGE: u32 = 4096;
const GTT: u32 = 0x20_0000;
const GTT_FLUSH: u32 = 0x10_1008;
/// Addresses in graphics space: ours starts above every CPU window (at
/// most 256 MiB here, then room for the pointer) and ends where the
/// smaller of the two table sizes does, less 4 MiB.
const OWN: u32 = 384 << 20;
const BANK: u32 = 400 << 20;
const BANK_STEP: u32 = 80 << 20;
const END: u32 = 1020 << 20;

/// This driver's pages for the engines, in this order from `OWN`.
pub const PAGES: usize = 13;
const COPY_RING: usize = 0;
const COPY_STATUS: usize = 1;
const FENCES: usize = 2;
const DRAW_RING: usize = 3;
const DRAW_STATUS: usize = 4;
const STATE: usize = 5;
const SOURCE: usize = 6;
const TARGET: usize = 7;
/// Where every unused address of ours leads.
const SCRATCH: usize = 8;
/// The pointer's picture: 64 x 64 pixels, four pages.
const POINTER: usize = 9;
/// Where the display finds it. The two pages after it must lead somewhere
/// (they do: to the scratch page), and it starts on 64 KiB.
const POINTER_AT: u32 = OWN + (1 << 20);
const COPY_FENCE: usize = 0;
const DRAW_FENCE: usize = 32;

// A ring's registers, from its base. The status page has its own.
const TAIL: u32 = 0x30;
const HEAD: u32 = 0x34;
const START: u32 = 0x38;
const CTL: u32 = 0x3c;
const MODE: u32 = 0x9c;
const INSTPM: u32 = 0xc0;
const PER_PROCESS: u32 = 0x29c;
const STOP: u32 = 1 << 8;
const IDLE: u32 = 1 << 9;
const SYNC: u32 = 1 << 5;
const FORGET: u32 = 1 << 9;

/// The render engine: may it fall asleep (a mask in the top half); wake it;
/// is it awake.
const SLEEP: u32 = 0x2050;
const STIR: u32 = 0x2700;
const STIRRED: u32 = 0x22ac;

const WAKE: u32 = 0xa188;
const AWAKE: u32 = 0x13_0040;
const WAKE_MODE: u32 = 0xa180;
const THREADS: u32 = 0x13_805c;
const FIFO: u32 = 0x12_0008;

/// What a register of the render engine has to say.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    pub at: u32,
    /// The bits that count, and what they must be.
    pub bits: u32,
    pub value: u32,
    /// The top half of the register is a mask.
    masked: bool,
    /// Nothing is drawn without it: the manual demands it, and it reads back.
    must: bool,
}
impl Setting {
    pub fn right(&self, is: u32) -> bool {
        is & self.bits == self.value
    }
}
const fn plain(at: u32, bits: u32, value: u32) -> Setting {
    Setting {
        at,
        bits,
        value,
        masked: false,
        must: false,
    }
}
const fn masked(at: u32, bits: u32, value: u32) -> Setting {
    Setting {
        masked: true,
        ..plain(at, bits, value)
    }
}
const fn must(s: Setting) -> Setting {
    Setting { must: true, ..s }
}

/// Before every draw. The first six are the manual's (volume 1).
///
/// The others are not in it. Their numbers are those that Intel's own driver
/// for Linux gives Ivy Bridge (drivers/gpu/drm/i915, MIT licence:
/// gt/intel_workarounds.c, gt/intel_gt_regs.h, i915_reg.h and
/// intel_clock_gating.c of v6.12), under the names here. Whether they can be
/// read back is not known, so nothing depends on it.
pub const SETTINGS: [Setting; 15] = [
    // Part 6, 1.4.2 and 1.4.1: the clocks of the depth unit and of two more
    // stay on. Part 3, 1.1.10.7: pixels go to the depth unit in fours.
    must(plain(0x9404, 1 << 13, 1 << 13)),
    must(plain(0x9400, 1 << 12 | 1 << 9, 1 << 12 | 1 << 9)),
    must(masked(0x7004, 1 << 6, 1 << 6)),
    // Part 3: 1.1.10.6, an erratum; INSTPM and MI_MODE, "should be 1".
    masked(0x7000, 1, 0),
    masked(0x20c0, 1 << 7, 1 << 7),
    masked(0x209c, 1 << 14, 1 << 14),
    // DisableRHWOOptimizationForRenderHang.
    masked(0x7010, 1 << 10, 0),
    // ApplyL3ControlAndL3ChickenMode, ForceL3Serialization.
    plain(0xb01c, u32::MAX, 0x3c47_ff8c),
    plain(0xb030, u32::MAX, 0x2000_0000),
    plain(0xb034, 1 << 27, 0),
    // DisableDopClockGating, on both halves of a GT2.
    masked(0xe4f4, 1, 1),
    masked(0xf4f4, 1, 1),
    // CatErrorRejectionIssue.
    plain(0x9030, 1 << 11, 1 << 11),
    // DisableEarlyCull.
    masked(0x2090, 1 << 10, 1 << 10),
    // VSThreadDispatchOverride.
    plain(0x20a0, 0x7_7070, 0),
];

/// In a ring's registers: the command it is at, and which of its units are
/// done. Then the same for parts of the render engine. Numbers and names as
/// in `SETTINGS` (IPEHR, INSTDONE, SC_, SAMPLER_ and ROW_INSTDONE).
const COMMAND: u32 = 0x68;
const UNITS: u32 = 0x6c;
const PARTS: [(Found, u32); 3] = [
    (Found::Pixels, 0x7100),
    (Found::Samplers, 0xe160),
    (Found::Rows, 0xe164),
];

/// Restarts one engine: the bit clears itself when that is done.
const RESTART: u32 = 0x941c;
/// All engines at once, for when one alone does not come back.
const EVERY: u32 = 1;
/// So often, then the card is left alone.
const RESTARTS: u32 = 3;
/// The card's and the CPU's shared cache may hold a page (a table entry's
/// bit). Copies from such a page to another are not supported.
const SHARED: u32 = 1 << 2;

const GUARD: u32 = 0x5522_ee99;
const RED: u32 = 0xffff_0000;

/// The card and the driver's own pages. Everything the engines read or
/// write in memory passes the CPU's caches by, so it is flushed by hand.
pub trait Io {
    fn reg(&self, r: u32) -> u32;
    fn write(&mut self, r: u32, v: u32);
    /// Microseconds.
    fn now(&self) -> u64;
    /// An engine works and there is nothing to do but wait: called again
    /// and again. Not for anything the engines take part in.
    fn meanwhile(&mut self) {}
    /// The job at hand failed on an engine, and why.
    fn failed(&self, _engine: &'static str, _why: &'static str) {}
    /// After that: what is about to be done, or how it went. Each step is
    /// told before it is taken.
    fn tell(&self, _step: Step, _what: core::fmt::Arguments) {}
    /// Where the engine stopped in its ring, and the first faults the render
    /// engine and the blitter noted.
    fn found(&self, _what: Found, _v: u32) {}
    /// After a job that did not end the card is only looked at, and then left
    /// as it is: no restart, no sleep, no change of its tables.
    fn hands_off(&self) -> bool {
        false
    }
    fn store(&mut self, page: usize, word: usize, v: u32);
    /// From memory, not from a cache.
    fn load(&self, page: usize, word: usize) -> u32;
    /// The first `words` of a page go out to memory.
    fn publish(&mut self, page: usize, words: usize);
    /// Write back and forget the CPU's copies of a part of a bank.
    fn flush(&mut self, bank: usize, pitch: u32, r: Rect);
    /// A word of a bank as the CPU sees it, through its caches.
    fn poke(&mut self, bank: usize, word: usize, v: u32);
    fn peek(&self, bank: usize, word: usize) -> u32;
    /// Memory for so many pages of depths, from page `apps::DEPTHS` on, and
    /// where the card finds it.
    fn depths(&mut self, _pages: usize) -> Option<u32> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    Head,
    DrawFault,
    CopyFault,
    /// The command it was at.
    Command,
    /// Which parts are done (a bit each, 1 is done): of the engine; of what
    /// comes after the pixel programs; the samplers; the rows of threads.
    Units,
    Pixels,
    Samplers,
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// 32-bit pixels in graphics space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub at: u32,
    pub w: u32,
    pub h: u32,
    pub pitch: u32,
}

impl Surface {
    /// Within what both engines can address: 16-bit signed coordinates and
    /// line lengths.
    pub fn new(at: u32, w: u32, h: u32, pitch: u32) -> Option<Self> {
        let end = u64::from(at) + u64::from(pitch) * u64::from(h);
        ((1..=8191).contains(&w)
            && (1..=8191).contains(&h)
            && pitch >= w * 4
            && pitch <= 32764
            && pitch % 4 == 0
            && at.is_multiple_of(PAGE)
            && end <= u64::from(END))
        .then_some(Self { at, w, h, pitch })
    }
    fn holds(&self, r: Rect) -> bool {
        let within =
            |a: u32, n: u32, max: u32| n != 0 && a.checked_add(n).is_some_and(|e| e <= max);
        within(r.x, r.w, self.w) && within(r.y, r.h, self.h)
    }
}

fn corner(x: u32, y: u32) -> u32 {
    y << 16 | x
}

fn wait(io: &impl Io, r: u32, mask: u32, value: u32) -> bool {
    wait_for(io, r, mask, value, 2000)
}
fn wait_for(io: &impl Io, r: u32, mask: u32, value: u32, us: u64) -> bool {
    let start = io.now();
    loop {
        let v = io.reg(r);
        if v != u32::MAX && v & mask == value {
            return true;
        }
        if io.now().wrapping_sub(start) >= us {
            return false;
        }
        core::hint::spin_loop();
    }
}

// ---- The pointer: a small picture the display lays over the screen ----

const PIPES: [u32; 3] = [0, 0x1000, 0x2000];
const POINTER_CTL: u32 = 0x7_0080;
const POINTER_BASE: u32 = 0x7_0084;
const POINTER_POS: u32 = 0x7_0088;
/// 64 x 64, 32 bits with opacity.
const POINTER_ON: u32 = 0x27;

/// Take our pointer off the screen, also one a dead driver left there.
/// Show it with its top left corner at `x`, `y` of the picture. The display
/// takes the new place at its next frame; nothing waits, and no engine has
/// a part in it.
pub fn move_pointer(io: &mut impl Io, x: u32, y: u32) -> Done {
    let on = |p: &u32| io.reg(0x7_0180 + p) >> 31 != 0;
    let pipe = PIPES.into_iter().find(on).ok_or("no screen is on")?;
    if io.reg(POINTER_CTL + pipe) & 0x3f != POINTER_ON {
        io.write(POINTER_CTL + pipe, POINTER_ON);
    }
    io.write(POINTER_POS + pipe, corner(x & 0xfff, y & 0xfff));
    // Writing the address makes all three count.
    io.write(POINTER_BASE + pipe, POINTER_AT);
    if io.reg(POINTER_BASE + pipe) != POINTER_AT || io.reg(POINTER_CTL + pipe) & 0x3f != POINTER_ON
    {
        hide_pointer(io);
        return Err("the display does not take the pointer");
    }
    Ok(())
}

pub fn hide_pointer(io: &mut impl Io) {
    for pipe in PIPES {
        if io.reg(POINTER_BASE + pipe) == POINTER_AT {
            io.write(POINTER_CTL + pipe, 0);
            io.write(POINTER_BASE + pipe, 0);
            let _ = io.reg(POINTER_BASE + pipe);
        }
    }
}

// ---- Before the kernel is asked for memory: only reads ----

/// Would the screen still have its picture once the card reaches nothing
/// but `kept`? The picture must be the one plane that is on, and every
/// page of it must lie in memory the firmware keeps for the card. Returns
/// how many of the 128 pages after it do not (the card may read ahead).
pub fn picture_is_kept(io: &impl Io, kept: &[(u64, u64)], offset: u32, len: u32) -> Done<u32> {
    let mut on = 0;
    for pipe in PIPES {
        if io.reg(0x7_0280 + pipe) >> 31 != 0 || io.reg(POINTER_CTL + pipe) & 0x3f != 0 {
            return Err("the firmware uses a pointer or an overlay");
        }
        on += io.reg(0x7_0180 + pipe) >> 31;
    }
    if on != 1 {
        return Err("more than one screen is on");
    }
    let inside = |page: u32| {
        let v = io.reg(GTT + page * 4);
        // Bits 11:4 hold bits 39:32 of the address.
        let at = u64::from(v & 0xffff_f000) | u64::from(v & 0xff0) << 28;
        v != u32::MAX && v & 1 != 0 && kept.iter().any(|&(a, b)| at >= a && at + 4096 <= b)
    };
    let (first, end) = (offset / PAGE, (offset + len).div_ceil(PAGE));
    if end > OWN / PAGE {
        return Err("the picture lies outside the CPU's window");
    }
    if !(first..end).all(inside) {
        return Err("the picture is not in the card's reserved memory");
    }
    Ok((end..end + 128).filter(|&p| !inside(p)).count() as u32)
}

// ---- The engines ----

#[derive(Clone, Copy)]
struct Ring {
    base: u32,
    status_at: u32,
    ring: usize,
    status: usize,
    fence: usize,
    limit_us: u64,
    /// Its bit in `RESTART`.
    domain: u32,
}
const COPY: Ring = Ring {
    base: 0x2_2000,
    status_at: 0x4280,
    ring: COPY_RING,
    status: COPY_STATUS,
    fence: COPY_FENCE,
    limit_us: 100_000,
    domain: 1 << 3,
};
const DRAW: Ring = Ring {
    base: 0x2000,
    status_at: 0x4080,
    ring: DRAW_RING,
    status: DRAW_STATUS,
    fence: DRAW_FENCE,
    limit_us: 100_000,
    domain: 1 << 1,
};

fn own(page: usize) -> u32 {
    OWN + page as u32 * PAGE
}

/// A register inside the engines, through the queue shared with them.
fn gt(io: &mut impl Io, r: u32, v: u32) -> Done {
    let start = io.now();
    loop {
        let free = io.reg(FIFO);
        if free != u32::MAX && free & 127 > 20 {
            break;
        }
        if io.now().wrapping_sub(start) >= 2000 {
            return Err("the register queue stays full");
        }
        core::hint::spin_loop();
    }
    io.write(r, v);
    Ok(())
}

/// Before every draw, with the engine stopped and all it drew in memory: a
/// restart or the card's sleep may lose them.
fn settings(io: &mut impl Io) -> Done {
    for s in SETTINGS {
        let is = io.reg(s.at);
        if s.right(is) {
            continue;
        }
        let v = match s.masked {
            true => s.bits << 16 | s.value,
            false => is & !s.bits | s.value,
        };
        gt(io, s.at, v)?;
        if s.must && !s.right(io.reg(s.at)) {
            return Err("a setting of the render engine does not hold");
        }
    }
    Ok(())
}

impl Ring {
    fn name(self) -> &'static str {
        match self.base == COPY.base {
            true => "copy",
            false => "render",
        }
    }

    /// Keep the render engine from falling asleep. The card's power control
    /// may otherwise wait for it for ever, and the whole computer with it,
    /// when it is told to forget its addresses (volume 1 part 3, INSTPM: the
    /// steps are Intel's) or is off with something left to do. The manual
    /// has no such steps for the blitter. Whether it says it is awake.
    fn stay_awake(self, io: &mut impl Io) -> Done<bool> {
        if self.base != DRAW.base {
            return Ok(true);
        }
        gt(io, SLEEP, 1 << 16 | 1)?;
        gt(io, STIR, 0)?;
        Ok(wait_for(io, STIRRED, 15, 0, 200))
    }
    fn may_sleep(self, io: &mut impl Io) -> Done {
        if self.base == DRAW.base {
            gt(io, SLEEP, 1 << 16)?;
        }
        Ok(())
    }

    fn stop(self, io: &mut impl Io) -> Done {
        gt(io, self.base + MODE, STOP << 16 | STOP)?;
        if !wait(io, self.base + MODE, STOP | IDLE, STOP | IDLE) {
            return Err("the engine does not stop");
        }
        Ok(())
    }

    /// Stopped, off, and ready to be started again.
    /// Returns how far it was in its ring.
    fn off(self, io: &mut impl Io) -> Done<u32> {
        self.stop(io)?;
        // Off with something left to do it would never count as idle, and
        // the card's power control waits for that (RING_BUFFER_CTL).
        let head = io.reg(self.base + HEAD) & 0x1f_fffc;
        if io.reg(self.base + TAIL) != head {
            gt(io, self.base + TAIL, head)?;
        }
        gt(io, self.base + CTL, 0)?;
        if !wait(io, self.base + CTL, 1, 0) {
            return Err("the ring stays on");
        }
        // With nothing between the two, for the same reason.
        gt(io, self.base + TAIL, 0)?;
        io.write(self.base + HEAD, 0);
        gt(io, self.base + MODE, STOP << 16)?;
        if !wait(io, self.base + MODE, STOP, 0) {
            return Err("the engine stays stopped");
        }
        self.may_sleep(io)?;
        Ok(head)
    }

    /// It is off, with its head and tail at 0 (`off`).
    fn start(self, io: &mut impl Io, tail: u32) -> Done {
        self.stop(io)?;
        if self.base == DRAW.base {
            settings(io)?;
        }
        for (r, v) in [
            (self.base + START, own(self.ring)),
            (self.status_at, own(self.status)),
        ] {
            gt(io, r, v)?;
            if io.reg(r) != v {
                return Err("a ring register did not take its value");
            }
        }
        gt(
            io,
            self.base + INSTPM,
            (SYNC | FORGET) << 16 | SYNC | FORGET,
        )?;
        if !wait(io, self.base + INSTPM, SYNC, 0) {
            return Err("the engine keeps old addresses");
        }
        gt(io, self.base + CTL, 1)?;
        if io.reg(self.base + CTL) != 1 {
            return Err("the ring does not start");
        }
        gt(io, self.base + MODE, STOP << 16)?;
        if !wait(io, self.base + MODE, STOP, 0) {
            return Err("the engine does not start");
        }
        gt(io, self.base + TAIL, tail)?;
        let _ = io.reg(self.base + TAIL);
        Ok(())
    }

    /// What it hangs at. Only reads.
    fn look(self, io: &mut impl Io) {
        io.found(Found::Head, io.reg(self.base + HEAD) & 0x1f_fffc);
        let draws = self.base == DRAW.base;
        let (fault, n) = match draws {
            true => (Found::DrawFault, 0),
            false => (Found::CopyFault, 1),
        };
        io.found(fault, io.reg(private::FAULTS[n]));
        io.found(Found::Command, io.reg(self.base + COMMAND));
        io.found(Found::Units, io.reg(self.base + UNITS));
        if draws {
            for (what, r) in PARTS {
                io.found(what, io.reg(r));
            }
        }
    }

    /// Whatever the engine was doing ends here. The addresses it remembers
    /// stay; `start` makes it forget them.
    fn restart(self, io: &mut impl Io, domain: u32) -> Done {
        io.tell(Step::Restart, format_args!("restarting ({domain:#x})"));
        gt(io, RESTART, domain)?;
        if !wait_for(io, RESTART, domain, 0, 20_000) {
            return Err("the engine does not restart");
        }
        io.tell(Step::Restarted, format_args!("restarted; turning it off"));
        self.stay_awake(io)?;
        self.off(io).map(drop)
    }

    /// Run the ring's first `words`, which end with writing `serial` to
    /// the fence, and leave the engine off.
    fn run(self, io: &mut impl Io, words: usize, serial: u32, spent: &mut Stages) -> Done {
        io.publish(self.ring, words);
        let tail = words as u32 * 4;
        let mut at = io.now();
        let awake = self.stay_awake(io);
        spent.drowsy += u64::from(awake == Ok(false));
        let started = awake.and_then(|_| self.start(io, tail));
        lap(io, &mut at, &mut spent.start);
        let done = started.and_then(|()| {
            let start = io.now();
            loop {
                if io.load(FENCES, self.fence) == serial
                    && io.reg(self.base + HEAD) & 0x1f_fffc == tail
                {
                    return Ok(());
                }
                if io.now().wrapping_sub(start) >= self.limit_us {
                    return Err("the engine did not finish in time");
                }
                io.meanwhile();
                core::hint::spin_loop();
            }
        });
        lap(io, &mut at, &mut spent.work);
        // From here to the restart nothing is asked of the card that a good
        // job does not ask as well, but for one look at HEAD.
        if let Err(why) = done {
            io.failed(self.name(), why);
            if io.hands_off() {
                self.look(io);
                return done;
            }
            io.tell(
                Step::Off,
                format_args!("{} engine: {why}, tail {tail:#x}", self.name()),
            );
        }
        let off = self.off(io);
        lap(io, &mut at, &mut spent.stop);
        if done.is_err() {
            let head = off.unwrap_or_else(|_| io.reg(self.base + HEAD) & 0x1f_fffc);
            io.found(Found::Head, head);
        }
        off?;
        done
    }
}

/// The engines after their test. `draws`: the render engine passed too.
pub struct Engine {
    pub draws: Done,
    /// What `SETTINGS` were before this driver, and after its first draw.
    pub before: [u32; SETTINGS.len()],
    pub after: [u32; SETTINGS.len()],
    /// Since somebody last took them: jobs to the screen, from windows,
    /// tints and fills, for programs.
    pub spent: [Stages; 4],
    /// Microseconds the engines worked, all jobs together.
    pub worked: u64,
    now: Stages,
    restarts: u32,
    /// The last restart had to take all engines.
    every: bool,
    serial: u32,
    /// Commands that go in front of the next job, in the same list.
    ahead: Option<Ahead>,
    /// What the tests found out: the way the near side is, whether all
    /// pictures with programs were right, how an address table is loaded.
    near: u32,
    three: bool,
    /// Textures came out right too.
    looks: bool,
    /// What else of a pixel program came out right.
    uses: eu::Uses,
    /// And of the rest: mixing, parts, levels, cubes.
    more: three::More,
    /// What a vertex program may use; none: the CPU runs them.
    vertices: Option<eu::Uses>,
    /// And of what else a page's drawing has.
    pub rest: three::rest::Rest,
    route: Option<private::Route>,
    apps: apps::Apps,
    pace: clock::Pace,
    /// A job did not end as it should: nothing more is sent.
    failed: bool,
    /// Pages of each bank in graphics space.
    banks: [u32; 3],
    /// Card address of the first own page.
    memory: u32,
}

/// Keep the engines awake during `f`.
fn awake<T, D: Io>(io: &mut D, f: impl FnOnce(&mut D) -> Done<T>) -> Done<T> {
    let (asked, is) = (io.reg(WAKE), io.reg(AWAKE));
    if asked == u32::MAX || is == u32::MAX {
        return Err("the card does not answer");
    }
    // The firmware may have left them awake: then they stay so.
    let mine = asked & 1 == 0;
    if mine {
        io.write(WAKE, 0x1_0001);
    }
    let result = if !wait(io, AWAKE, 1, 1) {
        Err("the engines do not wake up")
    } else if !wait(io, THREADS, 7, 0) {
        Err("the engines' threads are not ready")
    } else {
        f(io)
    };
    // One that hangs must not be let go: the card's power control may wait
    // for it for ever, and the computer with it.
    if mine && !(result.is_err() && io.hands_off()) {
        io.write(WAKE, 0x1_0000);
        if !wait(io, AWAKE, 1, 0) && result.is_ok() {
            return Err("the engines do not go to sleep");
        }
    }
    result
}

/// The next of the larger tests begins: for a driver that writes that to the
/// disk before.
fn begins(_: &impl Io, _: core::fmt::Arguments) {}

/// Before a draw with programs, while the engines are awake.
fn may_draw(io: &impl Io) -> Done {
    if !wait(io, WAKE_MODE, 32, 32) {
        return Err("the render engine cannot be kept awake");
    }
    Ok(())
}

fn point(io: &mut impl Io, at: u32, card: u32) {
    io.write(GTT + at / PAGE * 4, card | 1);
}
fn points(io: &impl Io, at: u32, card: u32) -> bool {
    io.reg(GTT + at / PAGE * 4) == card | 1
}
fn publish_table(io: &mut impl Io) {
    io.write(GTT_FLUSH, 1);
    let _ = io.reg(GTT_FLUSH);
}

impl Engine {
    /// Take the graphics space above the picture and test both engines on
    /// pages of our own. `memory`: card address of `PAGES` pages in one
    /// piece. A driver that starts after another one died finds the same
    /// layout and writes it anew.
    pub fn start(io: &mut impl Io, memory: u64) -> Done<Self> {
        let memory = u32::try_from(memory)
            .ok()
            .filter(|m| m % PAGE == 0 && *m != 0 && m.checked_add(PAGES as u32 * PAGE).is_some())
            .ok_or("bad memory for the engines")?;
        let mut e = Self {
            draws: Err("not tested"),
            before: [0; SETTINGS.len()],
            after: [0; SETTINGS.len()],
            spent: [Stages::default(); 4],
            worked: 0,
            now: Stages::default(),
            restarts: 0,
            every: false,
            serial: 0,
            ahead: None,
            near: 1,
            three: false,
            looks: false,
            uses: eu::Uses::default(),
            more: three::More::default(),
            vertices: None,
            rest: three::rest::Rest::default(),
            route: None,
            apps: apps::Apps::default(),
            pace: clock::Pace::default(),
            failed: false,
            banks: [0; 3],
            memory,
        };
        awake(io, |io| {
            if io.reg(0x1_2000 + CTL) & 1 != 0 {
                return Err("the video engine is in use");
            }
            for ring in [COPY, DRAW] {
                // A driver that died may have left it in the middle of
                // something that never ends.
                ring.stay_awake(io)?;
                ring.off(io)
                    .map(drop)
                    .or_else(|_| ring.restart(io, ring.domain))?;
            }
            // It may have died during a program's job as well.
            private::all_shared(io)?;
            e.before = SETTINGS.map(|s| io.reg(s.at));
            for at in (OWN..END).step_by(PAGE as usize) {
                point(io, at, memory + SCRATCH as u32 * PAGE);
            }
            for p in 0..PAGES {
                point(io, own(p), memory + p as u32 * PAGE);
            }
            for p in 0..4 {
                let card = memory + (POINTER + p) as u32 * PAGE;
                point(io, POINTER_AT + p as u32 * PAGE, card);
            }
            publish_table(io);
            if (0..PAGES).any(|p| !points(io, own(p), memory + p as u32 * PAGE)) {
                return Err("the graphics address table cannot be written");
            }
            for w in 0..1024 {
                io.store(FENCES, w, 0);
            }
            io.publish(FENCES, 1024);
            e.test_copy(io)
        })?;
        e.draws = awake(io, |io| {
            let done = e.test_draw(io);
            e.after = SETTINGS.map(|s| io.reg(s.at));
            done
        });
        // A render engine that got stuck may still be writing.
        e.failed = false;
        Ok(e)
    }

    /// Let the engines reach bank `n` at card address `card`.
    pub fn attach(&mut self, io: &mut impl Io, n: usize, card: u64, bytes: u64) -> Done {
        let pages = bytes.div_ceil(4096);
        let card = u32::try_from(card).map_err(|_| "a bank above 4 GiB")?;
        if n >= 3 || self.banks[n] != 0 || card % PAGE != 0 || pages * 4096 > u64::from(BANK_STEP) {
            return Err("bad bank");
        }
        self.banks[n] = pages as u32;
        let at = |p: u32| bank(n) + p * PAGE;
        for p in 0..pages as u32 {
            point(io, at(p), card + p * PAGE);
        }
        publish_table(io);
        if (0..pages as u32).any(|p| !points(io, at(p), card + p * PAGE)) {
            return Err("the graphics address table cannot be written");
        }
        Ok(())
    }

    /// Where addresses that are nobody's lead: a page of this driver.
    fn nowhere(&self) -> u32 {
        self.memory + SCRATCH as u32 * PAGE
    }

    /// Before the banks go. The engines are off between jobs and forget
    /// their addresses at the start of each.
    pub fn detach(&mut self, io: &mut impl Io) {
        if self.left_alone(io) {
            return;
        }
        self.slow_down(io);
        for n in 0..3 {
            for p in 0..core::mem::take(&mut self.banks[n]) {
                point(io, bank(n) + p * PAGE, self.nowhere());
            }
        }
        publish_table(io);
    }

    /// The pointer's pixels, with opacity in the top byte.
    pub fn draw_pointer(&mut self, io: &mut impl Io, pixel: impl Fn(usize, usize) -> u32) {
        for i in 0..64 * 64 {
            io.store(POINTER + i / 1024, i % 1024, pixel(i % 64, i / 64));
        }
        (0..4).for_each(|p| io.publish(POINTER + p, 1024));
    }

    fn job<D: Io>(
        &mut self,
        io: &mut D,
        ring: Ring,
        f: impl FnOnce(&mut Self, &mut D) -> Done,
    ) -> Done {
        if self.failed {
            return Err("the engine is not used any more");
        }
        self.now = Stages {
            jobs: 1,
            ..Stages::default()
        };
        let mut at = io.now();
        let mut again = None;
        let done = awake(io, |io| {
            lap(io, &mut at, &mut self.now.wake);
            let done = f(self, io);
            // Before the engines may sleep: the card's power control may
            // wait for ever for one that hangs, and the computer with it.
            if let Err(why) = done {
                again = Some(self.right_again(io, ring, why));
            }
            at = io.now();
            done
        });
        lap(io, &mut at, &mut self.now.wake);
        self.worked += self.now.work;
        if let Err(why) = done {
            // Not awake before, or not asleep after.
            let again = again.unwrap_or_else(|| self.right_again(io, ring, why));
            self.failed = again.is_err();
        }
        done
    }

    fn right_again(&mut self, io: &mut impl Io, ring: Ring, why: &'static str) -> Done {
        io.failed(ring.name(), why);
        if io.hands_off() {
            io.tell(
                Step::Left,
                format_args!("{} job: {why}; left alone", ring.name()),
            );
            return Err("the engine is left as it is");
        }
        let done = self.recover(io, ring);
        let how = done.err().unwrap_or("right again");
        io.tell(
            Step::Look,
            format_args!("{} job: {why}; {how}", ring.name()),
        );
        if done.is_ok() {
            let faults = awake(io, |io| Ok(private::FAULTS.map(|r| io.reg(r))));
            if let Ok([draw, copy]) = faults {
                io.found(Found::DrawFault, draw);
                io.found(Found::CopyFault, copy);
                io.tell(
                    Step::Over,
                    format_args!("faults: render {draw:#x}, copy {copy:#x}"),
                );
            }
        }
        done
    }

    /// An engine hangs and nothing of the card is to change.
    fn left_alone(&self, io: &impl Io) -> bool {
        self.failed && io.hands_off()
    }

    /// Is the card still of use after a job that failed?
    pub fn works(&self) -> bool {
        !self.failed
    }

    /// A job did not end as it should: restart its engine and test it anew.
    fn recover(&mut self, io: &mut impl Io, ring: Ring) -> Done {
        self.restarts += 1;
        if self.restarts > RESTARTS {
            return Err("the engine got stuck too often");
        }
        self.every = false;
        self.again(io, ring, ring.domain).or_else(|_| {
            self.every = true;
            self.again(io, ring, EVERY)
        })
    }

    /// The first job after a restart is the test.
    fn again(&mut self, io: &mut impl Io, ring: Ring, domain: u32) -> Done {
        // Awake until a job was right, as after the computer's start
        // (volume 1 part 3, 1.1.11.4, Ring Buffer Enable).
        awake(io, |io| {
            ring.restart(io, domain)?;
            private::all_shared(io)?;
            io.tell(Step::Test, format_args!("testing it"));
            match ring.base == COPY.base {
                true => self.test_copy(io),
                false => self.test_draw(io),
            }
        })
    }

    fn flush(&mut self, io: &mut impl Io, bank: usize, pitch: u32, r: Rect) {
        let mut at = io.now();
        io.flush(bank, pitch, r);
        lap(io, &mut at, &mut self.now.flush);
    }

    /// Add the job just done to its kind.
    fn count(&mut self, kind: usize) {
        self.spent[kind].add(self.now);
    }

    fn next(&mut self) -> Done<u32> {
        self.serial = self.serial.checked_add(1).ok_or("too many jobs")?;
        Ok(self.serial)
    }

    // ---- Blitter ----

    /// One XY_SRC_COPY_BLT, then a flush that writes the fence. The two
    /// surfaces never overlap (bank to bank, bank to screen).
    fn send_copy(
        &mut self,
        io: &mut impl Io,
        d: Surface,
        s: Surface,
        r: Rect,
        x: u32,
        y: u32,
    ) -> Done {
        if !s.holds(r) || !d.holds(Rect { x, y, ..r }) {
            return Err("a copy outside its picture");
        }
        let serial = self.next()?;
        let words = [
            0x54f0_0006,
            0x03cc_0000 | d.pitch,
            corner(x, y),
            corner(x + r.w, y + r.h),
            d.at,
            corner(r.x, r.y),
            s.pitch,
            s.at,
            0x1300_4002,
            (own(FENCES) + COPY_FENCE as u32 * 4) | 4,
            serial,
            0,
        ];
        let n = self.put_copies(io, &words);
        COPY.run(io, n, serial, &mut self.now)
    }

    /// Fill the blitter's ring from its start.
    fn put_copies(&mut self, io: &mut impl Io, words: &[u32]) -> usize {
        let ahead = self.ahead.take();
        let all = ahead.iter().flatten().chain(words);
        all.enumerate()
            .map(|(i, &w)| io.store(COPY_RING, i, w))
            .count()
    }

    /// Scene to the screen.
    pub fn present(&mut self, io: &mut impl Io, screen: Surface, r: Rect) -> Done {
        let scene = self.surface(0, screen)?;
        self.calm(io);
        self.job(io, COPY, |e, io| {
            e.flush(io, 0, scene.pitch, r);
            e.send_copy(io, screen, scene, r, r.x, r.y)
        })?;
        self.count(0);
        Ok(())
    }

    /// Window layer to the scene.
    pub fn compose(&mut self, io: &mut impl Io, screen: Surface, r: Rect, x: u32, y: u32) -> Done {
        let (scene, layer) = (self.surface(0, screen)?, self.surface(1, screen)?);
        let to = Rect { x, y, ..r };
        if !scene.holds(to) || !layer.holds(r) {
            return Err("a copy outside its picture");
        }
        self.calm(io);
        self.job(io, COPY, |e, io| {
            e.flush(io, 1, layer.pitch, r);
            // Neighbours in the same cache lines are written back first,
            // and what the CPU read ahead meanwhile is dropped after.
            e.flush(io, 0, scene.pitch, to);
            e.send_copy(io, scene, layer, r, x, y)?;
            e.flush(io, 0, scene.pitch, to);
            Ok(())
        })?;
        self.count(1);
        Ok(())
    }

    /// Bank `n` as a picture as large as the screen, without padding.
    fn surface(&self, n: usize, screen: Surface) -> Done<Surface> {
        Surface::new(bank(n), screen.w, screen.h, screen.w * 4)
            .filter(|s| u64::from(s.pitch) * u64::from(s.h) <= u64::from(self.banks[n]) * 4096)
            .ok_or("no such bank")
    }

    fn test_copy(&mut self, io: &mut impl Io) -> Done {
        let pattern = |i: usize| 0xc000_0000 | ((i as u32 * 0x01_0203) & 0xff_ffff);
        for i in 0..1024 {
            io.store(SOURCE, i, pattern(i));
            io.store(TARGET, i, GUARD);
        }
        io.publish(SOURCE, 1024);
        io.publish(TARGET, 1024);
        let page = |p| Surface {
            at: own(p),
            w: 32,
            h: 32,
            pitch: 128,
        };
        let r = Rect {
            x: 4,
            y: 4,
            w: 24,
            h: 24,
        };
        self.send_copy(io, page(TARGET), page(SOURCE), r, 4, 4)?;
        for i in 0..1024 {
            let inside = (4..28).contains(&(i % 32)) && (4..28).contains(&(i / 32));
            if io.load(TARGET, i) != if inside { pattern(i) } else { GUARD } {
                return Err("the copy test has wrong pixels");
            }
        }
        Ok(())
    }

    // ---- Render engine ----

    /// `color` over a part of the scene (its top byte is the opacity).
    pub fn blend(&mut self, io: &mut impl Io, screen: Surface, r: Rect, color: u32) -> Done {
        let scene = self.surface(0, screen)?;
        if !scene.holds(r) {
            return Err("a tint outside the picture");
        }
        self.calm(io);
        self.job(io, DRAW, |e, io| {
            e.flush(io, 0, scene.pitch, r);
            e.send_draw(io, Some((scene, r)), color)?;
            e.flush(io, 0, scene.pitch, r);
            Ok(())
        })?;
        self.count(2);
        Ok(())
    }

    /// The top left `w` x `h` pixels of the tile bank.
    pub fn fill(&mut self, io: &mut impl Io, pitch: u32, w: u32, h: u32, color: u32) -> Done {
        let tile = Surface::new(bank(2), pitch / 4, 256, pitch)
            .filter(|t| t.pitch * t.h <= self.banks[2] * PAGE)
            .ok_or("no such bank")?;
        let r = Rect { x: 0, y: 0, w, h };
        if !tile.holds(r) {
            return Err("a fill outside the tile");
        }
        self.calm(io);
        self.job(io, DRAW, |e, io| {
            e.flush(io, 2, pitch, r);
            e.send_draw(io, Some((tile, r)), color)?;
            e.flush(io, 2, pitch, r);
            Ok(())
        })?;
        self.count(2);
        Ok(())
    }

    /// Draw a rectangle blended over `to`, or the test triangle.
    fn send_draw(&mut self, io: &mut impl Io, to: Option<(Surface, Rect)>, color: u32) -> Done {
        if !wait(io, WAKE_MODE, 32, 32) {
            return Err("the render engine cannot be kept awake");
        }
        let serial = self.next()?;
        put_state(io, to, color);
        io.publish(STATE, 1024);
        let words = put_commands(io, self.ahead.take(), to, serial);
        DRAW.run(io, words, serial, &mut self.now)
    }

    fn test_draw(&mut self, io: &mut impl Io) -> Done {
        let clean = |io: &mut _| {
            for i in 0..1024 {
                Io::store(io, TARGET, i, GUARD);
            }
            Io::publish(io, TARGET, 1024);
        };
        clean(io);
        self.send_draw(io, None, RED)?;
        if !triangle_on(io, TARGET) {
            return Err("the triangle test has wrong pixels");
        }
        clean(io);
        let page = Surface {
            at: own(TARGET),
            w: 32,
            h: 32,
            pitch: 128,
        };
        let r = Rect {
            x: 4,
            y: 4,
            w: 24,
            h: 24,
        };
        self.send_draw(io, Some((page, r)), 0x8000_00ff)?;
        for i in 0..1024 {
            let v = io.load(TARGET, i);
            let inside = (4..28).contains(&(i % 32)) && (4..28).contains(&(i / 32));
            let near = |shift: u32| {
                let blue = if shift == 0 { 255 * 128 } else { 0 };
                let want = (((GUARD >> shift) & 255) * 127 + blue) / 255;
                ((v >> shift) & 255).abs_diff(want) <= 1
            };
            if !(if inside {
                near(0) && near(8) && near(16)
            } else {
                v == GUARD
            }) {
                return Err("the blending test has wrong pixels");
            }
        }
        Ok(())
    }
}

/// The test triangle, on a page that was all `GUARD`.
fn triangle_on(io: &impl Io, page: usize) -> bool {
    (0..1024).all(|i| {
        let (x, y) = (i % 32, i / 32);
        let v = io.load(page, i);
        // Samples exactly on the diagonal may belong to either side.
        if x < 4 || y < 4 || x + y > 31 {
            v == GUARD
        } else {
            v == RED || (x + y == 31 && v == GUARD)
        }
    })
}

fn bank(n: usize) -> u32 {
    BANK + n as u32 * BANK_STEP
}

// Offsets in the state page.
const BLENDING: usize = 0x40;
const DEPTH_RANGE: usize = 0x80;
const PROGRAM: usize = 0x100;
const CORNERS: usize = 0x200;
const BINDING: usize = 0x240;
const SURFACE: usize = 0x280;

fn put_state(io: &mut impl Io, to: Option<(Surface, Rect)>, color: u32) {
    for i in 0..1024 {
        io.store(STATE, i, 0);
    }
    let mut put = |offset: usize, data: &[u32]| {
        for (i, &v) in data.iter().enumerate() {
            io.store(STATE, offset / 4 + i, v);
        }
    };
    // color * its alpha + what is there * (1 - alpha); or just the color.
    put(
        BLENDING,
        &[if to.is_some() { 0x8000_0073 } else { 0x31 }, 3],
    );
    put(DEPTH_RANGE, &[(-1e35f32).to_bits(), 1e35f32.to_bits()]);
    // The pixel program: a constant per channel into two registers (16
    // pixels at once), then the render target write that ends it.
    for (channel, shift) in [16, 8, 0, 24].into_iter().enumerate() {
        let to = 113 + channel as u32 * 2;
        let value = ((color >> shift) & 255) as f32 / 255.0;
        put(
            PROGRAM + channel * 16,
            &[0x0080_0001, 0x2000_03fd | to << 21, 0, value.to_bits()],
        );
    }
    put(
        PROGRAM + 64,
        &[0x0580_0031, 0x2000_1fa8, 0x008d_0e20, 0x9003_1000],
    );
    let (s, corners) = match to {
        // RECTLIST: bottom right, bottom left, top left.
        Some((s, r)) => {
            let (x, y) = (r.x + r.w, r.y + r.h);
            (s, [corner(x, y), corner(r.x, y), corner(r.x, r.y)])
        }
        None => {
            let page = Surface {
                at: own(TARGET),
                w: 32,
                h: 32,
                pitch: 128,
            };
            (page, [corner(4, 4), corner(28, 4), corner(4, 28)])
        }
    };
    put(CORNERS, &[corners[0], 0, corners[1], 0, corners[2], 0]);
    put(BINDING, &[SURFACE as u32]);
    // 2D, B8G8R8A8, linear.
    put(
        SURFACE,
        &[
            0x2300_0000,
            s.at,
            (s.h - 1) << 16 | (s.w - 1),
            s.pitch - 1,
            0,
            1 << 16,
            0,
            0,
        ],
    );
}

/// A vertex program (volume 2 part 1, 3.2.1.2).
#[derive(Clone, Copy)]
struct VertexStage {
    /// Where it and its table of surfaces are, from the tables on.
    program: u32,
    table: u32,
    surfaces: u32,
    /// One vertex for each thread.
    alone: bool,
    /// What is fetched for a vertex, four numbers each.
    fetched: u32,
    crew: Crew,
}

impl VertexStage {
    fn words(self) -> [u32; 5] {
        [
            self.program,
            u32::from(self.alone) << 31 | self.surfaces << 18,
            0,
            // After the thread's own register, two by two.
            1 << 20 | self.fetched.div_ceil(2) << 11,
            (self.crew.corners - 1) << 25 | 1,
        ]
    }
}

/// Commands on their way into the render engine's ring.
struct Batch<'a, D: Io> {
    io: &'a mut D,
    n: usize,
}

/// PIPE_CONTROL: write to graphics space, stall, 8 bytes.
const POST: u32 = 1 << 24 | 1 << 20 | 1 << 14;
/// Hold triangles at the depth test. Not together with written back caches.
const DEPTH_STALL: u32 = 1 << 13;
/// Where the render engine says it is done.
const DRAW_DONE: u32 = OWN + FENCES as u32 * PAGE + DRAW_FENCE as u32 * 4;

impl<D: Io> Batch<'_, D> {
    fn emit(&mut self, data: &[u32]) {
        for &v in data {
            self.io.store(DRAW_RING, self.n, v);
            self.n += 1;
        }
    }
    /// One of the 3DSTATE commands.
    fn set(&mut self, op: u32, data: &[u32]) {
        self.emit(&[0x7800_0000 | op << 16 | (data.len() as u32 - 1)]);
        self.emit(data);
    }

    /// So many samples a pixel, and which of them may change.
    fn samples(&mut self, four: Option<u8>) {
        let (many, places, mask) = match four {
            Some(mask) => (2 << 1, three::rest::four::PLACES, mask.into()),
            None => (0, 0, 1),
        };
        self.emit(&[0x790d_0002, many, places, 0]);
        self.set(0x18, &[mask]);
    }

    /// What every draw starts with. `state`: where its tables are; `four`:
    /// there are four samples a pixel, and these may change.
    fn open(&mut self, state: u32, vertices: Option<VertexStage>, four: Option<u8>) {
        self.emit(&[0x6904_0000]); // the 3D pipeline
        self.emit(&[0x7a00_0003, 1 << 20 | 2, 0, 0, 0]);
        self.emit(&[0x7a00_0003, POST | 0xc1c, DRAW_DONE, 0, 0]); // drop old state
        self.emit(&[
            0x6101_0008,
            0,
            state | 1,
            state | 1,
            0,
            state | 1,
            0,
            1,
            0,
            1,
        ]);
        if four.is_some() {
            // Another number only after the depths are out (11.4.2).
            self.emit(&[0x7a00_0003, POST | 1, DRAW_DONE, 0, 0]);
        }
        self.samples(four);
        if vertices.is_some() {
            self.set(0x112, &[0]); // none of the vertex stage
        }
        self.set(0x116, &[8]); // push constants of the pixel stage
        // A stall has to follow that (11.2.4), and one of the depth test
        // with a write to come right before what the vertex stage is told
        // (3.2.1): this is both.
        self.emit(&[0x7a00_0003, POST | DEPTH_STALL, DRAW_DONE, 0, 0]);
        let crew = vertices.map_or(Crew::FEW, |v| v.crew);
        for (i, urb) in crew.rooms().into_iter().enumerate() {
            self.set(0x30 + i as u32, &[urb]);
        }
        match vertices {
            Some(v) => {
                self.set(0x15, &[0; 6]);
                self.set(0x26, &[v.table]);
                self.set(0x10, &v.words());
            }
            None => self.set(0x10, &[0; 5]),
        }
        // No hull, domain or geometry programs; no clipping.
        for (op, len) in [
            (0x1b, 6),
            (0x1c, 3),
            (0x1d, 5),
            (0x11, 6),
            (0x12, 3),
            (0x21, 1),
        ] {
            self.set(op, &[0; 6][..len]);
        }
    }

    /// The picture's size, the triangles, and `serial` once every pixel is
    /// in memory. Returns how many words there are.
    fn close(self, size: (u32, u32), shape: u32, corners: u32, serial: u32) -> usize {
        self.close_with(size, shape, corners, serial, false)
    }
    /// `four`: from four samples a pixel back to one, for whoever comes next.
    fn close_with(
        mut self,
        (w, h): (u32, u32),
        shape: u32,
        corners: u32,
        serial: u32,
        four: bool,
    ) -> usize {
        // There are no push constants, which has to be said after room was
        // made for them and before the triangles (11.2.4).
        self.set(0x17, &[0; 6]);
        self.emit(&[0x7900_0002, 0, corner(w - 1, h - 1), 0]);
        // After all the pixel stage was told (11.2). The whole pipeline
        // stalls: another kind must not follow the line before (1.10.4.1).
        self.emit(&[0x7a00_0003, POST | DEPTH_STALL, DRAW_DONE, 0, 0]);
        self.emit(&[0x7b00_0005, shape, corners, 0, 1, 0, 0]);
        if four {
            self.emit(&[0x7a00_0003, POST | 0x10a1, DRAW_DONE, 0, 0]);
            self.samples(None);
        }
        self.emit(&[0x7a00_0003, POST | 0x10a1, DRAW_DONE, serial, 0]);
        if self.n % 2 != 0 {
            self.emit(&[0]);
        }
        self.n
    }
}

fn put_commands(
    io: &mut impl Io,
    ahead: Option<Ahead>,
    to: Option<(Surface, Rect)>,
    serial: u32,
) -> usize {
    let mut b = Batch { io, n: 0 };
    b.emit(ahead.as_ref().map_or(&[], |a| a));
    let state = own(STATE);
    b.open(state, None, None);
    // Corners are screen coordinates already, and there is no depth.
    b.set(0x13, &[0, 1 << 29, 2 << 25, 0, 0, 0]);
    b.set(0x14, &[1 << 29 | 1 << 11, 0]);
    b.set(0x1e, &[0, 0]);
    b.set(0x05, &[7 << 29 | 1 << 18, 0, 0, 0, 0, 0]);
    b.set(0x04, &[0, 0]);
    b.set(0x24, &[BLENDING as u32]);
    b.set(0x23, &[DEPTH_RANGE as u32]);
    let mut varyings = [0; 13];
    varyings[0] = 0x40_0810;
    b.set(0x1f, &varyings);
    b.set(
        0x20,
        &[
            PROGRAM as u32,
            1 << 18,
            0,
            39 << 24 | 1 << 10 | 2, // 40 threads: odd here (11.2.2)
            6 << 16,
            0,
            0,
        ],
    );
    b.set(
        0x09,
        &[
            0x0200_0000,
            0x2222_0000,
            0x02f6_0000,
            0x1123_0000,
            0x02f6_0004,
            0x1123_0000,
        ],
    );
    let corners = state + CORNERS as u32;
    b.set(0x08, &[0x4008, corners, corners + 31, 0]);
    b.set(0x2a, &[BINDING as u32]);
    let (w, h, shape) = to.map_or((32, 32, 4), |(s, _)| (s.w, s.h, 15));
    b.close((w, h), shape, 3, serial)
}

#[cfg(test)]
#[path = "gen7_tests.rs"]
pub mod tests;
