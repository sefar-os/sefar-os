// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Drawing with programs, the desktop's own tests and what other programs
//! ask for. What a draw is made of, how it is tested at every start and how
//! orders are carried out is the same as on an HD Graphics 4000: the files
//! `../gen7_*.rs` below know no card. What they ask of one is here:
//! - `put.rs`: the tables and commands of a draw,
//! - `recode.rs`: programs in this card's instructions,
//! - `spaces.rs`: the addresses each program sees,
//! - this file: jobs, and what comes after one that failed.
//!
//! Plan and stages: docs/hp-3d-webgl-plan.md.
use super::{
    super::{Step, times::lap},
    draw, private as tables, *,
};

#[path = "../gen7_apps.rs"]
pub mod apps;
#[path = "../gen7_clock.rs"]
pub mod clock;
#[path = "../gen7_eu.rs"]
pub mod eu;
#[path = "spaces.rs"]
pub mod private;
#[path = "put.rs"]
mod put;
#[path = "recode.rs"]
mod recode;
#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
#[path = "../gen7_threads.rs"]
pub mod threads;
#[path = "../gen7_3d.rs"]
pub mod three;
use threads::Crew;
pub type Rest = three::rest::Rest;

const NAME: &str = "UHD Graphics 630";
/// The pages of the tests' pictures come after these, far from the
/// pointer's address.
pub const PAGES: usize = 512;
const _: () = assert!(
    OWN + (PAGES + three::PAGES) as u32 * PAGE <= BANK
        && OWN + PAGES as u32 * PAGE > POINTER_AT + AHEAD * PAGE
);

/// In the header of a message with colors: that a second color, depths, a
/// mask or stencils come along (volume 7, "Render Target Write").
const BESIDE_COLORS: u32 = 15 << 11;
/// Every one of them is tried at the start and used only if it is right. The
/// last only in a build that asks for it, until a real card has shown it.
struct Built {
    vertices: bool,
    together: bool,
    threads: bool,
    clock: bool,
    four: bool,
}
const BUILT: Built = Built {
    vertices: true,
    together: true,
    threads: true,
    clock: true,
    four: cfg!(test) && option_env!("SEFAR_NO_FOUR").is_none()
        || option_env!("SEFAR_GEN9_FOUR").is_some(),
};
/// In a third of 50 MHz each. Volume 2c has none of these registers; as in
/// Intel's own driver for Linux (MIT licence: GEN9_FREQUENCY,
/// GEN9_CAGF_MASK, GEN9_FREQ_SCALER and `rps_limits` of
/// drivers/gpu/drm/i915/gt).
const STEPS: clock::Steps = clock::Steps {
    asked: 23,
    now: (23, 511),
    each: 3,
    limits: (23, 14),
    // On desktops 350 MHz is both, of up to 1100 and more.
    between: true,
};

/// Commands that go in front of a list's own, and how many words count.
pub type Ahead = ([u32; 48], usize);
fn ahead(parts: [&[u32]; 2]) -> Ahead {
    let (mut all, mut n) = ([0; 48], 0);
    for &w in parts.into_iter().flatten() {
        all[n] = w;
        n += 1;
    }
    (all, n)
}

/// So often a program may stop the engine at the start, then nobody but the
/// blitter is used.
const RESTARTS: u32 = 3;

/// Keep both engines awake during `f`: both have passed their tests.
fn awake<T, D: Io>(io: &mut D, f: impl FnOnce(&mut D) -> Done<T>) -> Done<T> {
    super::awake(io, &mut [true, true, false], f)
}
fn wait_for(io: &impl Io, r: u32, mask: u32, value: u32, us: u64) -> bool {
    wait(io, r, mask, value, us)
}
/// The next of the larger tests begins, while nothing runs.
fn begins(io: &impl Io, what: core::fmt::Arguments) {
    io.mark(format_args!("next: {what}"));
}
/// Before a list with programs, while the engines are awake.
fn may_draw(io: &mut impl Io) -> Done {
    draw::ready(io)
}

fn point(io: &mut impl Io, at: u32, card: u32) {
    io.set_entry(at / PAGE, u64::from(card) | 1);
}
fn publish_table(io: &mut impl Io) {
    let _ = io.entry(OWN / PAGE);
}

impl Ring {
    /// Run the render engine's first `words`, see `run`.
    fn run(self, io: &mut impl Io, words: usize, serial: u32, spent: &mut Stages) -> Done {
        let mut at = io.now();
        let done = run(io, self, words, serial);
        if io.reg(DRAW.at(draw::CONTEXT_AT)) & 1 != 0 {
            draw::forget_place(io);
        }
        lap(io, &mut at, &mut spent.work);
        done
    }
}

impl Engine {
    pub(super) fn next(&mut self) -> Done<u32> {
        self.serial = self.serial.checked_add(1).ok_or("too many jobs")?;
        Ok(self.serial)
    }

    /// Where addresses that are nobody's lead. The kernel gives no memory
    /// above 4 GiB to a card (kernel/src/iommu/vtd.rs, `find_room`).
    fn nowhere(&self) -> u32 {
        u32::try_from(self.scratch() & !1).expect("memory below 4 GiB")
    }

    /// Is the card still of use after a job that failed?
    pub fn works(&self) -> bool {
        !self.failed
    }
    /// Nothing hangs here that may not be started anew.
    fn left_alone(&self, _: &impl Io) -> bool {
        false
    }

    /// A job of the desktop's comes next: the card is slow again, if no
    /// program drew for a while.
    pub(super) fn desktop_next(&mut self, io: &mut impl Io) {
        self.calm(io);
    }

    /// In front of a list of the desktop's own.
    pub(super) fn resting(&self) -> Option<Ahead> {
        self.context.then(|| ahead([self.before(), &[]]))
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

    /// A list did not end as it should: the render engine starts anew, with
    /// the shared table, and is tested. If it does not come back, the
    /// desktop goes on with the blitter, if that one still copies.
    fn recover(&mut self, io: &mut impl Io, _: Ring) -> Done {
        self.restarts += 1;
        self.draws = match self.restarts {
            0..=RESTARTS => awake(io, |io| {
                draw::reset(io);
                off(io, DRAW)?;
                tables::share(io)?;
                self.test_draw(io)
            }),
            _ => Err("the render engine got stuck too often"),
        };
        if let Err(why) = self.draws {
            io.tell(Step::Look, format_args!("the render engine: {why}"));
            self.failed = awake(io, |io| self.test(io)).is_err();
        }
        self.draws
    }

    /// A job that reaches nothing but the pages of `s`. The ring and the
    /// fence stay in the shared table. `f` runs its lists in the ring it is
    /// given.
    fn inside<D: Io>(
        &mut self,
        io: &mut D,
        ring: Ring,
        s: private::Space,
        f: impl FnOnce(&mut Self, &mut D, Ring) -> Done,
    ) -> Done {
        if self.failed {
            return Err("the engine is not used any more");
        }
        self.draws?;
        self.now = Stages {
            jobs: 1,
            ..Stages::default()
        };
        let ring = Ring {
            or_in: s.fences(),
            ..ring
        };
        let context = self.context;
        self.context |= s.route.context;
        let mut at = io.now();
        let done = awake(io, |io| {
            lap(io, &mut at, &mut self.now.wake);
            let done = self
                .enter(io, s)
                .and_then(|()| f(self, io, ring))
                .and_then(|()| self.leave(io, ring, s));
            self.context = context;
            self.ahead = self.resting();
            if let Err(why) = done {
                let again = self.recover(io, ring);
                io.tell(
                    Step::Over,
                    format_args!(
                        "render job: {why}; {}",
                        again.err().unwrap_or("right again")
                    ),
                );
            }
            at = io.now();
            done
        });
        lap(io, &mut at, &mut self.now.wake);
        self.context = context;
        self.ahead = self.resting();
        self.worked += self.now.work;
        done
    }

    fn enter(&mut self, io: &mut impl Io, s: private::Space) -> Done {
        let mut at = io.now();
        let (words, n) = tables::choose(io, s.directories(), true, s.route.how)?;
        self.ahead = Some(ahead([self.before(), &words[..n]]));
        lap(io, &mut at, &mut self.now.start);
        Ok(())
    }

    /// The shared table again, and the engine has seen it.
    fn leave(&mut self, io: &mut impl Io, ring: Ring, s: private::Space) -> Done {
        let mut at = io.now();
        let (words, n) = tables::choose(io, s.directories(), false, s.route.how)?;
        self.list(io, ring, &words[..n])?;
        lap(io, &mut at, &mut self.now.stop);
        if !tables::shared_only(io) {
            return Err("private tables stay on");
        }
        Ok(())
    }
}
