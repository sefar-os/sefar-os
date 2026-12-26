// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How long the desktop's pictures take, what of them, and in which
//! movement (docs/gpu-3d-plan.md, C5-1). Only when `/disk/draw-timing` is
//! there as the desktop starts. The tables go to `REPORT` two seconds after
//! the last movement, never during one. No names of files and no text in
//! them, only the ids of programs.
#[cfg(not(test))]
use crate::wayland::answers::{Answers, FRAME_US, Times};
use alloc::{format, string::String};
#[cfg(test)]
use answers::{Answers, FRAME_US, Times};
#[cfg(not(test))]
use gui::timing::{NAMES, PARTS};
#[cfg(test)]
use tests::{NAMES, PARTS};

pub const REPORT: &str = "/disk/draw-timing.txt";
/// Pictures further apart are not of one movement.
const APART_US: u64 = 500_000;
const REST_US: u64 = 2_000_000;
const SCROLL_US: u64 = 300_000;

#[derive(Clone, Copy, PartialEq)]
pub enum Doing {
    Moving,
    Resizing,
    Scrolling,
    Other,
}
const DOING: [&str; 4] = ["moving a window", "resizing", "scrolling", "other"];

#[derive(Clone, Copy, Default)]
struct Table {
    pictures: Times,
    /// From the end of one to the start of the next.
    between: Times,
    ticks: [u64; PARTS],
    pixels: u64,
    events: u64,
}

pub struct Timing {
    tables: [Table; 4],
    /// The processor's clock and the milliseconds since the start when this
    /// began. (The time of day jumps when it is set.)
    from: (u64, u64),
    /// What the last picture was of, and when it was done.
    last: (Doing, u64),
    wheel: Option<u64>,
    events: u64,
    /// When something was last done that is not in the report yet.
    news: Option<u64>,
}

impl Timing {
    pub fn new(ticks: u64, now: u64) -> Self {
        Self {
            tables: [Table::default(); 4],
            from: (ticks, now),
            last: (Doing::Other, 0),
            wheel: None,
            events: 0,
            news: None,
        }
    }

    /// Something came from the mouse or the keyboard.
    pub fn events(&mut self, n: usize) {
        self.events += n as u64;
    }
    pub fn wheel(&mut self, now: u64) {
        self.wheel = Some(now);
    }

    /// A picture from `start` to `now`, of `pixels`. `held`: the window
    /// that is moved or resized.
    pub fn picture(
        &mut self,
        held: Option<Doing>,
        (start, now): (u64, u64),
        ticks: &[u64; PARTS],
        pixels: u64,
    ) {
        let scrolls = self
            .wheel
            .is_some_and(|w| start.saturating_sub(w) < SCROLL_US);
        let doing = held.unwrap_or(if scrolls {
            Doing::Scrolling
        } else {
            Doing::Other
        });
        let t = &mut self.tables[doing as usize];
        t.pictures.add(now.saturating_sub(start));
        let between = start.saturating_sub(self.last.1);
        if self.last.0 == doing && between < APART_US {
            t.between.add(between);
        }
        t.ticks.iter_mut().zip(ticks).for_each(|(sum, n)| *sum += n);
        t.pixels += pixels;
        t.events += core::mem::take(&mut self.events);
        self.last = (doing, now);
        if doing != Doing::Other {
            self.news = Some(now);
        }
    }

    /// Whether it is time to write the report.
    pub fn due(&mut self, now: u64) -> bool {
        let due = self.news.is_some_and(|n| now.saturating_sub(n) >= REST_US);
        if due {
            self.news = None;
        }
        due
    }

    /// `screen`: how many pixels it has.
    pub fn report(&self, head: &str, screen: u64, clocks: (u64, u64), answers: &Answers) -> String {
        let ticks = clocks.0.wrapping_sub(self.from.0);
        let us = clocks.1.saturating_sub(self.from.1).max(1) * 1000;
        // Of the processor's clock, in a microsecond, times 1024.
        let pace = (u128::from(ticks) * 1024 / u128::from(us)).max(1);
        let mut s = format!("draw timing 1: {head}\n");
        s += "times in microseconds; \"driver\": the display driver was asked and waited for\n";
        for (name, t) in DOING.iter().zip(&self.tables) {
            let n = t.pictures.count;
            if n == 0 {
                s += &format!("\n{name}: nothing\n");
                continue;
            }
            s += &format!(
                "\n{name}: pictures {}, over {FRAME_US} us: {}\n",
                t.pictures, t.pictures.late
            );
            let area = t.pixels * 100 / n / screen.max(1);
            let (whole, tenth) = (t.events / n, t.events * 10 / n % 10);
            s += &format!(
                "  drawn again: {area}% of the screen; between pictures: {}; events for each: {whole}.{tenth}\n",
                t.between
            );
            let each: [u64; PARTS] = t
                .ticks
                .map(|v| (u128::from(v) * 1024 / pace / u128::from(n)) as u64);
            for (name, us) in NAMES.iter().zip(each) {
                if us > 0 {
                    s += &format!("  {name:18}{us:7}\n");
                }
            }
            s += &format!("  {:18}{:7}\n", "all of these", each.iter().sum::<u64>());
        }
        s += "\nprograms: from what was done to their next picture, and taking it over\n";
        s + &answers.lines()
    }
}

#[cfg(test)]
extern crate alloc;
#[cfg(test)]
#[path = "wayland/answers.rs"]
mod answers;
#[cfg(test)]
mod tests {
    use super::*;
    pub const PARTS: usize = 3;
    pub const NAMES: [&str; PARTS] = ["rest", "text", "glass"];

    #[test]
    fn each_movement_has_its_table() {
        // Three ticks in a microsecond.
        let mut t = Timing::new(500, 1_000);
        let mut at = 2_000_000;
        for n in 0..10 {
            t.events(3);
            let took = if n == 0 { 30_000 } else { 10_000 };
            let ticks = [took * 3 / 2, took * 3 / 2, 0];
            t.picture(Some(Doing::Moving), (at, at + took), &ticks, 500);
            at += took + 5_000;
        }
        assert!(!t.due(at));
        // The clock in the bar does not put the report off, nor ask for one.
        at += 1_000_000;
        t.picture(None, (at, at + 100), &[300, 0, 0], 10);
        assert!(!t.due(at + 100));
        at += 1_000_000;
        assert!(t.due(at) && !t.due(at + 9_000_000));
        t.wheel(at);
        t.picture(None, (at + 100, at + 1100), &[0, 3000, 0], 1000);
        t.picture(None, (at + 400_000, at + 400_300), &[900, 0, 0], 1000);
        let clocks = (500 + 9_000_000 * 3, 1_000 + 9_000);
        let s = t.report("1366x768", 1000, clocks, &Answers::default());
        for part in [
            "moving a window: pictures 10, mean 12000 us, longest 30000 us, over 16667 us: 1\n",
            "drawn again: 50% of the screen; between pictures: 9, mean 5000 us, longest 5000 us; events for each: 3.0\n",
            "rest                 6000\n  text                 6000\n  all of these        12000\n",
            "resizing: nothing",
            "scrolling: pictures 1, mean 1000 us",
            "other: pictures 2, mean 200 us",
        ] {
            assert!(s.contains(part), "{part}\n---\n{s}");
        }
        assert!(!s.contains("glass"));
    }
}
