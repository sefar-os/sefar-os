// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Copies by the blitter: window layers into the scene, the scene to the
//! screen. Tints need the render engine (`draw.rs`), which runs the same way,
//! and so does what programs draw (`card.rs`).
//!
//! The blitter is used in its ring mode (volume 2c, GFX_MODE bit 15 clear;
//! volume 6, "Ring Buffer Scheduling"): one page of commands, started and
//! switched off again for each job. The driver owns the graphics addresses
//! above the CPU's window. What the card can reach through them is decided
//! by the kernel (VT-d): this driver's pages, the banks of the picture, the
//! firmware's memory.
use super::{Done, Io, PAGE, Rect, Stages, times::lap, wait};

#[path = "card.rs"]
pub mod card;
#[path = "draw.rs"]
mod draw;
#[path = "private.rs"]
mod private;

/// Graphics addresses. The ring must lie below 512 MiB, the CPU's window
/// ends at 256 MiB, and the smallest address table covers 1 GiB.
pub const OWN: u32 = 384 << 20;
const BANK: u32 = 400 << 20;
const BANK_STEP: u32 = 80 << 20;
/// Scene and layer.
pub const BANKS: usize = 2;
pub const END: u32 = BANK + BANKS as u32 * BANK_STEP;
/// Entries after a picture that the display may read ahead (volume 2c,
/// PLANE_SURF).
pub const AHEAD: u32 = 136;

/// This driver's pages for the engines, in this order from `OWN`.
pub const PAGES: usize = CONTEXT + CONTEXT_PAGES;
const RING: usize = 0;
const STATUS: usize = 1;
const FENCE: usize = 2;
const SOURCE: usize = 3;
const TARGET: usize = 4;
/// Where every unused address of ours leads.
const SCRATCH: usize = 5;
/// The pointer's picture: 64 x 64 pixels, four pages.
const POINTER: usize = 6;
const DRAW_RING: usize = 10;
const DRAW_STATUS: usize = 11;
const STATE: usize = 12;
/// What the test of private address tables needs.
const SPACES: usize = 13;
/// Where the render engine may keep its state (volume 6, "Overall Context
/// Layout": 19 pages in ring mode), with room to spare.
const CONTEXT: usize = SPACES + 2 * private::EACH;
const CONTEXT_PAGES: usize = 32;
/// Where the display finds it. It starts on 64 KiB, and the pages after it
/// lead somewhere (volume 2c, CUR_BASE): to the scratch page.
pub const POINTER_AT: u32 = OWN + (1 << 20);

/// An engine's ring: its registers (volume 2c, "..._BCSUNIT" and
/// "..._RCSUNIT"), its pages, and the word it writes when done.
#[derive(Clone, Copy)]
struct Ring {
    base: u32,
    page: usize,
    status: usize,
    fence: usize,
    /// Another page where the fence may come out.
    or_in: usize,
    limit_us: u64,
    name: &'static str,
}
const BLIT: Ring = Ring {
    base: 0x2_2000,
    page: RING,
    status: STATUS,
    fence: 0,
    or_in: FENCE,
    limit_us: JOB_US,
    name: "copy",
};
const DRAW: Ring = Ring {
    base: 0x2000,
    page: DRAW_RING,
    status: DRAW_STATUS,
    fence: 32,
    or_in: FENCE,
    limit_us: JOB_US,
    name: "drawing",
};
impl Ring {
    fn at(self, register: u32) -> u32 {
        self.base + register
    }
}
const TAIL: u32 = 0x30;
const HEAD: u32 = 0x34;
const START: u32 = 0x38;
const CTL: u32 = 0x3c;
const STATUS_AT: u32 = 0x80;
const MODE: u32 = 0x9c;
const STOP: u32 = 1 << 8;
const IDLE: u32 = 1 << 9;
const GFX_MODE: u32 = 0x29c;
/// Execution lists, and address tables per process.
const OTHER_MODES: u32 = 1 << 15 | 1 << 9;
/// Memory type of the address table's entries: 8 bits each, the lowest for
/// the graphics table, whose entries carry none (that it is this one is
/// not in the volumes).
const PAT: u32 = 0x40e0;
/// The blitter's own choice of caching. Bits 1:0: 0 as in the address
/// table, 1 not cached.
const MOCS: u32 = 0xcc00;

/// The first address that led nowhere since it was cleared (volume 2c,
/// "FAULT_REG", "FAULT_TLB_RD_DATA0"): what kind, and where.
const FAULT: u32 = 0x4094;
const FAULT_AT: u32 = 0x4b10;

/// Rings of the render, video and enhancement engines.
const OTHER_RINGS: [u32; 4] = [0x203c, 0x1_203c, 0x1_a03c, 0x1_c03c];

/// Power domains: request, answer. The requests other than the first are
/// not in the volumes. The blitter is in the first, the render engine in
/// the second; all are asked for, and only the first must answer.
const DOMAINS: [(u32, u32); 3] = [(0xa188, 0x13_0044), (0xa278, 0xd84), (0xa270, 0xd88)];
const WAKE_US: u64 = 50_000;
const JOB_US: u64 = 100_000;

const GUARD: u32 = 0x5522_ee99;

/// 32-bit pixels in graphics space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub at: u32,
    pub w: u32,
    pub h: u32,
    pub pitch: u32,
}

impl Surface {
    /// Within the blitter's 16-bit signed coordinates and line lengths.
    /// Volume 11 asks for lines of a multiple of 16 bytes.
    pub fn new(at: u32, w: u32, h: u32, pitch: u32) -> Option<Self> {
        let end = u64::from(at) + u64::from(pitch) * u64::from(h);
        ((1..=8191).contains(&w)
            && (1..=8191).contains(&h)
            && pitch >= w * 4
            && pitch <= 32752
            && pitch.is_multiple_of(16)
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
fn own(page: usize) -> u32 {
    OWN + page as u32 * PAGE
}
fn bank(n: usize) -> u32 {
    BANK + n as u32 * BANK_STEP
}

// ---- Before the kernel is asked for memory ----

/// Does an entry lead into memory the firmware keeps for the card?
fn inside(entry: u64, kept: &[(u64, u64)]) -> bool {
    // Bits 38:12 are the address, bit 0 says that there is one.
    let at = entry & 0x7f_ffff_f000;
    entry != u64::MAX && entry & 1 != 0 && kept.iter().any(|&(a, b)| at >= a && at + 4096 <= b)
}

/// Would the screen still have its picture once the card reaches nothing
/// but `kept`? Only reads. Returns how many of the entries read ahead lead
/// elsewhere; `pad` changes them.
pub fn picture_is_kept(
    io: &impl Io,
    kept: &[(u64, u64)],
    window: u64,
    at: u32,
    len: u32,
) -> Done<u32> {
    let mut on = 0;
    for pipe in [0, 0x1000, 0x2000] {
        let plane = |n: u32| io.reg(0x7_0180 + pipe + n * 0x100) >> 31;
        if plane(1) | plane(2) != 0 || io.reg(0x7_0080 + pipe) & 0x3f != 0 {
            return Err("the firmware uses a pointer or an overlay");
        }
        on += plane(0);
    }
    if on != 1 {
        return Err("more than one screen is on");
    }
    if io.reg(0x4_3208) >> 31 != 0 {
        return Err("the picture is compressed");
    }
    let (first, end) = (at / PAGE, (at + len).div_ceil(PAGE));
    if window > u64::from(OWN) || (end + AHEAD) * PAGE > OWN {
        return Err("the CPU's window leaves no room for the engine");
    }
    if !(first..end).all(|p| inside(io.entry(p), kept)) {
        return Err("the picture is not in the card's reserved memory");
    }
    Ok((end..end + AHEAD)
        .filter(|&p| !inside(io.entry(p), kept))
        .count() as u32)
}

/// The display flickers when VT-d stops what it reads ahead (workaround
/// 1131): those entries lead to one page of ours. `memory` as in `start`.
pub fn pad(io: &mut impl Io, kept: &[(u64, u64)], at: u32, len: u32, memory: u64) {
    let end = (at + len).div_ceil(PAGE);
    for p in end..end + AHEAD {
        if !inside(io.entry(p), kept) {
            io.set_entry(p, (memory + SCRATCH as u64 * 4096) | 1);
        }
    }
    let _ = io.entry(end);
}

/// Which power domains to ask for.
type Asked = [bool; DOMAINS.len()];

/// Keep the engines awake during `f`. A domain that does not answer is
/// not asked again.
fn awake<T, D: Io>(io: &mut D, asked: &mut Asked, f: impl FnOnce(&mut D) -> Done<T>) -> Done<T> {
    // The firmware may have left them awake: then they stay so.
    let mut mine = *asked;
    for (mine, (_, answer)) in mine.iter_mut().zip(DOMAINS) {
        *mine &= io.reg(answer) & 1 == 0;
    }
    for ((ask, _), _) in DOMAINS.iter().zip(mine).filter(|d| d.1) {
        io.write(*ask, 1 << 16 | 1);
    }
    let mut up = true;
    for (n, &(ask, answer)) in DOMAINS.iter().enumerate() {
        if !asked[n] {
            continue;
        }
        // Asked once more: an answer can get lost.
        let there = wait(io, answer, 1, 1, WAKE_US) || {
            io.write(ask, 1 << 16);
            wait(io, answer, 1, 0, WAKE_US);
            io.write(ask, 1 << 16 | 1);
            wait(io, answer, 1, 1, WAKE_US)
        };
        if !there {
            io.say(format_args!("power domain {} does not answer", n));
            up &= n != 0;
            // Not kept waiting for, neither now nor in later jobs.
            io.write(ask, 1 << 16);
            (mine[n], asked[n]) = (false, n == 0);
        }
    }
    let result = if up {
        f(io)
    } else {
        Err("the engine does not wake up")
    };
    for ((ask, answer), _) in DOMAINS.iter().zip(mine).filter(|d| d.1) {
        io.write(*ask, 1 << 16);
        // One that stays awake only costs power.
        wait(io, *answer, 1, 0, WAKE_US);
    }
    result
}

/// Wake the blitter and see whether it is free and in ring mode. Nothing
/// is started and no memory is used.
pub fn look(io: &mut impl Io) -> Done {
    awake(io, &mut [true; DOMAINS.len()], |io| {
        io.say(format_args!(
            "blitter: mode {:#x}, run {:#x}, ring {:#x} from {:#x} at {:#x}/{:#x}, caching {:#x} {:#x}",
            io.reg(BLIT.at(GFX_MODE)),
            io.reg(BLIT.at(MODE)),
            io.reg(BLIT.at(CTL)),
            io.reg(BLIT.at(START)),
            io.reg(BLIT.at(HEAD)),
            io.reg(BLIT.at(TAIL)),
            io.reg(PAT),
            io.reg(MOCS)
        ));
        if io.reg(BLIT.at(GFX_MODE)) == u32::MAX {
            return Err("the engine's registers do not answer");
        }
        if io.reg(BLIT.at(GFX_MODE)) & OTHER_MODES != 0 {
            return Err("the firmware left the engine in another mode");
        }
        let busy = |&r: &u32| io.reg(r) != u32::MAX && io.reg(r) & 1 != 0;
        if OTHER_RINGS.iter().any(busy) {
            return Err("another engine is in use");
        }
        Ok(())
    })
}

// ---- The blitter ----

/// A register that must read back what was written.
fn set(io: &mut impl Io, r: u32, v: u32) -> Done {
    io.write(r, v);
    if io.reg(r) != v {
        io.say(format_args!("{:#x} is {:#x}, not {:#x}", r, io.reg(r), v));
        return Err("a register of the engine did not take its value");
    }
    Ok(())
}

fn stop(io: &mut impl Io, ring: Ring) -> Done {
    io.write(ring.at(MODE), STOP << 16 | STOP);
    if !wait(io, ring.at(MODE), STOP | IDLE, STOP | IDLE, 2000) {
        return Err("the engine does not stop");
    }
    Ok(())
}
fn go(io: &mut impl Io, ring: Ring) -> Done {
    io.write(ring.at(MODE), STOP << 16);
    if !wait(io, ring.at(MODE), STOP, 0, 2000) {
        return Err("the engine stays stopped");
    }
    Ok(())
}
/// Stopped, off, and ready to be started again, with head and tail at 0.
fn off(io: &mut impl Io, ring: Ring) -> Done {
    let stopped = stop(io, ring);
    // Off with something left to do an engine never counts as idle, and the
    // card's power control waits for that (RING_BUFFER_CTL).
    let head = io.reg(ring.at(HEAD)) & 0x1f_fffc;
    if io.reg(ring.at(CTL)) & 1 != 0 && io.reg(ring.at(TAIL)) != head {
        io.write(ring.at(TAIL), head);
    }
    // Off even if it hangs: nothing new is read.
    io.write(ring.at(CTL), 0);
    // With nothing between the two, for the same reason.
    io.write(ring.at(TAIL), 0);
    io.write(ring.at(HEAD), 0);
    stopped?;
    if !wait(io, ring.at(CTL), 1, 0, 2000) {
        return Err("the ring stays on");
    }
    go(io, ring)
}

/// Run the ring's first `words`, which end with writing `serial` to the
/// fence, and leave the engine off.
fn run(io: &mut impl Io, ring: Ring, words: usize, serial: u32) -> Done {
    io.publish(ring.page, words);
    let tail = words as u32 * 4;
    let mut work = || {
        stop(io, ring)?;
        // They were left so (`off`).
        if io.reg(ring.at(TAIL)) != 0 || io.reg(ring.at(HEAD)) & 0x1f_fffc != 0 {
            return Err("the ring is not empty");
        }
        set(io, ring.at(START), own(ring.page))?;
        set(io, ring.at(STATUS_AT), own(ring.status))?;
        set(io, ring.at(CTL), 1)?; // one page, on
        go(io, ring)?;
        io.write(ring.at(TAIL), tail);
        let start = io.now();
        loop {
            // Volume 2a calls bit 2 of the fence's address the table to
            // use for one engine and part of the address for another:
            // either word will do.
            let there = |page| (0..2).any(|w| io.load(page, ring.fence + w) == serial);
            if (there(FENCE) || ring.or_in != FENCE && there(ring.or_in))
                && io.reg(ring.at(HEAD)) & 0x1f_fffc == tail
            {
                return Ok(());
            }
            if io.now().wrapping_sub(start) >= ring.limit_us {
                io.say(format_args!(
                    "{} job {} stuck: head {:#x} of {:#x} (next {:#x}), at {:#x}, error {:#x}, \
                     fence {:#x} {:#x}, run {:#x}, units {:#x}",
                    ring.name,
                    serial,
                    io.reg(ring.at(HEAD)),
                    tail,
                    io.load(ring.page, (io.reg(ring.at(HEAD)) as usize & 0xffc) / 4),
                    io.reg(ring.at(0x74)),
                    io.reg(ring.at(0xb0)),
                    io.load(FENCE, ring.fence),
                    io.load(FENCE, ring.fence + 1),
                    io.reg(ring.at(MODE)),
                    // Which units are done. Not in these volumes; only read.
                    io.reg(ring.at(0x6c))
                ));
                // The same: the last command's first word, and why it was
                // refused if it was.
                io.say(format_args!(
                    "{} job {}: command {:#x}, refused {:#x}, faults {:#x} {:#x} {:#x}",
                    ring.name,
                    serial,
                    io.reg(ring.at(0x68)),
                    io.reg(ring.at(0x64)),
                    io.reg(FAULT),
                    io.reg(FAULT_AT),
                    io.reg(FAULT_AT + 4)
                ));
                return Err("the engine did not finish in time");
            }
            io.meanwhile();
            core::hint::spin_loop();
        }
    };
    let done = work();
    off(io, ring)?;
    done
}

/// The engines after their test.
pub struct Engine {
    /// The render engine passed too, and every tint since.
    pub draws: Done,
    /// The render engine works only with a place to keep its state.
    pub(super) context: bool,
    serial: u32,
    /// A job did not end as it should: nothing more is sent.
    failed: bool,
    /// Pages of each bank in graphics space.
    banks: [u32; BANKS],
    /// Card address of the first own page.
    memory: u64,
    domains: Asked,
    /// Since somebody last took them: jobs to the screen, from windows,
    /// tints, for programs.
    pub spent: [Stages; 4],
    /// Microseconds the engines worked, all jobs together.
    pub worked: u64,
    now: Stages,
    restarts: u32,
    /// Commands that go in front of the next list.
    ahead: Option<card::Ahead>,
    /// What the tests found out: the way the near side is, whether all
    /// pictures with programs were right, how an address table is loaded.
    near: u32,
    three: bool,
    /// Textures came out right too.
    looks: bool,
    /// What else of a pixel program came out right.
    uses: card::eu::Uses,
    /// And of the rest: mixing, parts, levels, cubes.
    more: card::three::More,
    /// What a vertex program may use; none: the CPU runs them.
    vertices: Option<card::eu::Uses>,
    /// And of what else a page's drawing has.
    pub rest: card::Rest,
    route: Option<card::private::Route>,
    apps: card::apps::Apps,
    pace: card::clock::Pace,
}

impl Engine {
    /// Take the graphics space above the CPU's window and test a copy on
    /// pages of our own. `memory`: card address of `PAGES` pages in one
    /// piece. A driver that starts after another one died finds the same
    /// layout and writes it anew.
    pub fn start(io: &mut impl Io, memory: u64) -> Done<Self> {
        if memory == 0 || memory % 4096 != 0 || (memory + PAGES as u64 * 4096) >> 39 != 0 {
            return Err("bad memory for the engine");
        }
        let mut e = Self {
            draws: Err("not tested"),
            context: false,
            serial: 0,
            failed: false,
            banks: [0; BANKS],
            memory,
            domains: [true; DOMAINS.len()],
            spent: [Stages::default(); 4],
            worked: 0,
            now: Stages::default(),
            restarts: 0,
            ahead: None,
            near: 1,
            three: false,
            looks: false,
            uses: Default::default(),
            more: Default::default(),
            vertices: None,
            rest: Default::default(),
            route: None,
            apps: Default::default(),
            pace: Default::default(),
        };
        let mut asked = e.domains;
        awake(io, &mut asked, |io| {
            off(io, BLIT)?;
            for p in OWN / PAGE..END / PAGE {
                io.set_entry(p, e.scratch());
            }
            for p in 0..PAGES {
                io.set_entry(own(p) / PAGE, (memory + p as u64 * 4096) | 1);
            }
            for p in 0..4 {
                let card = memory + (POINTER + p) as u64 * 4096;
                io.set_entry(POINTER_AT / PAGE + p as u32, card | 1);
            }
            let good = |p: usize| io.entry(own(p) / PAGE) == (memory + p as u64 * 4096) | 1;
            if !(0..PAGES).all(good) || io.entry(END / PAGE - 1) != e.scratch() {
                return Err("the graphics address table cannot be written");
            }
            // The display reads memory, not the CPU's last cache, so the
            // blitter must not leave pixels there.
            let v = io.reg(PAT);
            set(io, PAT, v & !0xff)?;
            let v = io.reg(MOCS);
            set(io, MOCS, v & !3 | 1)?;
            for w in 0..1024 {
                io.store(FENCE, w, 0);
            }
            io.publish(FENCE, 1024);
            e.test(io)
        })?;
        e.domains = asked;
        e.try_drawing(io)?;
        Ok(e)
    }

    fn scratch(&self) -> u64 {
        (self.memory + SCRATCH as u64 * 4096) | 1
    }

    /// Let the blitter reach bank `n` at card address `card`.
    pub fn attach(&mut self, io: &mut impl Io, n: usize, card: u64, bytes: u64) -> Done {
        let pages = bytes.div_ceil(4096);
        if n >= BANKS
            || self.banks[n] != 0
            || card % 4096 != 0
            || pages * 4096 > u64::from(BANK_STEP)
            || card
                .checked_add(pages * 4096)
                .is_none_or(|end| end >> 39 != 0)
        {
            return Err("bad bank");
        }
        self.banks[n] = pages as u32;
        let first = bank(n) / PAGE;
        let entry = |p: u32| (card + u64::from(p) * 4096) | 1;
        for p in 0..pages as u32 {
            io.set_entry(first + p, entry(p));
        }
        if (0..pages as u32).any(|p| io.entry(first + p) != entry(p)) {
            return Err("the graphics address table cannot be written");
        }
        Ok(())
    }

    /// Before the banks go. The blitter is off between jobs and forgets
    /// their addresses at the end of each.
    pub fn detach(&mut self, io: &mut impl Io) {
        for n in 0..BANKS {
            for p in 0..core::mem::take(&mut self.banks[n]) {
                io.set_entry(bank(n) / PAGE + p, self.scratch());
            }
        }
        let _ = io.entry(OWN / PAGE);
    }

    /// The pointer's pixels, with opacity in the top byte.
    pub fn draw_pointer(&mut self, io: &mut impl Io, pixel: impl Fn(usize, usize) -> u32) {
        for i in 0..64 * 64 {
            io.store(POINTER + i / 1024, i % 1024, pixel(i % 64, i / 64));
        }
        (0..4).for_each(|p| io.publish(POINTER + p, 1024));
    }

    fn job<D: Io>(&mut self, io: &mut D, f: impl FnOnce(&mut Self, &mut D) -> Done) -> Done {
        if self.failed {
            return Err("the engine is not used any more");
        }
        self.desktop_next(io);
        let mut asked = self.domains;
        let done = awake(io, &mut asked, |io| f(self, io));
        self.domains = asked;
        self.failed = done.is_err();
        done
    }

    /// One XY_SRC_COPY_BLT, then a flush that forgets the addresses and
    /// writes the fence (volume 2a). The surfaces never overlap.
    fn send(&mut self, io: &mut impl Io, d: Surface, s: Surface, r: Rect, x: u32, y: u32) -> Done {
        if !s.holds(r) || !d.holds(Rect { x, y, ..r }) {
            return Err("a copy outside its picture");
        }
        self.serial = self.serial.checked_add(1).ok_or("too many jobs")?;
        let words = [
            // 2D, opcode 0x53, all four channels, 8 more words.
            0x54f0_0008,
            // 32 bits a pixel, copy, bytes from line to line.
            0x03cc_0000 | d.pitch,
            corner(x, y),
            corner(x + r.w, y + r.h),
            d.at,
            0,
            corner(r.x, r.y),
            s.pitch,
            s.at,
            0,
            // MI_FLUSH_DW: forget addresses, write one word.
            0x1304_4002,
            own(FENCE) | 4,
            0,
            self.serial,
        ];
        for (i, w) in words.into_iter().enumerate() {
            io.store(RING, i, w);
        }
        let mut at = io.now();
        let done = run(io, BLIT, words.len(), self.serial);
        lap(io, &mut at, &mut self.worked);
        done
    }

    /// Scene to the screen.
    pub fn present(&mut self, io: &mut impl Io, screen: Surface, r: Rect) -> Done {
        let scene = self.surface(0, screen)?;
        if !scene.holds(r) {
            return Err("a copy outside its picture");
        }
        self.job(io, |e, io| {
            io.flush(0, scene.pitch, r);
            e.send(io, screen, scene, r, r.x, r.y)
        })
    }

    /// Window layer to the scene.
    pub fn compose(&mut self, io: &mut impl Io, screen: Surface, r: Rect, x: u32, y: u32) -> Done {
        let (scene, layer) = (self.surface(0, screen)?, self.surface(1, screen)?);
        let to = Rect { x, y, ..r };
        if !scene.holds(to) || !layer.holds(r) {
            return Err("a copy outside its picture");
        }
        self.job(io, |e, io| {
            io.flush(1, layer.pitch, r);
            // Neighbours in the same cache lines are written back first,
            // and what the CPU read ahead meanwhile is dropped after.
            io.flush(0, scene.pitch, to);
            e.send(io, scene, layer, r, x, y)?;
            io.flush(0, scene.pitch, to);
            Ok(())
        })
    }

    /// Bank `n` as a picture as large as the screen, without padding.
    fn surface(&self, n: usize, screen: Surface) -> Done<Surface> {
        Surface::new(bank(n), screen.w, screen.h, screen.w * 4)
            .filter(|s| u64::from(s.pitch) * u64::from(s.h) <= u64::from(self.banks[n]) * 4096)
            .ok_or("no such bank")
    }

    fn test(&mut self, io: &mut impl Io) -> Done {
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
        self.send(io, page(TARGET), page(SOURCE), r, 4, 4)?;
        for i in 0..1024 {
            let inside = (4..28).contains(&(i % 32)) && (4..28).contains(&(i / 32));
            let want = if inside { pattern(i) } else { GUARD };
            let got = io.load(TARGET, i);
            if got != want {
                io.say(format_args!(
                    "copy test: pixel {},{} is {:#x}, not {:#x}",
                    i % 32,
                    i / 32,
                    got,
                    want
                ));
                return Err("the copy test has wrong pixels");
            }
        }
        Ok(())
    }
}
