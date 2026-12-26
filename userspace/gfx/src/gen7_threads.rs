// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How many threads work for a program at once (docs/webgl-card-plan.md,
//! "التعريف 0.16.0"). Every test at the start is drawn with the few that any
//! card of this kind has, and so is all the desktop asks for. Last of all
//! the pictures of programs are drawn with many: if one of them is wrong,
//! does not end or takes longer, it stays at few.
use super::{
    apps::{Asked, RAW, Side, TEST_BYTES},
    three::{Match, room, vertex},
    *,
};
use alloc::vec::Vec;
use core::fmt::Arguments;

/// Only in a build that asks for it, until a real card has shown it.
pub(super) const MORE: bool = cfg!(test) || option_env!("SEFAR_GEN7_THREADS").is_some();

/// Volume 2 part 1: 3.2.1.2, 11.2.2 and 1.7.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crew {
    pub corners: u32,
    /// Always an even number.
    pub pixels: u32,
    /// So many corners are on the way at once, 128 bytes each: of a multiple
    /// of eight.
    pub places: u32,
}
impl Crew {
    /// The manual names two numbers for each and not which card has which:
    /// the smaller are right for both.
    pub const FEW: Self = Self {
        corners: 36,
        pixels: 40,
        places: 64,
    };
    /// An HD Graphics 4000 has the larger: 128 threads for corners, 172 for
    /// pixels, 704 places (Mesa, MIT licence: `intel_device_info_ivb_gt2` in
    /// src/intel/dev/intel_device_info.c, and 8086:0166 in crocus_pci_ids.h).
    /// But 172 are for a card that does not deal its pixels out in squares
    /// (GT_MODE); this one does, and then the manual allows 86, "to avoid
    /// potential deadlock".
    pub const MANY: Self = Self {
        corners: 128,
        pixels: 86,
        places: 704,
    };

    /// Where the places of all other stages, which have none, begin: after
    /// those of corners, which begin at 8 KiB. In 8 KiB.
    fn after(self) -> u32 {
        1 + (self.places * 128).div_ceil(8192)
    }
    /// What the four stages in front of the pixels are told of their places.
    pub(super) fn rooms(self) -> [u32; 4] {
        let none = self.after() << 25;
        [1 << 25 | 1 << 16 | self.places, none, none, 1 << 25]
    }
}
impl Default for Crew {
    fn default() -> Self {
        Self::FEW
    }
}
impl core::fmt::Display for Crew {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(
            f,
            "{} for pixels, {} for corners",
            self.pixels, self.corners
        )
    }
}

/// Wide enough that there is work for many, and no test takes longer than a
/// program's draw may.
pub(super) const WIDE: (u32, u32) = if cfg!(test) { (160, 120) } else { (1200, 560) };

impl Engine {
    /// Which it is from here on. `Ok(false)`: few, and all is well.
    pub(super) fn try_crew<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        self.apps.crew = Crew::MANY;
        let done = self.many_are_right(io, shared, open, say);
        let good = match done {
            Ok(true) => self.many_are_faster(io, shared[2], open, say),
            other => other,
        };
        if let Err(why) = good {
            say(format_args!("threads: FAILED, {why}"));
        }
        let many = good == Ok(true) && self.works();
        self.apps.crew = if many { Crew::MANY } else { Crew::FEW };
        say(format_args!("threads: {} from here on", self.apps.crew));
        if good != Ok(true) && self.works() && self.cubes(io, shared, open, say) != Ok(true) {
            return Err("not even few threads are right any more");
        }
        Ok(many)
    }

    /// The pictures of the tests before, which the CPU draws as well, and
    /// loops that never end.
    pub(super) fn many_are_right<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        let how = Asked {
            raw: self.apps.vertices.is_some_and(|v| v.uniforms),
            together: self.apps.together,
        };
        let sides = [
            (0, Side::Plain),
            (1, self.pixels_work()),
            (0, self.whole_room(1.1)?),
            (1, Side::Crossing),
        ];
        // Crossing sheets are several draws: alone they are no order of one.
        let sides = &sides[..if how.together { 4 } else { 3 }];
        for &(who, side) in sides {
            // One cube is one draw.
            let single = !matches!(side, Side::Room(..) | Side::Crossing);
            let how = match single {
                true if how.raw => RAW,
                true => apps::ONE,
                false => how,
            };
            let pair = [(who, side); 1];
            if !self.several(io, shared, open, say, &pair, how)? {
                return Ok(false);
            }
        }
        if self.apps.shared {
            (0..3).for_each(|who| self.dismiss(io, who));
            let bank = self.admit(io, 1, shared[1], TEST_BYTES[1])?;
            open(io, bank, 1);
            if !self.try_shared(io, bank, say)? {
                return Ok(false);
            }
        }
        // A job that does not end goes back to few by itself.
        let crew = self.apps.crew;
        for (tried, raw) in [
            (self.apps.uses.ways, false),
            (self.apps.vertices.is_some_and(|v| v.ways), true),
        ] {
            if tried {
                let good = self.for_ever(io, shared, open, say, raw)?;
                self.apps.crew = crew;
                if !good {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Large pictures with few and with many, one beside the other. The CPU
    /// would take seconds for them: few have been right all along.
    fn many_are_faster<D: Io>(
        &mut self,
        io: &mut D,
        shared: u64,
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        (0..3).for_each(|who| self.dismiss(io, who));
        let bank = self.admit(io, 2, shared, TEST_BYTES[2])?;
        open(io, bank, 2);
        let mut all = [0; 2];
        let (sides, how) = self.wide_ones()?;
        for side in sides {
            let (few, slow) = {
                self.apps.crew = Crew::FEW;
                self.wide(io, bank, side, how)?
            };
            let (many, fast) = {
                self.apps.crew = Crew::MANY;
                self.wide(io, bank, side, how)?
            };
            let m = Match::new(&many, &few, WIDE.0 as usize);
            say(format_args!(
                "threads: {side:?} of {}x{}: {} us with {}; {} us with {}: {} (worst {}, moved {}, wrong {})",
                WIDE.0,
                WIDE.1,
                slow,
                Crew::FEW,
                fast,
                Crew::MANY,
                if m.good() { "right" } else { "WRONG" },
                m.worst,
                m.moved,
                m.wrong
            ));
            if !m.good() {
                return Ok(false);
            }
            (all[0], all[1]) = (all[0] + slow, all[1] + fast);
        }
        if let Ok(clock) = self.clock(io) {
            say(format_args!("{clock}"));
        }
        // What two runs differ by anyway does not count.
        Ok(all[1] <= all[0] + all[0] / 10)
    }

    /// One picture as wide as a window's, and the microseconds the engine
    /// worked for it.
    pub(super) fn wide(
        &mut self,
        io: &mut impl Io,
        bank: usize,
        side: Side,
        how: Asked,
    ) -> Done<(Vec<u32>, u64)> {
        let words = TEST_BYTES[2] as usize / 4;
        let crew = self.apps.crew;
        // The second one counts: the first may find the card asleep.
        let first = self.by_the_card(io, 2, bank, words, WIDE, side, how)?;
        let spent = |e: &Self| e.spent[3].start + e.spent[3].work;
        let before = spent(self);
        let again = self.by_the_card(io, 2, bank, words, WIDE, side, how)?;
        let us = spent(self).wrapping_sub(before);
        if self.apps.crew != crew {
            return Err("a job did not end");
        }
        match Match::new(&again.0, &first.0, WIDE.0 as usize).good() {
            true => Ok((again.0, us)),
            false => Err("the same picture twice is not the same"),
        }
    }

    /// The most a cube's pixels can ask for that this card has right.
    pub(super) fn pixels_work(&self) -> Side {
        match self.apps.uses.uniforms {
            true => Side::Dream(1.1),
            false => Side::Plain,
        }
    }
    pub(super) fn whole_room(&self, time: f32) -> Done<Side> {
        let parts: room::Parts = apps::parts_with(self.apps.uses, self.apps.more)?;
        let some = self.apps.looks && (parts.floor || parts.sky || parts.glass);
        let some = some && (!vertex::VERTICES || self.apps.vertices.is_some());
        Ok(match some {
            true => Side::Room(parts, time),
            false => Side::Plain,
        })
    }
}
