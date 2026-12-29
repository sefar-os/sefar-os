// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the driver writes to the audit log on the disk, and when. A computer
//! that stops during a test must leave there what was tried last; a slow
//! disk must not hold up the desktop, which waits 15 seconds for an answer
//! at most (kernel/src/gfx.rs).
//!
//! So a larger step is always written before it begins (`mark`). The many
//! lines between two of them (`step`) are written one by one as long as that
//! has not taken too long since the last larger step; then they wait for the
//! next one, and go several to a line. What was said about a failure is never
//! left out for them.
use alloc::{format, string::String, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    fmt::Arguments,
};

/// Where the lines go.
pub trait Paper {
    /// The console, which costs nothing.
    fn show(&self, line: &str);
    /// The disk. How long it took, in microseconds.
    fn put(&self, line: &str) -> u64;
}

/// Lines at the start, and in the rest of this driver's life. A card that
/// fails again and again must not fill the disk.
const MOST_AT_START: u32 = 400;
const MOST_LATER: u32 = 120;
/// Of these, so many are for the larger steps alone.
const FOR_LARGER: u32 = 60;
/// So long the steps between two larger ones may wait for the disk.
const MOST_WAIT_US: u64 = 2_000_000;
/// And all of them together.
const MOST_WAIT_IN_ALL_US: u64 = 5_000_000;
/// So many wait at most; then the oldest go. Of steps on a slow disk only
/// the last ones, which fit in one line with the larger step after them.
const MOST_KEPT: usize = 40;
const MOST_STEPS: usize = 3;
/// The kernel cuts a line after 400 letters.
const MOST_LETTERS: usize = 380;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Step,
    /// Where an engine stopped, for one.
    Detail,
}

pub struct Journal<P> {
    paper: P,
    /// What the disk does not have yet.
    kept: RefCell<Vec<(Kind, String)>>,
    left: Cell<u32>,
    /// Waited for the disk since the last larger step.
    stage: Cell<u64>,
    /// The steps, in all.
    steps: Cell<u64>,
    /// Everything, in all.
    pub waited: Cell<u64>,
}

impl<P: Paper> Journal<P> {
    pub fn new(paper: P) -> Self {
        Self {
            paper,
            kept: RefCell::default(),
            left: Cell::new(MOST_AT_START),
            stage: Cell::new(0),
            steps: Cell::new(0),
            waited: Cell::new(0),
        }
    }
    /// The tests are over.
    pub fn later(&self) {
        self.left.set(MOST_LATER);
    }
    /// Something the disk gets later: an engine may be at work.
    pub fn say(&self, what: Arguments) {
        self.keep(Kind::Detail, what);
    }
    fn keep(&self, kind: Kind, what: Arguments) {
        let line = format!("{what}");
        self.paper.show(&line);
        let mut kept = self.kept.borrow_mut();
        kept.push((kind, line));
        let steps = kept.iter().filter(|k| k.0 == Kind::Step).count();
        // The oldest go, steps before anything else.
        if let Some(n) = kept.iter().position(|k| k.0 == Kind::Step)
            && steps > MOST_STEPS
        {
            kept.remove(n);
        } else if kept.len() > MOST_KEPT {
            kept.remove(0);
        }
    }
    /// One of many lines, while nothing runs.
    pub fn step(&self, what: Arguments) {
        let quick = self.stage.get() < MOST_WAIT_US
            && self.steps.get() < MOST_WAIT_IN_ALL_US
            && self.left.get() > FOR_LARGER;
        self.keep(Kind::Step, what);
        if quick || self.kept.borrow().iter().any(|k| k.0 == Kind::Detail) {
            let us = self.put_down();
            self.stage.set(self.stage.get() + us);
            self.steps.set(self.steps.get() + us);
        }
    }
    /// A larger step, while nothing runs: the disk has it before it begins.
    pub fn mark(&self, what: Arguments) {
        self.keep(Kind::Detail, what);
        self.put_down();
        self.stage.set(0);
    }
    /// How long it took.
    fn put_down(&self) -> u64 {
        let mut all = self.kept.take().into_iter().map(|k| k.1).peekable();
        let mut took = 0;
        while let Some(mut line) = all.next() {
            while let Some(more) =
                all.next_if(|more| line.chars().count() + more.chars().count() < MOST_LETTERS)
            {
                line = format!("{line} | {more}");
            }
            let Some(left) = self.left.get().checked_sub(1) else {
                break;
            };
            self.left.set(left);
            took += self.paper.put(&line);
        }
        self.waited.set(self.waited.get() + took);
        took
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disk that takes so long for each line.
    #[derive(Default)]
    struct Disk {
        us: u64,
        lines: RefCell<Vec<String>>,
        shown: Cell<usize>,
    }
    impl Paper for Disk {
        fn show(&self, _: &str) {
            self.shown.set(self.shown.get() + 1);
        }
        fn put(&self, line: &str) -> u64 {
            assert!(line.chars().count() <= 400, "the kernel cuts it");
            self.lines.borrow_mut().push(line.into());
            self.us
        }
    }
    fn journal(us: u64) -> Journal<Disk> {
        Journal::new(Disk {
            us,
            ..Disk::default()
        })
    }
    fn on_disk(j: &Journal<Disk>, what: &str) -> bool {
        j.paper.lines.borrow().iter().any(|l| l.contains(what))
    }
    /// As long as the ones there are.
    fn picture(j: &Journal<Disk>, stage: usize, n: usize) {
        j.step(format_args!(
            "stage {stage} picture {n}.: right (worst 1, moved 0, wrong 0 None), card 90 us, CPU 3 us"
        ));
    }

    #[test]
    fn each_line_is_on_a_quick_disk_at_once() {
        let j = journal(5_000);
        for stage in 0..3 {
            j.mark(format_args!("stage {stage} starts now"));
            for n in 0..60 {
                picture(&j, stage, n);
                assert!(on_disk(&j, &format!("stage {stage} picture {n}.")));
            }
        }
        assert_eq!(j.paper.lines.borrow().len(), 3 * 61);
        assert_eq!(j.paper.shown.get(), 3 * 61);
    }

    /// As many as there are at a start, and as many pictures between them.
    #[test]
    fn a_slow_disk_has_every_larger_step_before_it_begins() {
        for ms in [20, 60, 150, 300] {
            let j = journal(ms * 1000);
            for stage in 0..25 {
                j.mark(format_args!("stage {stage} starts now"));
                assert!(on_disk(&j, &format!("stage {stage} starts now")), "{ms}");
                for n in 0..9 {
                    picture(&j, stage, n);
                    let there = on_disk(&j, &format!("stage {stage} picture {n}."));
                    let late = (stage * 9 + n) as u64 >= 5000 / ms || n as u64 >= 2000 / ms;
                    assert!(there || late, "{ms}: {n}");
                }
            }
            j.mark(format_args!("the end"));
            assert!(on_disk(&j, "the end") && on_disk(&j, "stage 24 picture 8."));
            // All of them in less than the kernel waits for an answer.
            assert!(j.waited.get() < 14_000_000, "{ms}: {}", j.waited.get());
        }
    }

    #[test]
    fn one_stage_does_not_take_the_time_of_the_next() {
        let j = journal(100_000);
        for stage in 0..2 {
            j.mark(format_args!("stage {stage} starts now"));
            (0..60).for_each(|n| picture(&j, stage, n));
            assert!(on_disk(&j, &format!("stage {stage} picture 19.")));
            assert!(!on_disk(&j, &format!("stage {stage} picture 21.")));
        }
    }

    /// What is known about an engine that stopped.
    #[test]
    fn details_are_never_left_out_for_steps() {
        let j = journal(400_000);
        (0..60).for_each(|n| picture(&j, 0, n));
        assert!(!on_disk(&j, "picture 59."));
        (0..20).for_each(|n| j.say(format_args!("word {n} of the engine that stopped.")));
        picture(&j, 0, 60);
        // At once: the next step may be the last.
        assert!((0..20).all(|n| on_disk(&j, &format!("word {n} of"))));
        assert!(on_disk(&j, "picture 60."));
    }

    #[test]
    fn many_small_steps_leave_room_for_the_larger_ones() {
        let j = journal(1);
        (0..1000).for_each(|n| picture(&j, 0, n));
        for stage in 1..15 {
            j.mark(format_args!("stage {stage} starts now"));
            assert!(on_disk(&j, &format!("stage {stage} starts now")), "{stage}");
            (0..60).for_each(|n| picture(&j, stage, n));
        }
    }

    /// An engine at work: nothing is written meanwhile.
    #[test]
    fn the_last_of_many_that_wait_are_written() {
        let j = journal(1);
        (0..100).for_each(|n| j.say(format_args!("word {n}.")));
        assert!(j.paper.lines.borrow().is_empty());
        j.mark(format_args!("it stopped"));
        assert!(on_disk(&j, "word 99.") && on_disk(&j, "it stopped"));
    }

    #[test]
    fn a_card_that_fails_for_ever_does_not_fill_the_disk() {
        let j = journal(1);
        (0..1000).for_each(|n| j.mark(format_args!("{n}")));
        assert_eq!(j.paper.lines.borrow().len(), 400);
        j.later();
        (0..1000).for_each(|n| j.mark(format_args!("{n}")));
        assert_eq!(j.paper.lines.borrow().len(), 520);
    }
}
