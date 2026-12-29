// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A model of the card for tests on any computer, written from the tables
//! of the Kaby Lake volumes: registers that count only from the next frame,
//! power domains, the address table with its cache, the blitter's words.
//! It checks the driver against how those tables were read, not against a
//! real card.
use super::{
    copy::{self, *},
    gen7::tests::{HashMap, Lines},
    pointer,
    screen::Screen,
    *,
};
use copy::card::{PAGES as OWN_PAGES, apps};
use std::cell::{Cell, RefCell};

#[path = "draw_tests.rs"]
mod drawing;
#[path = "private_tests.rs"]
mod private;
#[path = "programs_model.rs"]
pub mod programs;

const FRAME: u64 = 16_667;
const KEPT: (u64, u64) = (0x8b80_0000, 0x8f80_0000);
/// Pages of the tests with programs.
pub const PICTURES: u64 = 0x30_0000;
/// For programs that draw: tables, work, depths, and the memory of each.
pub const SPACES_AT: u64 = 0x2000_0000;
pub const WORK_AT: u64 = 0x2100_0000;
pub const DEPTHS_AT: u64 = 0x2200_0000;
pub const OWNED: u64 = 0x3000_0000;
/// Where the kernel gives a card its pages: below 4 GiB. What programs of
/// the desktop own lies above: entries are 64 bits wide here.
const OURS: u64 = 0x5340_0000;
const BANK_AT: [u64; 2] = [0x2_1000_0000, 0x3_5000_0000];
const RING: u32 = 0x2_2000;
const ASLEEP: u32 = 0;

#[derive(Default)]
struct Display {
    pipe: u32,
    /// The scaler registers of this pipe.
    ps: u32,
    active: (u32, u32),
    written: HashMap<u32, u32>,
    live: HashMap<u32, u32>,
    plane: Option<Vec<(u32, u32)>>,
    scaler_armed: bool,
    frames: u64,
    /// Every frame the monitor got: the picture's size, none if black.
    shown: Vec<Option<(u32, u32)>>,
    frozen: bool,
    /// Do not check the frames without a picture.
    slow: bool,
    /// The pointer's registers wait for its address.
    pointer_armed: bool,
    /// Every place the pointer was seen at.
    pointer_seen: Vec<u32>,
    /// Pixels come too late from now on.
    late: bool,
    events: u32,
}

const PLANE: [u32; 5] = [0x7_0180, 0x7_0188, 0x7_018c, 0x7_0190, 0x7_01a4];

fn pair(v: u32) -> (u32, u32) {
    (v >> 16, v & 0xffff)
}

impl Display {
    fn owns(&self, r: u32) -> bool {
        (0x6_0000..0x8_0000).contains(&r)
    }
    fn written(&self, r: u32) -> u32 {
        self.written.get(&r).copied().unwrap_or(0)
    }
    fn write(&mut self, r: u32, v: u32) {
        self.written.insert(r, v);
        let (at, ps) = (self.pipe * 0x1000, self.ps);
        if r == 0x7_019c + at {
            let now = |&p: &u32| (p + at, self.written(p + at));
            self.plane = Some(PLANE.iter().map(now).collect());
        } else if PLANE.contains(&r.wrapping_sub(at)) {
            self.plane = None;
        } else if r == ps + 0x74 {
            self.scaler_armed = true;
        } else if (ps + 0x60..ps + 0x98).contains(&r) {
            self.scaler_armed = false;
        } else if r == 0x7_0084 + at {
            self.pointer_armed = true;
        } else if (0x7_0080 + at..0x7_0180 + at).contains(&r) {
            assert_ne!(r, 0x7_0184 + at);
            if r != 0x7_0088 + at {
                self.pointer_armed = false;
            }
        } else {
            assert_eq!(r, 0x6_001c + at, "a display register nobody should write");
        }
    }
    /// The pointer in this frame, checked against volumes 2c and 12.
    fn pointer(&mut self, at: u32, source: (u32, u32), on: bool) {
        if std::mem::take(&mut self.pointer_armed) {
            for r in [0x7_0080, 0x7_0084, 0x7_0140, 0x7_017c] {
                self.live.insert(r + at, self.written(r + at));
            }
        }
        let live = |r: u32| self.live.get(&(r + at)).copied().unwrap_or(0);
        if live(0x7_0080) & 0x3f == 0 {
            self.written.insert(0x7_00ac + at, 0);
            return;
        }
        let base = live(0x7_0084);
        self.written.insert(0x7_00ac + at, base);
        assert!(on, "a pointer without a picture");
        assert_eq!(live(0x7_0080), 0x27);
        assert_eq!(base % (64 << 10), 0);
        let place = self.written(0x7_0088 + at);
        assert!(
            place & 0x1fff < source.0 && place >> 16 < source.1,
            "outside"
        );
        self.pointer_seen.push(place);
        // Its part of the buffer: enough, inside, nobody else's.
        let part = |v: u32| (v & 0x3ff, v >> 16 & 0x3ff);
        let (from, to) = part(live(0x7_017c));
        assert!(to + 1 - from >= 8 && to < 892);
        let (a, b) = part(self.written(0x7_027c + at));
        assert!(to < a || from > b, "the picture's part of the buffer");
        // The first watermark on and smaller than that, the others off.
        let mark = live(0x7_0140);
        assert!(mark >> 31 == 1 && mark & 0x3ff >= 5 && mark & 0x3ff < to + 1 - from);
        for r in (0x7_0144..0x7_0160).step_by(4).chain([0x7_0168]) {
            assert_eq!(self.written(r + at) >> 31, 0);
        }
        if self.late {
            self.events |= 1 << 31;
        }
    }
    fn until(&mut self, now: u64) {
        while !self.frozen && self.frames < now / FRAME {
            self.frames += 1;
            self.frame();
        }
    }
    fn frame(&mut self) {
        let (at, ps) = (self.pipe * 0x1000, self.ps);
        if let Some(p) = self.plane.take() {
            self.live.extend(p);
        }
        if std::mem::take(&mut self.scaler_armed) {
            for r in [ps + 0x70, ps + 0x74, ps + 0x80] {
                self.live.insert(r, self.written(r));
            }
        }
        self.live.insert(0x6_001c + at, self.written(0x6_001c + at));
        let live = |r: u32| self.live.get(&r).copied().unwrap_or(0);
        let on = live(0x7_0180 + at) >> 31 != 0;
        let (w, h) = pair(live(0x6_001c + at));
        let source = (w + 1, h + 1);
        let v = live(0x7_0190 + at);
        let size = ((v & 0xffff) + 1, (v >> 16) + 1);
        self.shown.push(on.then_some(size));
        if self.slow && !on {
            return;
        }
        let ctrl = live(ps + 0x80);
        if ctrl == 0 {
            assert_eq!(source, self.active, "no scaler, another size");
        } else {
            assert_eq!(ctrl, 1 << 31, "scaler bits");
            let ((x, y), (w, h)) = (pair(live(ps + 0x70)), pair(live(ps + 0x74)));
            assert!(x + w <= self.active.0 && y + h <= self.active.1, "outside");
            assert!(x + w <= 0x1fff && y + h <= 0xfff);
            assert!(source.0 >= 8 && source.1 >= 8 && source.0 <= 4096);
            assert!(w >= source.0 && h >= source.1, "made smaller");
        }
        if on {
            assert_eq!(size, source, "the plane does not fill the pipe");
            assert!((live(0x7_0188 + at) & 0x3ff) * 64 >= size.0 * 4);
        }
        self.pointer(at, source, on);
    }
}

#[derive(Default)]
pub struct Card {
    pub regs: HashMap<u32, u32>,
    display: RefCell<Display>,
    table: HashMap<u32, u64>,
    /// Addresses the blitter remembers until it is told to forget.
    remembered: HashMap<u32, u64>,
    pub memory: HashMap<u64, [u32; 1024]>,
    /// Words of the driver's own pages that are not in memory yet.
    cached: RefCell<HashMap<usize, Box<[Option<u32>; 1024]>>>,
    pub time: Cell<u64>,
    /// Time a register write takes.
    write_us: u64,
    /// Card address ranges the kernel gave.
    pub given: Vec<(u64, u64)>,
    last_given: Cell<usize>,
    pub stopped: usize,
    jobs: usize,
    pub flushed: Vec<(usize, Rect)>,
    hang: bool,
    wrong_pixel: Option<u32>,
    /// The same for the render engine.
    hang_drawing: bool,
    /// Then the blitter hangs too, until the render engine is reset.
    hang_spreads: bool,
    /// Resets of the render engine.
    pub restarts: Vec<u32>,
    wrong_tint: Option<u32>,
    stuck: Vec<u32>,
    /// Requests to wake that go unanswered, per domain.
    deaf: [u32; 3],
    /// Bit 2 of the fence's address is part of it.
    long_fence: bool,
    /// The private directories that count now, and what was remembered of
    /// their entries.
    private: Option<[u64; 4]>,
    /// The private tables that were on last.
    last_private: Option<[u64; 4]>,
    private_remembered: HashMap<u32, u64>,
    pub ill: Ill,
    /// Which halves were written since the last load, and what was loaded
    /// first of all.
    halves: u32,
    first: Option<[u64; 4]>,
    /// Until the next reset.
    hang_now: bool,
    /// Nothing is drawn before the engine has a place for its state.
    pub needs_context: bool,
    pub marks: RefCell<Vec<String>>,
    /// What it was told of failures.
    pub told: RefCell<Vec<Told>>,
    /// The engine allowed to sleep while it was busy.
    pub dropped: usize,
    /// After so many private draws, those only hang.
    pub patience: Option<u32>,
    /// It never forgets a private address.
    pub remembers: bool,
    /// This pixel of private draws comes out wrong.
    pub wrong_inside: Option<u32>,
    /// Words of programs' banks in the CPU's caches, which no engine sees.
    lines: RefCell<Lines>,
    /// Of the flushes of those banks this one is left out, and from there
    /// on every so many.
    pub skips: Option<(usize, usize)>,
    skipped: usize,
    /// Where the memory of programs is, for the banks after the desktop's.
    owned: [u64; apps::MOST],
    /// Where the pointer goes during the next jobs.
    pub moves: Vec<(u32, u32)>,
    /// Every list with a draw, while somebody wants them.
    pub lists: Option<Vec<Vec<Vec<u32>>>>,
    /// So much longer each of those takes.
    pub pace: u64,
    /// Draws with programs as this one does, once it is told in its words;
    /// what it does wrong, this one does wrong.
    art: gen7::tests::Card,
    sent: Sent,
}
impl std::ops::Deref for Card {
    type Target = gen7::tests::Card;
    fn deref(&self) -> &Self::Target {
        &self.art
    }
}
impl std::ops::DerefMut for Card {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.art
    }
}

pub struct Told {
    pub step: Step,
    pub line: String,
}

/// Everything the driver told the card, in order, as one number. With a
/// file's name in `SEFAR_SENT` it goes there for each card
/// (scripts/gen7-sent.sh): what the real card has drawn must not change
/// because something was added.
#[derive(Default)]
struct Sent(Cell<u64>);
impl Sent {
    fn add(&self, words: [u64; 3]) {
        let all = words.iter().fold(self.0.get(), |all, &w| {
            (all.rotate_left(7) ^ w).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ all >> 41
        });
        self.0.set(all | 1 << 63);
    }
}
impl Drop for Sent {
    fn drop(&mut self) {
        let (Ok(file), all @ 1..) = (std::env::var("SEFAR_SENT"), self.0.get()) else {
            return;
        };
        use std::io::Write;
        thread_local!(static CARDS: Cell<u32> = const { Cell::new(0) });
        let n = CARDS.replace(CARDS.get() + 1);
        let test = std::thread::current();
        let line = format!("{} {n} {all:016x}\n", test.name().unwrap_or("?"));
        let mut to = std::fs::File::options();
        let mut to = to.create(true).append(true).open(file).unwrap();
        to.write_all(line.as_bytes()).unwrap();
    }
}

/// What can be wrong with private tables.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ill {
    #[default]
    No,
    /// The bit does not stay.
    NoBit,
    /// Loading by commands, or in any way, does nothing.
    DeafCommands,
    Deaf,
    /// It hangs when they are loaded by commands, or in any way.
    HangsByCommands,
    Hangs,
    /// The first program's table stays in use.
    KeepsFirst,
    /// What was remembered stays, although it is told to forget.
    Remembers,
    /// The shared table does not come back, but by a reset.
    Stays,
    /// Not even so.
    StaysForGood,
    /// The fence goes through the private table.
    PrivateFence,
    /// They count only if the engine has a place for its state.
    NeedsContext,
}

const WAKE: [(u32, u32); 3] = [(0xa188, 0x13_0044), (0xa278, 0xd84), (0xa270, 0xd88)];

/// What the render engine has of these after it slept or was started anew.
const FORGOTTEN: [(u32, u32); 3] = [(0xc800, 0x30), (0xb020, 0x10_0000), (0x7004, 0x2980)];

impl Card {
    /// The firmware's picture is on and the kernel gave our pages.
    pub fn new(w: u32, h: u32) -> Self {
        Self::on(0, w, h, false)
    }
    fn on(pipe: u32, w: u32, h: u32, edp: bool) -> Self {
        let mut c = Self {
            write_us: 1,
            ..Self::default()
        };
        c.art.near_way = 1;
        let pitch = (w * 4).next_multiple_of(64);
        c.regs.extend(FORGOTTEN);
        c.regs.extend([
            (RING + 0x9c, 1 << 9),
            (0x209c, 1 << 9),
            (0x40e0, 0x0303_0303),
            (0xcc00, 0x30),
            // Left from the firmware: a ring that never ran.
            (RING + 0x34, 0x40),
            (0x4_4404 + pipe * 16, u32::MAX),
        ]);
        let at = pipe * 0x1000;
        let (ddi, timing, conf) = if edp {
            (0x6_f400, 0x6_f000, 0x7_f008)
        } else {
            (0x6_0400 + at, 0x6_0000 + at, 0x7_0008 + at)
        };
        let d = c.display.get_mut();
        (d.pipe, d.ps, d.active) = (pipe, 0x6_8100 + pipe * 0x800, (w, h));
        d.written.extend([
            (ddi, 0x9000_0000 | [0, 5, 6][pipe as usize] << 12),
            (timing, (w + 279) << 16 | (w - 1)),
            (timing + 0xc, (h + 44) << 16 | (h - 1)),
            (conf, 0xc000_0000),
            (0x6_001c + at, (w - 1) << 16 | (h - 1)),
            (0x7_0180 + at, 0x8400_0000),
            (0x7_0188 + at, pitch / 64),
            (0x7_0190 + at, (h - 1) << 16 | (w - 1)),
            // Volume 12, before the system starts: 160 blocks per pipe.
            (0x7_027c + at, (pipe * 160 + 159) << 16 | pipe * 160),
        ]);
        d.live = d.written.clone();
        for p in 0..(pitch * h).div_ceil(PAGE) + 64 {
            c.table.insert(p, KEPT.0 + u64::from(p) * 4096 | 1);
        }
        c.given.push((OURS, OURS + PAGES as u64 * 4096));
        c
    }
    pub fn give(&mut self, e: &mut Engine, w: u32, h: u32) {
        let bytes = u64::from(w * h * 4).next_multiple_of(4096);
        for (n, at) in BANK_AT.into_iter().enumerate() {
            self.given.push((at, at + bytes));
            e.attach(self, n, at, bytes).unwrap();
        }
    }
    fn display(&self) -> std::cell::RefMut<'_, Display> {
        let mut d = self.display.borrow_mut();
        d.until(self.time.get());
        d
    }
    pub fn plain(&self, r: u32) -> u32 {
        self.regs.get(&r).copied().unwrap_or(0)
    }
    /// Volume 2c, RING_BUFFER_CTL: an engine whose ring is off and has
    /// something left never comes to rest. Not even for a moment.
    fn rests(&self) {
        for ring in [RING, 0x2000] {
            let [tail, head, on] = [0x30, 0x34, 0x3c].map(|r| self.plain(ring + r));
            // (The firmware's own ring is not ours to judge.)
            assert!(
                self.jobs == 0 || on & 1 == 1 || head == tail,
                "{ring:#x} never idle"
            );
        }
    }
    fn awake(&self, r: u32) {
        let engine = (0x2000..0x8000).contains(&r)
            || (0xb000..0xe000).contains(&r) && !WAKE.iter().any(|w| w.1 == r)
            || (0x1_2000..0x3_0000).contains(&r);
        if engine {
            assert_eq!(self.plain(WAKE[0].1) & 1, 1, "{r:#x} asleep");
        }
    }

    // ---- What the blitter does ----

    /// Through the private tables, from memory: volume 5, 32-bit form.
    fn walk(&mut self, at: u32) -> Option<(u64, usize)> {
        let top = self.private.unwrap();
        let page = at / PAGE;
        let mut entry = top[at as usize >> 30] | 3;
        if let Some(&e) = self.private_remembered.get(&page) {
            entry = e;
        } else {
            for shift in [21, 12] {
                assert_eq!(entry & 3, 3, "absent or not to be written: {at:#x}");
                assert_eq!(entry & !0x7f_ffff_f003, 0, "{entry:#x}");
                let table = entry & !4095;
                assert!(self.gave(table), "tables that are not ours");
                let n = (at >> shift) as usize & 511;
                let m = self.memory.get(&table).expect("a table never written");
                entry = u64::from(m[n * 2 + 1]) << 32 | u64::from(m[n * 2]);
            }
            assert_eq!(entry & 3, 3, "absent or not to be written: {at:#x}");
        }
        self.private_remembered.insert(page, entry);
        let page = entry & !4095;
        if !self.gave(page) {
            self.stopped += 1; // VT-d
            return None;
        }
        Some((page, (at % PAGE / 4) as usize))
    }
    /// Is there nothing at `at` in the private tables that were on last, as
    /// they are in memory now?
    pub fn leads_nowhere(&mut self, at: u32) -> bool {
        assert!(self.private.is_none());
        self.private = self.last_private;
        self.private_remembered.clear();
        let [there, nowhere] = [at, 0].map(|at| self.walk(at).unwrap().0);
        self.private_remembered.clear();
        self.private = None;
        there == nowhere
    }
    /// Memory the kernel lets the card reach.
    fn gave(&self, page: u64) -> bool {
        let ok = |&(a, b): &(u64, u64)| page >= a && page + 4096 <= b;
        self.given.iter().any(ok)
    }
    /// Work with a private table: does the engine get stuck on it?
    fn stuck_inside(&mut self) -> bool {
        if self.private.is_none() {
            return false;
        }
        let stuck = self.patience == Some(0);
        self.patience = self.patience.map(|n| n.saturating_sub(1));
        stuck
    }

    /// A directory's half is written. The lower half of the first loads
    /// them all, and only then does the bit count.
    fn directory(&mut self, r: u32, v: u32, by_command: bool) {
        self.regs.insert(r, v);
        self.halves |= 1 << ((r - 0x2270) / 4);
        if r != 0x2270 {
            return;
        }
        assert_eq!(
            std::mem::take(&mut self.halves),
            0xff,
            "not all are written"
        );
        let half = |n: u32| u64::from(self.plain(0x2270 + n));
        let all = [0, 8, 16, 24].map(|n| half(n + 4) << 32 | half(n));
        assert!(all.iter().all(|d| d % 4096 == 0 && *d != 0));
        let on = self.plain(0x229c) & 1 << 9 != 0;
        match self.ill {
            Ill::Deaf => return,
            Ill::DeafCommands if by_command => return,
            Ill::HangsByCommands if by_command && on => self.hang_now = true,
            Ill::Hangs if on => self.hang_now = true,
            Ill::Stays | Ill::StaysForGood if !on => return,
            Ill::NeedsContext if self.plain(0x2180) & 1 == 0 => return,
            _ => {}
        }
        let first = *self.first.get_or_insert(all);
        let these = if self.ill == Ill::KeepsFirst {
            first
        } else {
            all
        };
        self.private = on.then_some(these);
        self.last_private = self.private.or(self.last_private);
    }

    fn drawn(&mut self, at: u32) -> Option<(u64, usize)> {
        if self.private.is_some() {
            self.walk(at)
        } else {
            self.translate(at)
        }
    }

    fn translate(&mut self, at: u32) -> Option<(u64, usize)> {
        let page = at / PAGE;
        let entry = match self.remembered.get(&page) {
            Some(&e) => e,
            None => self.table.get(&page).copied().unwrap_or(0),
        };
        assert_eq!(entry & 1, 1, "an address without a page: {at:#x}");
        self.remembered.insert(page, entry);
        let page = entry & !4095;
        if !self.gave(page) && !(KEPT.0..KEPT.1).contains(&page) {
            self.stopped += 1; // VT-d
            return None;
        }
        assert_ne!(page, OURS + 5 * 4096, "the scratch page is used");
        Some((page, (at % PAGE / 4) as usize))
    }
    fn read(&mut self, at: u32) -> u32 {
        let Some((p, i)) = self.translate(at) else {
            return 0;
        };
        self.memory.get(&p).map_or(0, |m| m[i])
    }
    fn put(&mut self, at: u32, v: u32) {
        if let Some((p, i)) = self.translate(at) {
            self.memory.entry(p).or_insert([0; 1024])[i] = v;
        }
    }

    fn ring(&mut self, ring: u32, tail: u32) {
        let r = |n: u32| self.plain(ring + n);
        assert_eq!(r(0x3c), 1, "one page, on");
        assert_eq!(r(0x9c) & 1 << 8, 0, "stopped");
        assert!(tail % 8 == 0 && tail < PAGE);
        let start = r(0x38);
        assert!(start % PAGE == 0 && start >> 29 == 0);
        assert_eq!(r(0x80), start + PAGE);
        assert_eq!(self.plain(0x40e0) & 0xff, 0, "pixels stay in the cache");
        let drawing = ring != RING;
        if drawing {
            assert_eq!(self.plain(0xc800) & 3, 1);
            assert_eq!(self.plain(0xb020), 0x10_0010, "the engine's cache");
        } else {
            assert_eq!(self.plain(0xcc00) & 3, 1);
        }
        self.jobs += 1;
        self.hang |= drawing && self.hang_drawing && self.hang_spreads;
        if self.hang || drawing && self.hang_drawing {
            return;
        }
        // Always by the shared table.
        let words: Vec<u32> = (0..tail / 4).map(|i| self.read(start + i * 4)).collect();
        if drawing {
            self.render(&words);
            if self.hang_now {
                self.hang |= self.hang_spreads;
                return;
            }
        } else {
            self.commands(&words);
        }
        self.regs.insert(ring + 0x34, tail);
    }

    fn commands(&mut self, mut w: &[u32]) {
        while let Some(&op) = w.first() {
            let long = if op >> 29 == 0 && op >> 23 == 0 {
                1
            } else {
                (op & 0x3f) as usize + 2
            };
            match (op >> 29, op >> 22 & 0x7f, op >> 23 & 0x3f) {
                (0, _, 0) => {}
                // XY_SRC_COPY_BLT
                (2, 0x53, _) => {
                    assert_eq!(long, 10);
                    assert_eq!(op >> 20 & 3, 3, "channels");
                    assert_eq!(op & 0xf_ff00, 0, "tiled or reserved");
                    assert_eq!(w[1] >> 24, 3, "not 32 bits a pixel");
                    assert_eq!(w[1] >> 16 & 255, 0xcc, "not a copy");
                    let (to, from) = (w[1] & 0xffff, w[7]);
                    assert!(to < 32768 && from < 32768 && to % 16 == 0 && from % 16 == 0);
                    let ((y1, x1), (y2, x2)) = (pair(w[2]), pair(w[3]));
                    let (sy, sx) = pair(w[6]);
                    assert!(x2 > x1 && y2 > y1 && x2 < 32768 && y2 < 32768);
                    assert!(w[4] % 64 == 0 && w[8] % 64 == 0);
                    assert_eq!((w[5], w[9]), (0, 0));
                    for y in 0..y2 - y1 {
                        for x in 0..x2 - x1 {
                            let v = self.read(w[8] + (sy + y) * from + (sx + x) * 4);
                            self.put(w[4] + (y1 + y) * to + (x1 + x) * 4, v);
                        }
                    }
                    if let Some(at) = self.wrong_pixel {
                        self.put(at, 0);
                    }
                }
                // MI_FLUSH_DW
                (0, _, 0x26) => {
                    assert!(long == 4, "one word");
                    assert_eq!(op & 0x7b_3fc0, 0, "reserved");
                    assert_eq!(op >> 14 & 3, 1, "nothing is written");
                    assert!(w[1] & 3 == 0 && w[1] & 32 == 0 && w[2] == 0);
                    assert_eq!(w[1] & 4, 4, "not in graphics space");
                    let at = if self.long_fence { w[1] } else { w[1] & !7 };
                    self.put(at, w[3]);
                    if op & 1 << 18 != 0 {
                        self.remembered.clear();
                    }
                }
                _ => panic!("unknown command {op:#x}"),
            }
            w = &w[long..];
        }
    }

    // ---- What a test sees ----

    fn base(&self, bank: usize) -> u64 {
        match bank.checked_sub(apps::FIRST_BANK) {
            None => BANK_AT[bank],
            Some(n) => self.owned[n],
        }
    }
    /// The driver may touch a program's memory up to its end only.
    fn lies_in(&self, bank: usize, word: usize) {
        let at = self.base(bank);
        let holds = |g: &&(u64, u64)| (g.0..g.1).contains(&at);
        // Mostly what it was the last time.
        let last = self.given.get(self.last_given.get()).filter(holds);
        let all = last.unwrap_or_else(|| {
            let n = self.given.iter().position(|g| holds(&g)).unwrap();
            self.last_given.set(n);
            &self.given[n]
        });
        assert!(at + (word as u64 + 1) * 4 <= all.1, "past the end");
    }
    /// The bank of a program is this memory from now on.
    pub fn open(&mut self, bank: usize, at: u64) {
        self.write_back(bank, 0..(16 << 20) / 4);
        self.owned[bank - apps::FIRST_BANK] = at;
    }
    fn write_back(&mut self, bank: usize, words: std::ops::Range<usize>) {
        for (word, v) in self.lines.get_mut().remove(bank, words) {
            *self.bank(bank, word as u32) = v;
        }
    }
    pub fn bank(&mut self, n: usize, i: u32) -> &mut u32 {
        let page = self.base(n) + u64::from(i / 1024) * 4096;
        &mut self.memory.entry(page).or_insert([0; 1024])[(i % 1024) as usize]
    }
    pub fn screen(&self, pitch: u32, x: u32, y: u32) -> u32 {
        let at = y * pitch + x * 4;
        self.memory
            .get(&(KEPT.0 + u64::from(at / PAGE) * 4096))
            .map_or(0, |m| m[(at % PAGE / 4) as usize])
    }
}

impl Card {
    /// Did the disk have a line that begins so?
    fn was_told(&self, what: &str) -> bool {
        self.marks.borrow().iter().any(|m| m.starts_with(what))
    }
}

impl Io for Card {
    fn reg(&self, r: u32) -> u32 {
        self.time.set(self.time.get() + 1);
        self.awake(r);
        self.rests();
        let d = self.display();
        if r == 0x7_0040 + d.pipe * 0x1000 {
            return d.frames as u32;
        }
        if d.owns(r) {
            return d.written(r);
        }
        if r == 0x4_4408 + d.pipe * 16 {
            return d.events & !self.plain(r - 4);
        }
        self.plain(r)
    }
    fn write(&mut self, r: u32, v: u32) {
        self.time.set(self.time.get() + self.write_us);
        self.sent.add([u64::MAX, r.into(), v.into()]);
        self.awake(r);
        if self.stuck.contains(&r) {
            return;
        }
        if (0x2270..0x2290).contains(&r) {
            assert_eq!(self.plain(0x203c) & 1, 0, "directories while it runs");
            assert_eq!(self.plain(WAKE[1].1) & 1, 1);
            return self.directory(r, v, false);
        }
        if [RING + 0x3c, 0x203c].contains(&r) && v & 1 == 0 && self.jobs > 0 {
            let [tail, head] = [r - 12, r - 8].map(|r| self.plain(r));
            assert_eq!(head, tail, "{r:#x}: off with something left to do");
        }
        if self.display().owns(r) {
            return self.display().write(r, v);
        }
        if let Some(n) = WAKE.iter().position(|w| w.0 == r) {
            assert_eq!(v >> 16, 1);
            if v & 1 != 0 && self.deaf[n] > 0 {
                self.deaf[n] -= 1;
                return;
            }
            self.dropped += usize::from(n == 1 && v & 1 == 0 && (self.hang || self.hang_now));
            self.regs.insert(WAKE[n].1, v & 1);
            if n == 0 && v & 1 == 0 {
                assert_eq!(self.plain(RING + 0x3c) & 1, 0, "asleep with a ring on");
            }
            // (The firmware's own ring is not ours to judge.)
            if n == 1 && v & 1 == 0 && self.jobs > 0 {
                assert_eq!(self.plain(0x203c) & 1, 0, "asleep with a ring on");
                self.regs.extend(FORGOTTEN);
            }
            return;
        }
        if (0x2000..0x2400).contains(&r) || [0x7034, 0xb020].contains(&r) {
            assert_eq!(self.plain(WAKE[1].1) & 1, 1, "{r:#x} asleep");
        }
        match r {
            _ if r & !0x30 == 0x4_4404 => {
                self.regs.insert(r, v);
            }
            _ if r & !0x30 == 0x4_4408 => self.display().events &= !v,
            0x2_209c | 0x209c => {
                let mask = v >> 16;
                let v = self.plain(r) & !mask | v & mask;
                self.regs.insert(r, v | 1 << 9);
            }
            0x2038 | 0x203c | 0x2034 | 0x2080 | 0x7034 | 0xc800 | 0xb020 => {
                self.regs.insert(r, v);
            }
            // Ready for a reset at once.
            0x20d0 => {
                let v = if v & 1 == 1 { 3 } else { 0 };
                self.regs.insert(r, v);
            }
            0x941c => {
                assert_eq!(v, 2, "another engine's reset");
                assert_eq!(self.plain(0x20d0), 3, "reset without asking");
                self.regs.insert(0x20d0, 0);
                self.regs.insert(0x203c, 0);
                self.regs.insert(0x2180, 0);
                self.regs.extend(FORGOTTEN);
                self.restarts.push(v);
                self.hang = false;
                self.hang_now = false;
                if self.ill != Ill::StaysForGood {
                    self.regs.insert(0x229c, 0);
                    self.private = None;
                    self.private_remembered.clear();
                }
            }
            0x229c => {
                assert_eq!(v >> 16, 1 << 9, "another bit");
                assert_eq!(self.plain(0x203c) & 1, 0, "while it runs");
                if self.ill != Ill::NoBit {
                    self.regs.insert(r, v & 1 << 9);
                }
            }
            0x2180 => {
                assert_eq!((v, self.plain(0x203c) & 1), (0, 0));
                self.regs.insert(r, 0);
            }
            0xd00 => {
                assert_eq!(self.plain(r) >> 31, 0, "locked");
                assert_eq!(v & !0xe, self.plain(r) & !0xe, "other bits");
                self.regs.insert(r, v);
            }
            0x4094 => {
                assert_eq!(v, 0);
                self.regs.insert(r, 0);
            }
            0x40e0 | 0xcc00 | 0x2_2038 | 0x2_203c | 0x2_2034 | 0x2_2080 => {
                self.regs.insert(r, v);
            }
            0x2_2030 | 0x2030 => {
                self.regs.insert(r, v);
                // One that is off, or told to stop where it is, does nothing.
                if self.plain(r + 0xc) & 1 != 0 && v != self.plain(r + 4) {
                    self.ring(r - 0x30, v);
                }
            }
            0x7004 => {
                // "The GFX pipeline must be idle", and a mask above.
                assert_eq!(self.plain(0x203c) & 1, 0);
                let mask = v >> 16;
                let v = self.plain(r) & !mask | v & mask;
                self.regs.insert(r, v);
            }
            // How fast it runs: awake, and never beyond the steady speed.
            0xa008 => {
                let can = self.plain(0x14_5998);
                let steps = v >> 23;
                assert!(self.plain(WAKE[0].1) & 1 != 0 && v & 0x7f_ffff == 0);
                let [most, steady, least] = [0, 8, 16].map(|at| can >> at & 255);
                // Steady, or halfway if that is the lowest.
                let most = if steady == least {
                    (most + least) / 2
                } else {
                    steady
                };
                assert!((least * 3..=most * 3).contains(&steps) && steps % 3 == 0);
                assert!(steps == least * 3 || self.was_told("next: the clock, "));
                use gen7::tests::Fault;
                let deaf = match self.fault {
                    Some(Fault::Lazy) => true,
                    Some(Fault::Closed) => self.plain(0xa024) & 1 << 7 == 0,
                    _ => false,
                };
                self.regs.insert(r, v);
                if !deaf {
                    self.regs.insert(0xa01c, steps << 23);
                }
            }
            0xa010 | 0xa014 | 0xa024 | 0xa02c | 0xa030 | 0xa068 | 0xa06c | 0xa070 | 0xa168 => {
                // Nobody answers an interrupt.
                assert!(r != 0xa024 || self.plain(0xa168) == u32::MAX || v & 1 << 7 == 0);
                assert!(self.plain(0x4_402c) == 0);
                self.regs.insert(r, v);
            }
            _ => panic!("nobody should write {r:#x}"),
        }
    }
    fn entry(&self, page: u32) -> u64 {
        self.table.get(&page).copied().unwrap_or(0)
    }
    fn set_entry(&mut self, page: u32, v: u64) {
        self.sent.add([u64::MAX - 1, page.into(), v]);
        if !self.stuck.contains(&(1 << 31 | page)) {
            self.table.insert(page, v);
        }
    }
    fn now(&self) -> u64 {
        self.time.set(self.time.get() + 3);
        self.time.get()
    }
    fn store(&mut self, page: usize, word: usize, v: u32) {
        assert!((page < PAGES || page >= OWN_PAGES) && word < 1024);
        let mut all = self.cached.borrow_mut();
        let page = all.entry(page).or_insert_with(|| Box::new([None; 1024]));
        page[word] = Some(v);
    }
    fn load(&self, page: usize, word: usize) -> u32 {
        // An unpublished word would be written back over the card's.
        let cached = self.cached.borrow();
        assert!(cached.get(&page).is_none_or(|p| p[word].is_none()));
        self.memory.get(&place(page)).map_or(0, |m| m[word])
    }
    fn publish(&mut self, page: usize, words: usize) {
        let Some(cached) = self.cached.get_mut().get_mut(&page) else {
            return;
        };
        let there = self.memory.entry(place(page)).or_insert([0; 1024]);
        for (word, v) in cached.iter_mut().enumerate().take(words) {
            if let Some(v) = v.take() {
                self.sent.add([page as u64, word as u64, v.into()]);
                there[word] = v;
            }
        }
    }
    fn poke(&mut self, bank: usize, word: usize, v: u32) {
        self.lies_in(bank, word);
        self.lines.get_mut().insert((bank, word), (v, true));
    }
    fn peek(&self, bank: usize, word: usize) -> u32 {
        self.lies_in(bank, word);
        let mut lines = self.lines.borrow_mut();
        let there = || {
            let page = self.base(bank) + word as u64 / 1024 * 4096;
            self.memory.get(&page).map_or(0, |m| m[word % 1024])
        };
        let line = &mut lines.page(bank, word)[word % 1024];
        line.get_or_insert_with(|| (there(), false)).0
    }
    fn depths(&mut self, pages: usize) -> Option<u32> {
        assert!(pages <= apps::MOST_DEPTHS);
        Some(DEPTHS_AT as u32)
    }
    fn meanwhile(&mut self) {
        if let Some((x, y)) = self.moves.pop() {
            pointer::show(self, 0, x, y).unwrap();
        }
    }
    fn tell(&self, step: Step, what: std::fmt::Arguments) {
        self.told.borrow_mut().push(Told {
            step,
            line: what.to_string(),
        });
    }
    fn mark(&self, what: std::fmt::Arguments) {
        // Nothing runs while the disk is written.
        for ring in [RING, 0x2000] {
            assert_eq!(self.plain(ring + 0x3c) & 1, 0, "{what}: an engine runs");
        }
        self.marks.borrow_mut().push(what.to_string());
    }
    fn flush(&mut self, bank: usize, pitch: u32, r: Rect) {
        assert!((r.x + r.w) * 4 <= pitch);
        let two = |a: u32, b: u32| u64::from(a) << 32 | u64::from(b);
        self.sent.add([bank as u64, two(r.x, r.y), two(r.w, r.h)]);
        self.flushed.push((bank, r));
        if bank < apps::FIRST_BANK {
            return;
        }
        self.skipped += 1;
        if self.skips.is_some_and(|(first, every)| {
            self.skipped > first && (self.skipped - 1 - first) % every == 0
        }) {
            return;
        }
        for y in r.y..r.y + r.h {
            let from = (y * pitch / 4 + r.x) as usize;
            self.write_back(bank, from..from + r.w as usize);
        }
    }
}

/// Card address of one of the driver's pages.
fn place(page: usize) -> u64 {
    for (first, at) in [
        (apps::DEPTHS, DEPTHS_AT),
        (apps::WORK, WORK_AT),
        (apps::SPACES, SPACES_AT),
        (OWN_PAGES, PICTURES),
    ] {
        if page >= first {
            return at + (page - first) as u64 * 4096;
        }
    }
    OURS + page as u64 * 4096
}

// ---- The size of the picture ----

const MONITORS: [(u32, u32); 7] = [
    (1920, 1080),
    (1920, 1200),
    (2560, 1440),
    (3840, 2160),
    (1366, 768),
    (1280, 1024),
    (1024, 768),
];

/// Two more frames, then what the monitor gets.
fn settled(c: &Card) -> Option<(u32, u32)> {
    c.time.set(c.time.get() + 2 * FRAME);
    *c.display().shown.last().unwrap()
}

#[test]
fn every_size_on_every_monitor_and_back() {
    for (n, (w, h)) in MONITORS.into_iter().enumerate() {
        let mut c = Card::on(n as u32 % 3, w, h, n % 2 == 1);
        let mut s = Screen::read(&c).unwrap();
        assert_eq!((s.active, s.size, s.scales), ((w, h), (w, h), Ok(())));
        let sizes: Vec<_> = s.sizes().collect();
        assert_eq!(sizes[0], (w, h));
        assert!(sizes.len() <= 32);
        assert!(
            sizes[1..]
                .iter()
                .all(|a| a.0 <= w && a.1 <= h && *a != (w, h))
        );
        assert!(sizes.contains(&(800, 600)));
        for &from in &sizes {
            for &to in &sizes {
                s.show(&mut c, from, |_| ()).unwrap();
                let mut cleared = 0;
                s.show(&mut c, to, |c| {
                    cleared += 1;
                    assert_eq!(settled(c), None, "cleared while it is seen");
                })
                .unwrap();
                assert_eq!(cleared, usize::from(from != to));
                assert_eq!(settled(&c), Some(to));
                // A driver that starts now knows the monitor's size.
                let again = Screen::read(&c).unwrap();
                assert_eq!(again, s, "{w}x{h} at {to:?}");
            }
        }
    }
}

#[test]
fn a_picture_keeps_its_proportions() {
    let mut c = Card::new(1920, 1080);
    let mut s = Screen::read(&c).unwrap();
    for (size, x, y, w, h) in [
        ((1280, 720), 0, 0, 1920, 1080),
        ((1024, 768), 240, 0, 1440, 1080),
        ((1280, 1024), 284, 0, 1350, 1080),
        ((1280, 800), 96, 0, 1728, 1080),
    ] {
        s.show(&mut c, size, |_| ()).unwrap();
        let d = c.display();
        assert_eq!(pair(d.written(0x6_8170)), (x, y), "{size:?}");
        assert_eq!(pair(d.written(0x6_8174)), (w, h), "{size:?}");
    }
    let mut c = Card::new(1280, 1024);
    let mut s = Screen::read(&c).unwrap();
    s.show(&mut c, (1280, 720), |_| ()).unwrap();
    assert_eq!(pair(c.display().written(0x6_8170)), (0, 152));
    assert_eq!(pair(c.display().written(0x6_8174)), (1280, 720));
}

#[test]
fn a_computer_that_is_busy_shows_black_not_garbage() {
    let mut c = Card::new(1920, 1080);
    c.write_us = 9000;
    c.display.get_mut().slow = true;
    let mut s = Screen::read(&c).unwrap();
    let sizes: Vec<_> = s.sizes().collect();
    for size in sizes.into_iter().rev() {
        s.show(&mut c, size, |_| ()).unwrap();
        assert_eq!(settled(&c), Some(size));
    }
}

#[test]
fn a_change_that_fails_leaves_the_old_picture() {
    // No new frames: nothing is written at all.
    let mut c = Card::new(1920, 1080);
    let mut s = Screen::read(&c).unwrap();
    c.display.get_mut().frozen = true;
    let before = c.display().written.clone();
    assert!(s.show(&mut c, (1280, 720), |_| ()).is_err());
    assert_eq!(c.display().written, before);
    // A register of the scaler or the pipe does not follow.
    for r in [0x6_8180, 0x6_8174, 0x6_001c] {
        let mut c = Card::new(1920, 1080);
        c.display.get_mut().slow = true;
        let mut s = Screen::read(&c).unwrap();
        c.stuck.push(r);
        assert!(s.show(&mut c, (1280, 720), |_| ()).is_err(), "{r:#x}");
        assert_eq!((settled(&c), s.size), (Some((1920, 1080)), (1920, 1080)));
        assert_eq!(s.scales, Ok(()));
        c.stuck.clear();
        s.show(&mut c, (1280, 720), |_| ()).unwrap();
        assert_eq!(settled(&c), Some((1280, 720)));
    }
    let mut s = Screen::read(&Card::new(1920, 1080)).unwrap();
    for bad in [(1919, 1080), (3840, 2160), (0, 0), (1366, 768)] {
        assert!(s.show(&mut Card::new(1920, 1080), bad, |_| ()).is_err());
    }
}

#[test]
fn what_the_firmware_did_itself_is_left_alone() {
    // Taken over as it is, without other sizes.
    for (r, v) in [
        (0x7_0008, 0xc060_0000), // interlaced
        (0x7_0008, 0),
        (0x7_0280, 1 << 31), // a second plane
        (0x7_0080, 0x27),    // a pointer
        (0x6_8280, 1 << 31), // the other scaler
        (0x6_0400, 0),
        (0x6_f400, 1 << 31),
        (0x6_0000, 8191),
    ] {
        let mut c = Card::new(1920, 1080);
        c.display.get_mut().written.insert(r, v);
        let mut s = Screen::read(&c).unwrap();
        assert!(s.scales.is_err(), "{r:#x}");
        assert_eq!(s.sizes().collect::<Vec<_>>(), [(1920, 1080)]);
        assert!(s.show(&mut c, (1280, 720), |_| ()).is_err());
    }
    // A picture smaller than the signal, scaled by the firmware: its lines
    // are only as long as it is wide.
    let mut c = Card::new(1920, 1080);
    let d = c.display.get_mut();
    d.written.extend([
        (0x6_001c, 1279 << 16 | 719),
        (0x7_0190, 719 << 16 | 1279),
        (0x7_0188, 80),
        (0x6_8180, 1 << 31),
        (0x6_8174, 1920 << 16 | 1080),
    ]);
    let s = Screen::read(&c).unwrap();
    assert_eq!((s.active, s.size), ((1280, 720), (1280, 720)));
    assert!(s.scales.is_err());
    // Not a picture this driver knows.
    for (r, v) in [
        (0x7_0180, 0),
        (0x7_0180, 0x8400_0400), // tiled
        (0x7_0180, 0x8410_0000), // red and blue swapped
        (0x7_0180, 0x8200_0000), // ten bits a colour
        (0x7_018c, 8),
        (0x7_0188, 100),
        (0x7_0190, 719 << 16 | 1279),
    ] {
        let mut c = Card::new(1920, 1080);
        c.display.get_mut().written.insert(r, v);
        assert!(Screen::read(&c).is_err(), "{r:#x} {v:#x}");
    }
}

// ---- Copies ----

pub fn start(c: &mut Card) -> Engine {
    copy::look(c).unwrap();
    Engine::start(c, OURS).unwrap()
}
fn surface(w: u32, h: u32) -> Surface {
    Surface::new(0, w, h, (w * 4).next_multiple_of(64)).unwrap()
}
fn dot(n: u32, x: u32, y: u32) -> u32 {
    0xff00_0000 | (n + 1) << 20 | (y & 0x3ff) << 10 | x & 0x3ff
}

#[test]
fn copies_are_exact_at_every_size() {
    for (w, h) in [(800, 600), (1280, 720), (1920, 1080), (1680, 1050)] {
        let mut c = Card::new(1920, 1080);
        let mut e = start(&mut c);
        c.give(&mut e, w, h);
        // The lines stay as long as the monitor is wide.
        let screen = Surface::new(0, w, h, 7680).unwrap();
        for i in 0..w * h {
            *c.bank(0, i) = dot(0, i % w, i / w);
            *c.bank(1, i) = dot(1, i % w, i / w);
        }
        let r = Rect {
            x: 11,
            y: 3,
            w: w / 2,
            h: h / 2,
        };
        let (x0, y0) = (w - w / 2, h - h / 2);
        e.compose(&mut c, screen, r, x0, y0).unwrap();
        let all = Rect { x: 0, y: 0, w, h };
        e.present(&mut c, screen, all).unwrap();
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let want = if x >= x0 && y >= y0 {
                dot(1, x - x0 + 11, y - y0 + 3)
            } else {
                dot(0, x, y)
            };
            assert_eq!(c.screen(7680, x, y), want, "{w}x{h} at {x},{y}");
        }
        if w < 1920 {
            assert_eq!(c.screen(7680, w, 0), 0, "past the end of a line");
        }
        assert_eq!(c.stopped, 0, "the card stayed within its memory");
        assert_eq!(c.plain(WAKE[0].1), ASLEEP, "asleep between jobs");
    }
}

#[test]
fn flushes_around_each_job_cover_what_it_touches() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let screen = surface(800, 600);
    let r = Rect {
        x: 1,
        y: 2,
        w: 30,
        h: 40,
    };
    let to = Rect {
        x: 100,
        y: 200,
        ..r
    };
    e.present(&mut c, screen, r).unwrap();
    assert_eq!(std::mem::take(&mut c.flushed), [(0, r)]);
    e.compose(&mut c, screen, r, 100, 200).unwrap();
    assert_eq!(std::mem::take(&mut c.flushed), [(1, r), (0, to), (0, to)]);
}

#[test]
fn refuses_what_lies_outside() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    let screen = surface(800, 600);
    let r = Rect {
        x: 700,
        y: 500,
        w: 100,
        h: 100,
    };
    assert!(e.present(&mut c, screen, r).is_err(), "no banks yet");
    c.give(&mut e, 800, 600);
    let jobs = c.jobs;
    for bad in [
        Rect { x: 701, ..r },
        Rect { y: 501, ..r },
        Rect { w: 0, ..r },
        Rect { x: u32::MAX, ..r },
    ] {
        assert!(e.present(&mut c, screen, bad).is_err());
        assert!(e.compose(&mut c, screen, bad, 0, 0).is_err());
    }
    assert!(e.compose(&mut c, screen, r, 701, 0).is_err());
    let larger = surface(1024, 768);
    assert!(
        e.present(&mut c, larger, r).is_err(),
        "larger than its bank"
    );
    assert_eq!(c.jobs, jobs);
    // None of these counts as a failure of the engine.
    e.present(&mut c, screen, r).unwrap();
    for (w, h, pitch) in [
        (0, 1, 16),
        (8192, 1, 32768),
        (8, 8, 28),
        (1366, 768, 5464),
        (8, 8192, 32),
    ] {
        assert_eq!(Surface::new(0, w, h, pitch), None);
    }
    assert_eq!(Surface::new(64, 8, 8, 32), None);
    assert_eq!(Surface::new(END - 4096, 1024, 2, 4096), None);
    let most = 80 << 20;
    for (n, at, bytes) in [
        (0, BANK_AT[0], 4096),
        (2, BANK_AT[0], 4096),
        (1, 12, 4096),
        (1, 0, most + 1),
        (1, 1 << 39, 4096),
    ] {
        assert!(e.attach(&mut c, n, at, bytes).is_err());
    }
}

#[test]
fn detached_banks_are_out_of_reach() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    let screen = surface(800, 600);
    let r = Rect {
        x: 0,
        y: 0,
        w: 800,
        h: 600,
    };
    for turn in 0..3 {
        c.give(&mut e, 800, 600);
        *c.bank(0, 7) = turn;
        e.present(&mut c, screen, r).unwrap();
        assert_eq!(c.screen(3200, 7, 0), turn);
        e.detach(&mut c);
        assert!(e.present(&mut c, screen, r).is_err());
        let ours = c.table.iter().filter(|(p, _)| **p >= OWN / PAGE);
        assert!(
            ours.into_iter()
                .all(|(_, &e)| (OURS..OURS + PAGES as u64 * 4096).contains(&e))
        );
        assert!(c.remembered.is_empty(), "old addresses");
    }
}

#[test]
fn a_new_driver_takes_over_from_a_dead_one() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    // Died in the middle of a job: awake, the ring on.
    c.regs
        .extend([(WAKE[0].1, 1), (RING + 0x3c, 1), (RING + 0x30, 56)]);
    c.given.truncate(1);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let r = Rect {
        x: 0,
        y: 0,
        w: 800,
        h: 600,
    };
    e.present(&mut c, surface(800, 600), r).unwrap();
    assert_eq!((c.stopped, c.plain(WAKE[0].1)), (0, 1), "it stays awake");
}

#[test]
fn both_readings_of_the_fence_work() {
    let mut c = Card::new(800, 600);
    c.long_fence = true;
    start(&mut c);
}

#[test]
fn power_domains() {
    // The first request of each gets lost.
    let mut c = Card::new(800, 600);
    c.deaf = [1; 3];
    start(&mut c);
    // The others may not exist, the blitter's must.
    c.deaf = [0, 99, 99];
    let mut e = start(&mut c);
    // Nothing waits for them in later jobs.
    c.give(&mut e, 800, 600);
    let r = Rect {
        x: 0,
        y: 0,
        w: 8,
        h: 8,
    };
    let before = c.time.get();
    e.present(&mut c, surface(800, 600), r).unwrap();
    assert!(c.time.get() - before < 1000);
    c.deaf = [99, 0, 0];
    assert!(copy::look(&mut c).is_err());
    let jobs = c.jobs;
    assert!(Engine::start(&mut c, OURS).is_err());
    assert_eq!(c.jobs, jobs);
}

#[test]
fn looking_starts_nothing() {
    let mut c = Card::new(1920, 1080);
    let (regs, table) = (c.regs.clone(), c.table.clone());
    copy::look(&mut c).unwrap();
    for (_, answer) in WAKE {
        assert_eq!(c.regs.remove(&answer), Some(0));
    }
    assert_eq!((c.regs, c.table, c.jobs), (regs, table, 0));
    for (r, v) in [
        (0x2_229c, 1 << 15),
        (0x2_229c, 1 << 9),
        (0x2_229c, u32::MAX),
        (0x203c, 1),
        (0x1_203c, 0x3001),
    ] {
        let mut c = Card::new(1920, 1080);
        c.regs.insert(r, v);
        assert!(copy::look(&mut c).is_err(), "{r:#x}");
    }
}

#[test]
fn a_card_that_does_not_follow_is_left_alone() {
    let own = 1 << 31 | OWN / PAGE + 3;
    for r in [own, 0x2_2038, 0x2_2080, 0x2_203c, 0x40e0, 0xcc00] {
        let mut c = Card::new(800, 600);
        c.stuck.push(r);
        assert!(Engine::start(&mut c, OURS).is_err(), "{r:#x}");
        assert_eq!(c.jobs, 0, "{r:#x}");
    }
    for bad in [0, 5, 1 << 39, (1 << 39) - 4096] {
        assert!(Engine::start(&mut Card::new(800, 600), bad).is_err());
    }
}

#[test]
fn wrong_pixels_and_a_stuck_engine_are_found() {
    let target = OWN + 4 * PAGE;
    for at in [0, 4 * 132, 4 * 1023] {
        let mut c = Card::new(800, 600);
        c.wrong_pixel = Some(target + at);
        let why = Engine::start(&mut c, OURS).err();
        assert_eq!(why, Some("the copy test has wrong pixels"));
    }
    let mut c = Card::new(800, 600);
    c.hang = true;
    let why = Engine::start(&mut c, OURS).err();
    assert_eq!(why, Some("the engine did not finish in time"));
    assert_eq!((c.plain(WAKE[0].1), c.plain(RING + 0x3c)), (0, 0));
    // Later on: nothing more is sent.
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let r = Rect {
        x: 0,
        y: 0,
        w: 8,
        h: 8,
    };
    c.hang = true;
    assert!(e.present(&mut c, surface(800, 600), r).is_err());
    c.hang = false;
    let jobs = c.jobs;
    assert!(e.present(&mut c, surface(800, 600), r).is_err());
    assert_eq!(c.jobs, jobs);
}

#[test]
fn the_picture_must_survive_the_kernel_taking_over() {
    let len = 7680 * 1080;
    let window = 256 << 20;
    let look = |c: &Card, kept: &[(u64, u64)]| picture_is_kept(c, kept, window, 0, len);
    let mut c = Card::new(1920, 1080);
    // The firmware's table ends 64 pages after the picture.
    assert_eq!(look(&c, &[KEPT]), Ok(AHEAD - 64));
    assert!(look(&c, &[]).is_err());
    assert!(look(&c, &[(KEPT.0, KEPT.0 + u64::from(len) - 1)]).is_err());
    assert!(picture_is_kept(&c, &[KEPT], 512 << 20, 0, len).is_err());
    // What the display reads ahead leads to one page of ours.
    pad(&mut c, &[KEPT], 0, len, OURS);
    let end = len / PAGE;
    let elsewhere: Vec<u64> = (end..end + 200)
        .map(|p| c.entry(p))
        .filter(|&e| e != 0 && !(KEPT.0..KEPT.1).contains(&e))
        .collect();
    assert_eq!(elsewhere, vec![OURS + 5 * 4096 + 1; AHEAD as usize - 64]);
    for (r, v) in [
        (0x7_0280, 1 << 31),
        (0x7_1380, 1 << 31),
        (0x7_2080, 7),
        (0x7_1180, 1 << 31),
        (0x7_0180, 0),
    ] {
        let mut c = Card::new(1920, 1080);
        c.display.get_mut().written.insert(r, v);
        assert!(look(&c, &[KEPT]).is_err(), "{r:#x}");
    }
    let mut c = Card::new(1920, 1080);
    c.regs.insert(0x4_3208, 1 << 31);
    assert!(look(&c, &[KEPT]).is_err());
}

// ---- The pointer ----

fn seen(c: &Card) -> Vec<u32> {
    c.time.set(c.time.get() + 2 * FRAME);
    std::mem::take(&mut c.display().pointer_seen)
}

#[test]
fn the_pointer_moves_on_every_pipe() {
    for pipe in 0..3 {
        let mut c = Card::on(pipe, 1920, 1080, false);
        let mut e = start(&mut c);
        e.draw_pointer(&mut c, |x, y| (y * 64 + x) as u32);
        // What the display reads there is what was drawn.
        for i in [0, 63, 64, 4095] {
            assert_eq!(c.read(POINTER_AT + i * 4), i);
        }
        for (x, y) in [(0, 0), (1919, 1079), (7, 900)] {
            pointer::show(&mut c, pipe, x, y).unwrap();
            assert_eq!(seen(&c).last(), Some(&(y << 16 | x)));
        }
        // Later moves wait for nothing.
        let before = c.time.get();
        pointer::show(&mut c, pipe, 8, 8).unwrap();
        assert!(c.time.get() - before < 100);
        assert!(pointer::hide(&mut c));
        assert!(seen(&c).len() <= 1);
        assert!(seen(&c).is_empty() && !pointer::hide(&mut c));
        assert_eq!(c.plain(0x4_4404 + pipe * 16), u32::MAX, "as it was");
    }
}

#[test]
fn a_new_size_or_driver_starts_without_the_pointer() {
    let mut c = Card::new(1920, 1080);
    start(&mut c);
    let mut s = Screen::read(&c).unwrap();
    pointer::show(&mut c, 0, 1900, 1000).unwrap();
    // As the bin does it: off, then the size, then a place inside it.
    pointer::hide(&mut c);
    s.show(&mut c, (800, 600), |_| ()).unwrap();
    pointer::show(&mut c, 0, 799, 599).unwrap();
    assert_eq!(seen(&c).last(), Some(&(599 << 16 | 799)));
    // The driver dies here. The next one takes it off before it looks.
    assert!(Screen::read(&c).unwrap().scales.is_err());
    assert!(pointer::hide(&mut c));
    assert_eq!(Screen::read(&c).unwrap(), s);
    assert!(picture_is_kept(&c, &[KEPT], 256 << 20, 0, 7680 * 1080).is_ok());
}

#[test]
fn a_pointer_that_does_harm_goes_away() {
    // Pixels come too late, at once or after a while.
    for wait in [false, true] {
        let mut c = Card::new(1920, 1080);
        start(&mut c);
        if wait {
            pointer::show(&mut c, 0, 5, 5).unwrap();
        }
        c.display().late = true;
        seen(&c);
        assert!(pointer::show(&mut c, 0, 6, 6).is_err());
        seen(&c);
        assert!(seen(&c).is_empty(), "still there");
    }
    // Something of ours does not take its value: never switched on.
    for (r, v) in [
        (0x7_027c, 891 << 16), // the picture has the whole buffer
        (0x7_027c, 0),         // or an unknown part of it
        (0x7_0080, 0x24),      // a pointer that is not ours
    ] {
        let mut c = Card::new(1920, 1080);
        c.display.get_mut().written.insert(r, v);
        assert!(pointer::show(&mut c, 0, 6, 6).is_err());
        assert_eq!(c.display().written(0x7_0084), 0);
    }
    // The picture at the other end of the buffer.
    let mut c = Card::new(1920, 1080);
    c.display.get_mut().written.insert(0x7_027c, 891 << 16 | 32);
    pointer::show(&mut c, 0, 6, 6).unwrap();
    assert_eq!(c.display().written(0x7_017c), 31 << 16);
}
