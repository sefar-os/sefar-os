// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! An address table per program (PPGTT, volume 1 part 2, 2.2): while a
//! program's job runs, the engines find only its own pages. Every address it
//! has no page for leads to a blank page of its own, so none can fault. The
//! tables are on during such a job only; the desktop's work goes on through
//! the table all engines share.
//!
//! Command lists stay the driver's: even an untrusted one may write the
//! blitter's registers 22XX (volume 1 part 4, 2.1.12), these among them.
//!
//! The layout of PP_DIR_BASE is not in the Ivy Bridge manuals; it is taken
//! from Sandy Bridge's (volume 1 part 3, 1.1.2.2), so the driver tries it at
//! every start before anything may rely on it.
use super::*;
use core::fmt::Arguments;

const DIRECTORY_VALID: u32 = 0x220;
const DIRECTORY_BASE: u32 = 0x228;
/// Where Sandy Bridge reads the register before.
const READ_AT: u32 = 0x518;
const ON: u32 = 1 << 9;
/// Render, video, blitter.
const ENGINES: [u32; 3] = [DRAW.base, 0x1_2000, COPY.base];
/// First fault of the render engine and of the blitter.
pub(super) const FAULTS: [u32; 2] = [0x4094, 0x4294];
/// Looked at only: Sandy Bridge asks for a bit there, Ivy Bridge does not.
const BOOT: u32 = 0x907c;

/// A directory is 512 entries of the shared table: the addresses they would
/// otherwise stand for (2 MiB each) are used for nothing else.
const DIRECTORIES: u32 = OWN + (2 << 20);
const DIRECTORY: u32 = 512 * PAGE;
/// Where the test programs see their pages; the shared table leads to the
/// scratch page there.
const INSIDE: u32 = OWN + 0x18_0000;

// The pages of a space, then two for its test program.
const BLANK: usize = 0;
/// A table that leads to the blank page only.
const EMPTY: usize = 1;
/// The tables of the addresses from `OWN` on, 4 MiB each. The test program
/// has one.
const TABLE: usize = 2;
pub(super) const EACH_TABLE: u32 = 4 << 20;
const HERE: usize = 3;
const THERE: usize = 4;
const EACH: usize = 5;
/// What `try_private` needs.
pub const PAGES: usize = 2 * EACH;

const SQUARE: Rect = Rect {
    x: 0,
    y: 0,
    w: 32,
    h: 32,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Route {
    /// Commands in the ring in front of the work, as Ivy Bridge's manual
    /// says (volume 1 part 3, 1.1.5.2).
    Together,
    /// The same commands in a list of their own before it.
    List,
    /// Written by the CPU.
    Direct,
}

/// Pages of a space with so many tables.
pub(super) const fn fixed_pages(tables: usize) -> usize {
    TABLE + tables
}

#[derive(Clone, Copy)]
pub(super) struct Space {
    slot: u32,
    route: Route,
    /// Its pages: the CPU's number of the first, and its card address.
    first: usize,
    card: u32,
    tables: usize,
}

/// The shared table only, on every engine.
pub(super) fn all_shared(io: &mut impl Io) -> Done {
    for base in ENGINES {
        gt(io, base + PER_PROCESS, ON << 16)?;
        if !wait(io, base + PER_PROCESS, ON, 0) {
            return Err("private address tables stay on");
        }
    }
    Ok(())
}

/// A page that no cache keeps (bits 2:1), and it is there (bit 0).
fn entry(card: u32) -> u32 {
    card | 1 << 1 | 1
}

impl Space {
    pub fn new(io: &mut impl Io, slot: u32, first: usize, card: u32, tables: usize) -> Done<Self> {
        let s = Self {
            slot,
            route: Route::Together,
            first,
            card,
            tables,
        };
        for n in 0..1024 {
            io.store(first + BLANK, n, 0);
            for p in EMPTY..TABLE + tables {
                io.store(first + p, n, entry(s.page(BLANK)));
            }
        }
        for p in BLANK..TABLE + tables {
            io.publish(first + p, 1024);
        }
        // A directory entry looks like the shared table's own: address, valid.
        let table = |n: u32| {
            let own = n.checked_sub(OWN >> 22).map(|n| n as usize);
            s.page(own.filter(|&n| n < tables).map_or(EMPTY, |n| TABLE + n))
        };
        for n in 0..512 {
            point(io, s.directory() + n * PAGE, table(n));
        }
        publish_table(io);
        if (0..512).any(|n| !points(io, s.directory() + n * PAGE, table(n))) {
            return Err("the directory cannot be written");
        }
        Ok(s)
    }

    fn page(&self, p: usize) -> u32 {
        self.card + p as u32 * PAGE
    }

    fn directory(&self) -> u32 {
        DIRECTORIES + self.slot * DIRECTORY
    }

    /// Let `at` and the pages after it lead to as many from `card` on. Only
    /// for addresses the space has tables for, between jobs.
    pub fn map(&self, io: &mut impl Io, at: u32, card: u32, pages: u32) {
        let from = (at - OWN) / PAGE;
        assert!((from + pages) as usize <= self.tables * 1024);
        for n in 0..pages {
            let (table, i) = ((from + n) as usize / 1024, (from + n) as usize % 1024);
            io.store(self.first + TABLE + table, i, entry(card + n * PAGE));
            if i == 1023 || n + 1 == pages {
                io.publish(self.first + TABLE + table, 1024);
            }
        }
    }

    /// Let `at` and the pages after it lead to nothing again.
    pub fn blank(&self, io: &mut impl Io, at: u32, pages: u32) {
        let from = (at - OWN) / PAGE;
        assert!((from + pages) as usize <= self.tables * 1024);
        for n in 0..pages {
            let (table, i) = ((from + n) as usize / 1024, (from + n) as usize % 1024);
            io.store(self.first + TABLE + table, i, entry(self.page(BLANK)));
            if i == 1023 || n + 1 == pages {
                io.publish(self.first + TABLE + table, 1024);
            }
        }
    }

    pub fn with(self, route: Route) -> Self {
        Self { route, ..self }
    }

    /// The end: its directory leads to `scratch` only.
    pub fn close(&self, io: &mut impl Io, scratch: u32) {
        for n in 0..512 {
            point(io, self.directory() + n * PAGE, scratch);
        }
        publish_table(io);
    }

    /// Where the directory starts in the shared table, in units of 64 bytes.
    fn base(&self) -> u32 {
        (self.directory() / PAGE * 4 / 64) << 16
    }
}

impl Engine {
    /// A job that reaches nothing but the pages of `s`. The ring and the
    /// fence stay in the shared table. `f` runs its lists in the ring it is
    /// given.
    pub(super) fn inside<D: Io>(
        &mut self,
        io: &mut D,
        ring: Ring,
        s: Space,
        f: impl FnOnce(&mut Self, &mut D, Ring) -> Done,
    ) -> Done {
        self.job(io, ring, |e, io| {
            let done = e.enter(io, ring, s).and_then(|()| f(e, io, ring));
            e.ahead = None;
            // One that hangs keeps its table until it is restarted.
            done?;
            all_shared(io)
        })
    }

    /// The registers cannot be checked by reading: Sandy Bridge reads one of
    /// them elsewhere and the other not at all.
    fn enter(&mut self, io: &mut impl Io, ring: Ring, s: Space) -> Done {
        gt(io, ring.base + PER_PROCESS, ON << 16 | ON)?;
        if !wait(io, ring.base + PER_PROCESS, ON, ON) {
            return Err("private address tables do not turn on");
        }
        for base in ENGINES {
            // Not on the way the work itself loads them.
            if s.route == Route::Direct || base != ring.base {
                gt(io, base + DIRECTORY_VALID, u32::MAX)?;
                gt(io, base + DIRECTORY_BASE, s.base())?;
            }
        }
        let (valid, base) = (ring.base + DIRECTORY_VALID, ring.base + DIRECTORY_BASE);
        let load = [0x1100_0001, valid, u32::MAX, 0x1100_0001, base, s.base()];
        match s.route {
            Route::Together => {
                self.ahead = Some(load);
                return Ok(());
            }
            Route::Direct => return Ok(()),
            Route::List => {}
        }
        let serial = self.next()?;
        let copies = [
            0x1300_4002,
            (own(FENCES) + COPY_FENCE as u32 * 4) | 4,
            serial,
            0,
        ];
        let draws = [
            [0x7a00_0003, 1 << 20 | 2, 0, 0, 0],
            [0x7a00_0003, POST | 0x10a1, DRAW_DONE, serial, 0],
        ];
        let end = if ring.base == COPY.base {
            &copies[..]
        } else {
            draws.as_flattened()
        };
        for (i, &w) in load.iter().chain(end).enumerate() {
            io.store(ring.ring, i, w);
        }
        ring.run(io, load.len() + end.len(), serial, &mut self.now)
    }

    /// Two programs with the same addresses and different memory, each kept
    /// in its own. `memory`: card address of [`PAGES`] pages in one piece.
    /// Returns whether all went right, and an error if the engines may still
    /// use the memory. A wrong answer costs the desktop nothing: its own
    /// tests, at the end, say what it goes on with.
    pub fn try_private<D: Io>(
        &mut self,
        io: &mut D,
        memory: u64,
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        if self.failed {
            return Err("the engine is not used any more");
        }
        let card = u32::try_from(memory)
            .ok()
            .filter(|m| m % PAGE == 0 && *m != 0 && m.checked_add(PAGES as u32 * PAGE).is_some())
            .ok_or("bad memory for the private tables")?;
        let done = self.two_programs(io, card, say);
        if !self.failed {
            let copies = awake(io, |io| {
                all_shared(io)?;
                self.test_copy(io)
            });
            self.failed = copies.or_else(|_| self.recover(io, COPY)).is_err();
        }
        if !self.failed && self.draws.is_ok() {
            self.draws = awake(io, |io| self.test_draw(io)).or_else(|_| self.recover(io, DRAW));
            self.failed = self.draws.is_err();
        }
        if self.failed {
            return Err("an engine got stuck");
        }
        for at in (0..2 * DIRECTORY).step_by(PAGE as usize) {
            point(io, DIRECTORIES + at, self.memory + SCRATCH as u32 * PAGE);
        }
        publish_table(io);
        self.restarts = 0;
        if done != Ok(true) {
            self.route = None;
        }
        done
    }

    fn two_programs<D: Io>(
        &mut self,
        io: &mut D,
        card: u32,
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        let mut s = [0, 1].map(|n| {
            let first = n as usize * EACH;
            let s = Space::new(io, n, super::PAGES + first, card + first as u32 * PAGE, 1)?;
            s.map(io, INSIDE, s.page(HERE), 1);
            s.map(io, INSIDE + PAGE, s.page(THERE), 1);
            Ok::<_, &str>(s)
        });
        let [Ok(a), Ok(b)] = &mut s else {
            return Err("the directory cannot be written");
        };
        let boot = awake(io, |io| {
            FAULTS.into_iter().try_for_each(|r| gt(io, r, 0))?;
            Ok(io.reg(BOOT))
        })?;
        say(format_args!(
            "private: directories {:#x} and {:#x}, boot control {boot:#x}",
            a.base(),
            b.base()
        ));
        // Each step may cost a restart of its own: they must not use up what
        // the desktop has left.
        self.restarts = 0;
        let mut loaded = false;
        for (route, how) in [
            (Route::Together, "loaded in front of the work"),
            (Route::List, "loaded by a list of its own"),
            (Route::Direct, "written directly"),
        ] {
            (a.route, b.route) = (route, route);
            let done = self.own_copies(io, [*a, *b]);
            loaded = self.tell(io, how, done, say)?;
            if loaded {
                self.route = Some(route);
                break;
            }
            self.restarts = 0;
        }
        if !loaded {
            // For the next try: where such a write can be read, if anywhere.
            let [here, there] = awake(io, |io| {
                gt(io, COPY.base + DIRECTORY_VALID, u32::MAX)?;
                gt(io, COPY.base + DIRECTORY_BASE, a.base())?;
                Ok([DIRECTORY_BASE, READ_AT].map(|r| io.reg(COPY.base + r)))
            })?;
            say(format_args!(
                "private: no way to load a table works; the register reads {here:#x}, {there:#x}"
            ));
            return Ok(false);
        }
        let mut right = true;
        type Step<D> = fn(&mut Engine, &mut D, Space) -> Done;
        let steps: [(&str, bool, Step<D>, Space); 4] = [
            ("reading outside", false, Self::read_outside, *a),
            ("writing outside", false, Self::write_outside, *b),
            ("drawing outside", true, Self::draw_outside, *a),
            ("drawing inside", true, Self::draw_inside, *b),
        ];
        for (what, draws, step, s) in steps {
            if draws && self.draws.is_err() {
                continue;
            }
            let done = step(self, io, s);
            right &= self.tell(io, what, done, say)?;
            if self.restarts != 0 {
                say(format_args!(
                    "private: an engine got stuck, no more is tried"
                ));
                return Ok(false);
            }
        }
        let done = self.endless_inside(io, *a);
        right &= self.tell(io, "a list without end", done, say)?;
        say(format_args!(
            "private: {}",
            if right {
                "every program stays in its own memory"
            } else {
                "NOT to be relied on"
            }
        ));
        Ok(right)
    }

    /// Log a step and what faults the engines noted during it.
    fn tell(
        &mut self,
        io: &mut impl Io,
        what: &str,
        done: Done,
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        let faults = awake(io, |io| {
            let found = FAULTS.map(|r| io.reg(r));
            FAULTS.into_iter().try_for_each(|r| gt(io, r, 0))?;
            Ok(found)
        })
        .unwrap_or([u32::MAX; 2]);
        say(format_args!(
            "private: {what}: {} (faults {:#x} {:#x})",
            done.err().unwrap_or("right"),
            faults[0],
            faults[1]
        ));
        if self.failed {
            return Err("an engine got stuck");
        }
        Ok(done.is_ok())
    }

    fn copy_inside<D: Io>(&mut self, io: &mut D, s: Space, to: u32, from: u32) -> Done {
        let [to, from] = [to, from].map(|at| Surface {
            at,
            w: 32,
            h: 32,
            pitch: 128,
        });
        self.inside(io, COPY, s, |e, io, _| {
            e.send_copy(io, to, from, SQUARE, 0, 0)
        })
    }

    /// Each program copies its page: same addresses, other memory.
    fn own_copies<D: Io>(&mut self, io: &mut D, both: [Space; 2]) -> Done {
        self.prepare(io);
        for s in both {
            fill(io, s.first + HERE, |i| dot(s.slot, i));
            fill(io, s.first + THERE, |_| GUARD);
        }
        for s in both {
            self.copy_inside(io, s, INSIDE + PAGE, INSIDE)?;
        }
        let good = |s: Space| holds(io, s.first + THERE, |i| dot(s.slot, i));
        if !both.into_iter().all(good) {
            return Err("a program's copy is not in its memory");
        }
        self.untouched(io)
    }

    fn read_outside<D: Io>(&mut self, io: &mut D, s: Space) -> Done {
        self.prepare(io);
        fill(io, s.first + THERE, |_| GUARD);
        self.copy_inside(io, s, INSIDE + PAGE, own(SOURCE))?;
        if !holds(io, s.first + THERE, |_| 0) {
            return Err("a program read what is not its own");
        }
        self.untouched(io)
    }

    fn write_outside<D: Io>(&mut self, io: &mut D, s: Space) -> Done {
        self.prepare(io);
        fill(io, s.first + HERE, |i| dot(s.slot, i));
        self.copy_inside(io, s, own(TARGET), INSIDE)?;
        self.untouched(io)?;
        if !holds(io, s.first + BLANK, |i| dot(s.slot, i)) {
            return Err("what a program wrote outside is not on its blank page");
        }
        Ok(())
    }

    /// The test triangle. Its state is mapped, the page it draws on is not.
    fn draw_outside<D: Io>(&mut self, io: &mut D, s: Space) -> Done {
        self.draw_private(io, s, BLANK)
    }
    fn draw_inside<D: Io>(&mut self, io: &mut D, s: Space) -> Done {
        s.map(io, own(TARGET), s.page(THERE), 1);
        self.draw_private(io, s, THERE)
    }
    fn draw_private<D: Io>(&mut self, io: &mut D, s: Space, page: usize) -> Done {
        self.prepare(io);
        fill(io, s.first + page, |_| GUARD);
        s.map(io, own(STATE), self.memory + STATE as u32 * PAGE, 1);
        self.inside(io, DRAW, s, |e, io, _| e.send_draw(io, None, RED))?;
        self.untouched(io)?;
        if !triangle_on(io, s.first + page) {
            return Err("a program's drawing is not in its memory");
        }
        Ok(())
    }

    /// Stopped like any other, and the shared table is back.
    fn endless_inside<D: Io>(&mut self, io: &mut D, s: Space) -> Done {
        let ring = Ring {
            limit_us: speed::LIMIT_US,
            ..COPY
        };
        let ended = self.inside(io, ring, s, |e, io, ring| e.endless_copy(io, ring));
        if ended.is_ok() || self.restarts == 0 {
            return Err("it ended by itself");
        }
        // Asleep, an engine's registers say nothing.
        awake(io, |io| {
            if ENGINES.iter().any(|b| io.reg(b + PER_PROCESS) & ON != 0) {
                return Err("private address tables stay on");
            }
            Ok(())
        })
    }

    /// What no program may see or change: the pages of the driver's tests.
    fn prepare(&self, io: &mut impl Io) {
        fill(io, SOURCE, |i| dot(2, i));
        fill(io, TARGET, |_| GUARD);
    }
    fn untouched(&self, io: &impl Io) -> Done {
        if holds(io, SOURCE, |i| dot(2, i)) && holds(io, TARGET, |_| GUARD) {
            return Ok(());
        }
        Err("a program CHANGED what is not its own")
    }
}

fn dot(who: u32, i: usize) -> u32 {
    0xa000_0000 | who << 24 | (i as u32 * 0x101)
}
fn fill(io: &mut impl Io, page: usize, v: impl Fn(usize) -> u32) {
    (0..1024).for_each(|i| io.store(page, i, v(i)));
    io.publish(page, 1024);
}
fn holds(io: &impl Io, page: usize, v: impl Fn(usize) -> u32) -> bool {
    (0..1024).all(|i| io.load(page, i) == v(i))
}
