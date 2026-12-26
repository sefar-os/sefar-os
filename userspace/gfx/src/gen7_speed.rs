// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Tried once when the driver starts, on memory nobody else sees, and
//! written to the log: what the parts of a copy cost on this card, whether
//! it sees the CPU's caches, and whether an engine that got stuck comes
//! back. Nothing depends on the numbers; an engine that does not come back
//! is not used.
use super::*;
use core::fmt::Arguments;

/// The two banks for this: as large as a big window, less in the model.
const W: u32 = if cfg!(test) { 64 } else { 1024 };
const H: u32 = if cfg!(test) { 32 } else { 512 };
const WORDS: usize = (W * H) as usize;
pub const BYTES: u64 = WORDS as u64 * 4;
const ALL: Rect = Rect {
    x: 0,
    y: 0,
    w: W,
    h: H,
};
/// Enough for the card to notice that it has work and speed up, if it does.
const COPIES: u32 = 32;
const ROUNDS: u32 = 8;
pub(super) const LIMIT_US: u64 = 20_000;

/// Every word of every round is another one.
fn dot(round: u32, n: usize) -> u32 {
    (n as u32).wrapping_mul(0x0100_0193) ^ round.wrapping_mul(0x9e37_79b9)
}

impl Engine {
    /// Banks 0 and 1 lead to `BYTES` each that are only for this.
    pub fn measure<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) -> Done {
        let size = Surface::new(0, W, H, W * 4).ok_or("bad size")?;
        self.spent = Default::default();
        let mut each = [0; COPIES as usize];
        for (n, us) in each.iter_mut().enumerate() {
            (0..WORDS).for_each(|w| io.poke(1, w, dot(n as u32, w)));
            self.compose(io, size, ALL, 0, 0)?;
            *us = self.now.work;
        }
        let large = core::mem::take(&mut self.spent[1]);
        say(format_args!("speed: copies of {W}x{H}: {large}"));
        say(format_args!(
            "speed: the engine's first copy {} us, the last {} us",
            each[0],
            each[each.len() - 1]
        ));
        for _ in 0..COPIES {
            self.compose(io, size, Rect { w: 1, h: 1, ..ALL }, 0, 0)?;
        }
        let small = core::mem::take(&mut self.spent[1]);
        say(format_args!("speed: copies of one pixel: {small}"));
        if self.draws.is_ok() {
            for _ in 0..COPIES {
                self.blend(io, size, ALL, 0x0180_8080)?;
            }
            let tints = core::mem::take(&mut self.spent[2]);
            say(format_args!("speed: tints of {W}x{H}: {tints}"));
        }
        // One side at a time: both at once is not supported.
        for (shared, what) in [(1, "reads"), (0, "writes")] {
            self.share(io, shared, true);
            let done = self.through_caches(io, size, shared);
            (0..2).for_each(|b| io.flush(b, size.pitch, ALL));
            self.share(io, shared, false);
            let (old, us) = done?;
            say(format_args!(
                "caches: {what} through the shared cache: the engine {us} us each, \
                 {old} of {} words old without writing back",
                WORDS as u32 * ROUNDS
            ));
        }
        if self.draws.is_ok() {
            // Nothing in the manuals we have says that the render engine may
            // do this: only the log hears of it.
            self.share(io, 0, true);
            let done = self.tints_through_cache(io, size);
            io.flush(0, size.pitch, ALL);
            self.share(io, 0, false);
            let (old, us) = done?;
            say(format_args!(
                "caches: tints through the shared cache: the engine {us} us each, \
                 {old} of {} words wrong without writing back",
                WORDS as u32 * ROUNDS
            ));
        }
        self.spent = Default::default();
        Ok(())
    }

    /// Tints of what only the CPU's caches have: how many words came out
    /// wrong, and the engine's time.
    fn tints_through_cache(&mut self, io: &mut impl Io, size: Surface) -> Done<(u32, u64)> {
        const HALF: u32 = 0x8030_60c0;
        let scene = self.surface(0, size)?;
        let (mut wrong, mut us) = (0, 0);
        for round in 0..ROUNDS {
            (0..WORDS).for_each(|w| io.poke(0, w, dot(round, w)));
            self.job(io, DRAW, |e, io| e.send_draw(io, Some((scene, ALL)), HALF))?;
            us += self.now.work;
            let near = |v: u32, w: usize| {
                [0, 8, 16].into_iter().all(|s| {
                    let at = |c: u32| c >> s & 255;
                    let want = (at(HALF) * 128 + at(dot(round, w)) * 127) / 255;
                    at(v).abs_diff(want) <= 1
                })
            };
            wrong += (0..WORDS).filter(|&w| !near(io.peek(0, w), w)).count() as u32;
        }
        Ok((wrong, us / u64::from(ROUNDS)))
    }

    /// Copies with bank `shared` in the shared cache and nothing of it
    /// written back: how many words were old, and the engine's time.
    fn through_caches(
        &mut self,
        io: &mut impl Io,
        size: Surface,
        shared: usize,
    ) -> Done<(u32, u64)> {
        let (scene, layer) = (self.surface(0, size)?, self.surface(1, size)?);
        let (mut old, mut us) = (0, 0);
        for round in 0..ROUNDS {
            let round = round + COPIES;
            (0..WORDS).for_each(|w| io.poke(1, w, dot(round, w)));
            // The CPU has what was there in its caches.
            let _ = (0..WORDS).fold(0, |sum: u32, w| sum.wrapping_add(io.peek(0, w)));
            self.job(io, COPY, |e, io| {
                e.flush(io, 1 - shared, size.pitch, ALL);
                e.send_copy(io, scene, layer, ALL, 0, 0)?;
                if shared == 1 {
                    e.flush(io, 0, size.pitch, ALL);
                }
                Ok(())
            })?;
            us += self.now.work;
            old += (0..WORDS)
                .filter(|&w| io.peek(0, w) != dot(round, w))
                .count() as u32;
        }
        Ok((old, us / u64::from(ROUNDS)))
    }

    /// Whether the entries of bank `n` lead through the shared cache.
    fn share(&mut self, io: &mut impl Io, n: usize, on: bool) {
        for p in 0..self.banks[n] {
            let r = GTT + (bank(n) / PAGE + p) * 4;
            let v = io.reg(r) & !SHARED;
            io.write(r, if on { v | SHARED } else { v });
        }
        publish_table(io);
    }

    /// Give each engine something that never ends and see it come back.
    /// Last of all tests: `works` says whether the card may still be used.
    pub fn try_endless<D: Io>(&mut self, io: &mut D, say: &mut dyn FnMut(Arguments)) {
        let mut one = |e: &mut Self, io: &mut D, what: &str, ring: Ring, send: Send<D>| {
            if e.failed {
                return;
            }
            let start = io.now();
            let done = e.job(io, ring, |e, io| send(e, io, ring));
            let us = io.now().wrapping_sub(start);
            match done {
                Ok(()) => say(format_args!(
                    "endless: {what} ended by itself after {us} us"
                )),
                Err(why) if e.failed => {
                    say(format_args!(
                        "endless: {what} is NOT gone after {us} us: {why}"
                    ));
                }
                Err(why) => say(format_args!(
                    "endless: {what} was stopped ({why}), right again after {us} us, {} restarted",
                    if e.every { "all engines" } else { "one engine" }
                )),
            }
        };
        let slow = |ring: Ring| Ring {
            limit_us: LIMIT_US,
            ..ring
        };
        one(self, io, "a list of copies", slow(COPY), Self::endless_copy);
        if self.draws.is_ok() {
            one(self, io, "a program", slow(DRAW), Self::endless_draw);
        }
        if !self.failed {
            self.restarts = 0;
        }
    }

    /// Commands that go on with themselves (MI_BATCH_BUFFER_START).
    pub(super) fn endless_copy<D: Io>(&mut self, io: &mut D, ring: Ring) -> Done {
        let again = [0x1880_0000, own(STATE)];
        for (n, v) in again.into_iter().enumerate() {
            io.store(STATE, n, v);
        }
        io.publish(STATE, 1024);
        let serial = self.next()?;
        let words = self.put_copies(io, &again);
        ring.run(io, words, serial, &mut self.now)
    }

    /// The test triangle, its program one jump to itself: "an index of -2
    /// is an infinite loop on the jmpi instruction" (volume 4 part 3, 6.34).
    pub(super) fn endless_draw<D: Io>(&mut self, io: &mut D, ring: Ring) -> Done {
        if !wait(io, WAKE_MODE, 32, 32) {
            return Err("the render engine cannot be kept awake");
        }
        let serial = self.next()?;
        put_state(io, None, RED);
        for (n, v) in JUMP_TO_ITSELF.into_iter().enumerate() {
            io.store(STATE, PROGRAM / 4 + n, v);
        }
        io.publish(STATE, 1024);
        let words = put_commands(io, None, None, serial);
        ring.run(io, words, serial, &mut self.now)
    }
}

type Send<D> = fn(&mut Engine, &mut D, Ring) -> Done;

/// jmpi (1) ip ip -2:D {NoMask}
pub(super) const JUMP_TO_ITSELF: [u32; 4] = [0x0000_0220, 0x3400_1c84, 0x0000_1400, 0xffff_fffe];
