// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Private address tables: does the render engine keep two programs apart
//! that use the same addresses? Tested at every start: programs draw on this
//! card only if it does (`spaces.rs`, docs/hp-3d-webgl-plan.md).
//!
//! Volume 5 ("Per-Process GTT"), 32-bit form: four directories of 1 GiB,
//! each of 512 tables of 2 MiB, all entries 64 bits wide. Volume 2c
//! ("GFX_MODE", "PDP0"): a bit chooses them, and it counts from the moment
//! the directories are loaded. That is done by commands in the ring, the
//! first directory's lower half last. The ring itself and the fence stay in
//! the shared table.
use super::{
    super::{Done, Io, wait},
    DRAW, Engine, FAULT, FAULT_AT, FENCE, GFX_MODE, GUARD, OWN, PAGE, Ring, SPACES, STATE, TARGET,
    awake, card,
    draw::{RED, Shape, TEST_PAGE, all_anew, clean, reset, triangle},
};

/// GFX_MODE, "Per-Process GTT Enable".
const OWN_TABLES: u32 = 1 << 9;
/// Lower halves of the four directories' addresses, 8 bytes apart.
const DIRECTORIES: u32 = 0x270;
/// Bit 31 of the first one's upper half: still loading.
const LOADING: u32 = 1 << 31;
const SETTLE_US: u64 = 2000;

/// Present, and may be written. No other bits: cached as choice 0 of `PAT`
/// says, which is not at all.
pub(super) const PRESENT: u64 = 3;

const BLUE: u32 = 0xff00_00ff;

// The pages of one space.
const DIRECTORY: usize = 0;
/// For the 2 MiB in which this driver's own addresses lie.
const TABLE: usize = 1;
/// All of their entries lead to the blank page.
const NO_DIRECTORY: usize = 2;
const NO_TABLE: usize = 3;
const BLANK: usize = 4;
const PIXELS: usize = 5;
/// In place of the shared fence, should the card write it here after all.
const FENCES: usize = 6;
pub(super) const EACH: usize = 7;

/// How the directories are loaded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Route {
    /// As the volume asks for: by commands in front of the work.
    Ring,
    /// Written by the CPU while the engine is idle.
    Direct,
}

/// The addresses one program sees.
#[derive(Clone, Copy)]
struct Space {
    /// Its first page among the driver's own.
    first: usize,
    /// Card address of the driver's first page.
    memory: u64,
}

impl Space {
    fn card(self, page: usize) -> u64 {
        self.memory + (self.first + page) as u64 * u64::from(PAGE)
    }

    /// Every address leads somewhere: to the blank page, but for the
    /// driver's own state and fence.
    fn build(self, io: &mut impl Io, state: u64) -> Done {
        let all = |io: &mut _, page: usize, to: usize| {
            (0..512).for_each(|n| self.put(io, page, n, self.card(to)));
        };
        all(io, DIRECTORY, NO_TABLE);
        all(io, NO_DIRECTORY, NO_TABLE);
        all(io, NO_TABLE, BLANK);
        all(io, TABLE, BLANK);
        self.put(io, DIRECTORY, (OWN >> 21) as usize & 511, self.card(TABLE));
        self.put(io, TABLE, slot(STATE), state);
        self.put(io, TABLE, slot(FENCE), self.card(FENCES));
        for w in 0..1024 {
            io.store(self.first + FENCES, w, 0);
        }
        for page in [DIRECTORY, TABLE, NO_DIRECTORY, NO_TABLE, FENCES] {
            io.publish(self.first + page, 1024);
        }
        let there = |page, n: usize| io.load(self.first + page, n * 2);
        if there(TABLE, slot(STATE)) != (state | PRESENT) as u32
            || there(NO_DIRECTORY, 511) != (self.card(NO_TABLE) | PRESENT) as u32
        {
            return Err("the private tables cannot be written");
        }
        Ok(())
    }

    fn put(self, io: &mut impl Io, page: usize, n: usize, to: u64) {
        let v = to | PRESENT;
        io.store(self.first + page, n * 2, v as u32);
        io.store(self.first + page, n * 2 + 1, (v >> 32) as u32);
    }

    /// Where the test page's address leads.
    fn target(self, io: &mut impl Io, to: usize) {
        self.put(io, TABLE, slot(TARGET), self.card(to));
        io.publish(self.first + TABLE, 1024);
    }

    fn directories(self) -> [u64; 4] {
        [DIRECTORY, NO_DIRECTORY, NO_DIRECTORY, NO_DIRECTORY].map(|p| self.card(p))
    }
}

/// One of the driver's own pages in the table that covers them.
fn slot(page: usize) -> usize {
    (OWN / PAGE) as usize % 512 + page
}

/// The registers in the order they must be written in.
fn loads(directories: [u64; 4]) -> [(u32, u32); 8] {
    let mut out = [(0, 0); 8];
    for (i, n) in [3, 2, 1, 0].into_iter().enumerate() {
        let r = DRAW.at(DIRECTORIES) + n as u32 * 8;
        out[i * 2] = (r + 4, (directories[n] >> 32) as u32);
        out[i * 2 + 1] = (r, directories[n] as u32);
    }
    out
}

/// Choose the private tables or the shared one. The commands returned must
/// go in front of the next work, which is when it counts.
pub(super) fn choose(
    io: &mut impl Io,
    directories: [u64; 4],
    on: bool,
    route: Route,
) -> Done<([u32; 42], usize)> {
    let v = if on { OWN_TABLES } else { 0 };
    let mode = DRAW.at(GFX_MODE);
    io.write(mode, OWN_TABLES << 16 | v);
    if !wait(io, mode, OWN_TABLES, v, SETTLE_US) {
        return Err(if on {
            "the card does not take private tables"
        } else {
            "private tables stay on"
        });
    }
    let mut words = [0; 42];
    let (first, rest) = words.split_at_mut(18);
    first.copy_from_slice(&all_anew());
    let loads = loads(directories);
    match route {
        Route::Ring => {
            for (to, (r, v)) in rest.chunks_mut(3).zip(loads) {
                // MI_LOAD_REGISTER_IMM
                to.copy_from_slice(&[0x1100_0001, r, v]);
            }
            Ok((words, 42))
        }
        Route::Direct => {
            for (r, v) in loads {
                io.write(r, v);
            }
            if !wait(io, DRAW.at(DIRECTORIES) + 4, LOADING, 0, SETTLE_US) {
                return Err("the directories do not load");
            }
            Ok((words, 18))
        }
    }
}

/// The shared table only, whatever was before.
pub(super) fn share(io: &mut impl Io) -> Done {
    io.write(DRAW.at(GFX_MODE), OWN_TABLES << 16);
    if !wait(io, DRAW.at(GFX_MODE), OWN_TABLES, 0, SETTLE_US) {
        return Err("private tables stay on");
    }
    Ok(())
}
pub(super) fn shared_only(io: &impl Io) -> bool {
    io.reg(DRAW.at(GFX_MODE)) & OWN_TABLES == 0
}

impl Engine {
    /// Two programs with the same addresses and different memory, each kept
    /// in its own: the inner result. Whatever it is, the engines must pass
    /// their own tests afterwards. `draws` says whether tints go on; an
    /// outer error means that the copies suffered, and nothing is used.
    pub fn try_private(&mut self, io: &mut impl Io) -> Done<Done> {
        if self.failed {
            return Err("the engine is not used any more");
        }
        if self.draws.is_err() {
            return Ok(self.draws);
        }
        self.route = None;
        let mut asked = self.domains;
        let mut found = Err("not tested");
        let copies = awake(io, &mut asked, |io| {
            // The desktop's own work goes on as it passed its test.
            let context = self.context;
            found = self.private(io);
            self.context = context;
            self.ahead = self.resting();
            io.mark(format_args!("back to the shared table"));
            let mut draws = self.draw_in_shared(io);
            if draws.is_err() {
                reset(io);
                // Right only with a new start in between is not right.
                found = found.and(Err("the shared table does not come back"));
                draws = self.draw_in_shared(io);
            }
            self.draws = draws;
            self.test(io)
        });
        self.domains = asked;
        self.failed = copies.is_err();
        io.mark(format_args!(
            "private tables: {}; drawing after them: {}; copies after them: {}",
            found
                .err()
                .unwrap_or("every program stays in its own memory"),
            self.draws.err().unwrap_or("right"),
            copies.err().unwrap_or("right")
        ));
        copies?;
        if self.draws.and(found).is_err() {
            self.route = None;
        }
        Ok(self.draws.and(found))
    }

    fn draw_in_shared(&mut self, io: &mut impl Io) -> Done {
        if !shared_only(io) {
            return Err("private tables stay on");
        }
        self.test_draw(io)
    }

    fn private(&mut self, io: &mut impl Io) -> Done {
        let state = self.memory + STATE as u64 * u64::from(PAGE);
        let spaces = [0, 1].map(|n| Space {
            first: SPACES + n * EACH,
            memory: self.memory,
        });
        for s in spaces {
            s.build(io, state)?;
        }
        // Volume 2c wants a place for the state too, for tables that are to
        // outlast the engine's sleep. Ours need not.
        let done = self.each_way(io, spaces);
        if done.is_ok() || self.context {
            return done;
        }
        self.place_for_state(io)?;
        io.mark(format_args!("the same with a place for the engine's state"));
        self.each_way(io, spaces)
    }

    fn each_way(&mut self, io: &mut impl Io, spaces: [Space; 2]) -> Done {
        let mut done = Ok(());
        for (route, how) in [
            (Route::Ring, "loaded by commands"),
            (Route::Direct, "written by the CPU"),
        ] {
            io.mark(format_args!("private tables {how}: they start now"));
            forget_faults(io);
            done = self.two_programs(io, spaces, route);
            self.tell(io, how, done);
            if done.is_ok() {
                forget_faults(io);
                done = self.outside(io, spaces[0], route);
                self.tell(io, "outside its memory", done);
                if done.is_ok() {
                    self.route = Some(card::private::Route {
                        how: route,
                        context: self.context,
                    });
                }
                break;
            }
            // Known again before the next way, and before the shared table.
            reset(io);
        }
        done
    }

    /// One drawing with the addresses of `s`, then the shared table again,
    /// whatever came of it.
    fn draw_inside(&mut self, io: &mut impl Io, s: Space, route: Route, color: u32) -> Done {
        let ring = Ring {
            or_in: s.first + FENCES,
            ..DRAW
        };
        let who = (s.first - SPACES) / EACH + 1;
        io.mark(format_args!("program {who} draws"));
        let done = choose(io, s.directories(), true, route).and_then(|(words, n)| {
            self.draw(io, ring, &words[..n], Shape::Triangle(TEST_PAGE), color)
        });
        if (0..2).any(|w| io.load(ring.or_in, ring.fence + w) != 0) {
            io.say(format_args!("the fence came out in the program's memory"));
        }
        io.mark(format_args!(
            "program {who} is done; the shared table again"
        ));
        let back = choose(io, s.directories(), false, route)
            .and_then(|(words, n)| self.list(io, ring, &words[..n]))
            .and_then(|()| {
                if shared_only(io) {
                    Ok(())
                } else {
                    Err("private tables stay on")
                }
            });
        done.and(back)
    }

    /// The same address, drawn on by two programs.
    fn two_programs(&mut self, io: &mut impl Io, both: [Space; 2], route: Route) -> Done {
        clean(io, TARGET);
        for s in both {
            s.target(io, PIXELS);
            clean(io, s.first + PIXELS);
            clean(io, s.first + BLANK);
        }
        for (s, color) in both.into_iter().zip([RED, BLUE]) {
            self.draw_inside(io, s, route, color)?;
        }
        self.untouched(io)?;
        for (s, color) in both.into_iter().zip([RED, BLUE]) {
            self.judge(io, s.first + PIXELS, "private", |x, y, v| {
                triangle(x, y, v, color)
            })?;
        }
        Ok(())
    }

    /// An address that is not the program's: the shared page stays as it
    /// was, and the drawing ends on the blank page.
    fn outside(&mut self, io: &mut impl Io, s: Space, route: Route) -> Done {
        clean(io, TARGET);
        clean(io, s.first + PIXELS);
        clean(io, s.first + BLANK);
        s.target(io, BLANK);
        self.draw_inside(io, s, route, RED)?;
        self.untouched(io)?;
        if !holds_guard(io, s.first + PIXELS) {
            return Err("an old address is still used");
        }
        self.judge(io, s.first + BLANK, "blank page", |x, y, v| {
            triangle(x, y, v, RED)
        })
    }

    fn untouched(&self, io: &impl Io) -> Done {
        if holds_guard(io, TARGET) {
            return Ok(());
        }
        Err("the private tables do not count: the shared page was drawn on")
    }

    fn tell(&self, io: &mut impl Io, what: &str, done: Done) {
        io.mark(format_args!(
            "private tables, {what}: {} (faults {:#x} {:#x} {:#x})",
            done.err().unwrap_or("right"),
            io.reg(FAULT),
            io.reg(FAULT_AT),
            io.reg(FAULT_AT + 4)
        ));
    }
}

fn holds_guard(io: &impl Io, page: usize) -> bool {
    (0..1024).all(|i| io.load(page, i) == GUARD)
}

fn forget_faults(io: &mut impl Io) {
    if io.reg(FAULT) != 0 {
        io.write(FAULT, 0);
    }
}
