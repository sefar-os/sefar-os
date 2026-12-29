// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How fast the card runs (docs/webgl-card-plan.md, "التعريف 0.17.0"). The
//! firmware leaves it at the lowest of its speeds, and it stays there until
//! somebody asks for another one. This driver asks for the steady one, the
//! speed the card can keep up for as long as it likes, while programs draw,
//! and for the lowest again when they have not for a while. It never asks
//! for more than the steady one; if that is the lowest (`Steps::between`),
//! for the middle between the lowest and the most.
//!
//! Only after a trial at the start: the same pictures at both speeds, and
//! draws that never end. If one is wrong, or it is not quicker, it stays as
//! it was.
//!
//! Registers, their names and bits as in Intel's own driver for Linux (MIT
//! licence: gt/intel_rps.c, gt/intel_gt_regs.h and intel_mchbar_regs.h of
//! drivers/gpu/drm/i915). Speeds are counted in the steps of the card
//! (`STEPS`).
use super::{
    apps::{self, Asked, RAW, Side, TEST_BYTES},
    threads::WIDE,
    three::Match,
    *,
};
use alloc::vec::Vec;
use core::fmt::Arguments;

/// Only in a build that asks for it, until a real card has shown it.
pub(super) const ASK: bool = BUILT.clock;

/// GEN6_RPNSWREQ: what is asked for.
const ASKED: u32 = 0xa008;
/// GEN6_RPSTAT1: how fast it runs.
const NOW: u32 = 0xa01c;
/// GEN6_RP_STATE_CAP: the most, the steady one and the least, a byte each,
/// in 50 MHz.
const CAN: u32 = 0x14_5998;
/// GEN6_RP_CONTROL; bit 7: requests count.
const CONTROL: u32 = 0xa024;
const ENABLE: u32 = 1 << 7;
/// GEN6_PMIER: which events of this kind may interrupt.
const EVENTS: u32 = 0x4_402c;
/// So long a change may take during the trial.
const CHANGE_US: u64 = 50_000;
/// So long after a program's last draw the desktop's next one slows down.
/// Nothing is done meanwhile: without work the card waits at the speed it
/// has.
const CALM_US: u64 = 1_000_000;

/// How a card counts its speed.
pub(super) struct Steps {
    /// Where `ASKED` has it.
    pub asked: u32,
    /// Where `NOW` has it, and how many bits.
    pub now: (u32, u32),
    /// So many are 50 MHz.
    pub each: u32,
    /// Where GEN6_RP_INTERRUPT_LIMITS has the most and the least.
    pub limits: (u32, u32),
    /// Its steady speed may be the lowest it has.
    pub between: bool,
}
impl Steps {
    /// What programs draw with, of a card that can do these.
    pub(super) fn busy(&self, [most, steady, least]: [u32; 3]) -> u32 {
        if self.between && steady == least {
            return least + (most.max(least) - least) / 2 / self.each * self.each;
        }
        steady
    }
    fn mhz(&self, steps: u32) -> u32 {
        steps * 50 / self.each
    }
    fn runs_at(&self, now: u32) -> u32 {
        now >> self.now.0 & self.now.1
    }
    /// Between which speeds the card may say that it wants another one.
    fn limits(&self, most: u32, least: u32) -> u32 {
        most << self.limits.0 | least << self.limits.1
    }
}

/// The speeds this driver goes between, in the card's steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    least: u32,
    /// While programs draw; 0: never asked for.
    pub(super) steady: u32,
    up: bool,
    /// A program's last draw.
    last: u64,
}

impl Engine {
    /// Which it is from here on. `Ok(false)`: as before, and all is well.
    pub(super) fn try_pace<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        self.pace = Pace::default();
        let c = self.clock(io)?;
        let [most, _, least] = c.speeds();
        let steady = STEPS.busy(c.speeds());
        if !(least != 0 && least < steady && steady <= most && c.asked >> STEPS.asked <= steady) {
            say(format_args!("clock: stays as the firmware has it"));
            return Ok(false);
        }
        begins(
            io,
            format_args!(
                "the clock, {} MHz and {}",
                STEPS.mhz(least),
                STEPS.mhz(steady)
            ),
        );
        self.pace.least = least;
        let crew = self.apps.crew;
        let mut were = Vec::new();
        let good = self.sooner(io, shared, steady, &mut were, open, say);
        if let Err(why) = good {
            say(format_args!("clock: FAILED, {why}"));
        }
        // Nothing stays changed for a speed that is not used.
        if good != Ok(true) && self.works() && !were.is_empty() {
            awake(io, |io| {
                were.iter().rev().for_each(|&(r, v)| io.write(r, v));
                Ok(())
            })?;
            say(format_args!("clock: requests are as they were again"));
        }
        // Slow until a program draws, whatever came out.
        if self.works() {
            self.ask(io, least)?;
        }
        if good == Ok(true) && self.works() {
            self.pace.steady = steady;
            say(format_args!(
                "clock: {} MHz while programs draw, else {}",
                STEPS.mhz(steady),
                STEPS.mhz(least)
            ));
            return Ok(true);
        }
        say(format_args!("clock: {} MHz from here on", STEPS.mhz(least)));
        // A draw that did not end took the many threads along.
        self.apps.crew = crew;
        if self.works() && self.cubes(io, shared, open, say) != Ok(true) {
            return Err("not even the lowest speed is right any more");
        }
        Ok(false)
    }

    fn sooner<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        steady: u32,
        were: &mut Vec<(u32, u32)>,
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        let least = self.pace.least;
        self.ask(io, least)?;
        let (slow, before) = self.both(io, shared[2], open)?;
        let mut enabled = false;
        loop {
            let took = self.ask(io, steady)?;
            let (fast, after) = self.both(io, shared[2], open)?;
            let clock = self.clock(io)?;
            match took {
                Some(us) => say(format_args!(
                    "clock: {} MHz after {us} us",
                    STEPS.mhz(steady)
                )),
                None => say(format_args!("clock: it did not follow")),
            }
            let m = [0, 1].map(|n| Match::new(&fast[n], &slow[n], WIDE.0 as usize));
            let right = m.iter().all(Match::good);
            say(format_args!(
                "clock: the two pictures took {before} us with {} MHz asked for, {after} us with {}: {}",
                STEPS.mhz(least),
                STEPS.mhz(steady),
                if right { "right" } else { "WRONG" }
            ));
            say(format_args!("{clock}"));
            if !right {
                return Ok(false);
            }
            // By a tenth at least: less is chance.
            if after * 10 <= before * 9 {
                break;
            }
            // Requests may not count yet. No event may interrupt: nobody
            // would answer it.
            if enabled || took.is_some() || clock.control & ENABLE != 0 || io.reg(EVENTS) != 0 {
                return Ok(false);
            }
            enabled = true;
            *were = self.enable(io, clock.speeds())?;
        }
        self.many_are_right(io, shared, open, say)
    }

    /// The two pictures the threads were timed with, and how long the card
    /// took for them.
    fn both<D: Io>(
        &mut self,
        io: &mut D,
        shared: u64,
        open: &impl Fn(&mut D, usize, usize),
    ) -> Done<([Vec<u32>; 2], u64)> {
        (0..3).for_each(|who| self.dismiss(io, who));
        let bank = self.admit(io, 2, shared, TEST_BYTES[2])?;
        open(io, bank, 2);
        let (sides, how) = self.wide_ones()?;
        let (one, a) = self.wide(io, bank, sides[0], how)?;
        let (two, b) = self.wide(io, bank, sides[1], how)?;
        Ok(([one, two], a + b))
    }

    /// Ask for a speed. How long it took, if the card has it by then.
    fn ask(&mut self, io: &mut impl Io, steps: u32) -> Done<Option<u64>> {
        awake(io, |io| {
            let from = io.now();
            io.write(ASKED, steps << STEPS.asked);
            let there = wait_for(
                io,
                NOW,
                STEPS.now.1 << STEPS.now.0,
                steps << STEPS.now.0,
                CHANGE_US,
            );
            Ok(there.then(|| io.now().wrapping_sub(from)))
        })
    }

    /// Have requests count, as `rps_set_power` and `rps_set` do it: all
    /// events masked, the numbers for a card that is not in a hurry. Times in
    /// 1280 ns. What was there before, in the order of the writes.
    fn enable(&mut self, io: &mut impl Io, [most, _, least]: [u32; 3]) -> Done<Vec<(u32, u32)>> {
        let time = |us: u32| us * 100 / 128;
        awake(io, |io| {
            let new = [
                (0xa168, u32::MAX),                  // GEN6_PMINTRMSK
                (0xa010, 50_000),                    // GEN6_RP_DOWN_TIMEOUT
                (0xa070, 10),                        // GEN6_RP_IDLE_HYSTERSIS
                (0xa068, time(16_000)),              // GEN6_RP_UP_EI
                (0xa02c, time(16_000 * 95 / 100)),   // GEN6_RP_UP_THRESHOLD
                (0xa06c, time(32_000)),              // GEN6_RP_DOWN_EI
                (0xa030, time(32_000 * 85 / 100)),   // GEN6_RP_DOWN_THRESHOLD
                (0xa014, STEPS.limits(most, least)), // GEN6_RP_INTERRUPT_LIMITS
                // The usual way of pictures and films, by average load.
                (CONTROL, 1 << 11 | 2 << 9 | 1 << 8 | ENABLE | 2 << 3 | 2),
            ];
            let were = new.iter().map(|&(r, _)| (r, io.reg(r))).collect();
            new.iter().for_each(|&(r, v)| io.write(r, v));
            Ok(were)
        })
    }

    /// A program draws next. The register is looked at each time: a restart
    /// of an engine may have changed it.
    pub(super) fn hurry(&mut self, io: &mut impl Io) {
        let v = self.pace.steady << STEPS.asked;
        if v == 0 || self.failed {
            return;
        }
        let done = awake(io, |io| {
            if io.reg(ASKED) != v {
                io.write(ASKED, v);
            }
            Ok(())
        });
        self.pace.up |= done.is_ok();
        self.pace.last = io.now();
    }

    /// The desktop draws next: slow again, if no program drew for a while.
    pub(super) fn calm(&mut self, io: &mut impl Io) {
        if self.pace.up && io.now().wrapping_sub(self.pace.last) >= CALM_US {
            self.slow_down(io);
        }
    }
    /// Unless an engine hangs: then nothing of the card is touched, and it
    /// keeps the speed it has.
    pub(super) fn slow_down(&mut self, io: &mut impl Io) {
        if !self.pace.up || self.failed {
            return;
        }
        let v = self.pace.least << STEPS.asked;
        let done = awake(io, |io| {
            io.write(ASKED, v);
            Ok(())
        });
        self.pace.up = done.is_err();
    }
    /// A draw did not end: never fast again until the next start.
    pub(super) fn not_so_fast(&mut self, io: &mut impl Io) {
        self.slow_down(io);
        self.pace.steady = 0;
    }

    /// Only read: how fast the card runs, and how it deals out its pixels.
    pub fn clock(&mut self, io: &mut impl Io) -> Done<Clock> {
        awake(io, |io| {
            Ok(Clock {
                now: io.reg(NOW),
                asked: io.reg(ASKED),
                can: io.reg(CAN),
                mode: io.reg(0x7008),
                control: io.reg(CONTROL),
                // Limits, and whether it may sleep.
                more: [0xa014, 0xa090, 0xa094].map(|r| io.reg(r)),
            })
        })
    }

    /// What each wide picture is, and how it is sent.
    pub(super) fn wide_ones(&self) -> Done<([Side; 2], Asked)> {
        let raw = self.apps.vertices.is_some_and(|v| v.uniforms);
        let how = if raw { RAW } else { apps::ONE };
        Ok(([self.pixels_work(), self.whole_room(4.0)?], how))
    }
}

/// GT_MODE is in the manual.
pub struct Clock {
    now: u32,
    asked: u32,
    can: u32,
    mode: u32,
    control: u32,
    more: [u32; 3],
}
impl Clock {
    /// The most, the steady one, the least.
    fn speeds(&self) -> [u32; 3] {
        [0, 8, 16].map(|at| (self.can >> at & 255) * STEPS.each)
    }
}
impl core::fmt::Display for Clock {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let [most, steady, least] = self.speeds().map(|s| STEPS.mhz(s));
        write!(
            f,
            "clock: {} MHz, {} asked for; from {least} to {most} (steady {steady}); pixels are dealt out as {:#x}; {:x?}, control {:x}, {:x?}",
            STEPS.mhz(STEPS.runs_at(self.now)),
            STEPS.mhz(self.asked >> STEPS.asked),
            self.mode & 0xffff,
            [self.now, self.asked, self.can],
            self.control,
            self.more
        )
    }
}
