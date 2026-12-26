// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the driver did about a job that failed, in the system's audit log on
//! the disk (docs/gpu-3d-plan.md, "تجمّد"). Written once the card is right
//! again: no more is done than has to be while an engine hangs. The screen
//! has it before (`gen7_notes.rs`).
#[cfg(test)]
extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    fmt::Arguments,
};

/// Lines of one driver's life. A card that fails again and again must not
/// fill the disk.
const MOST: u32 = 200;
/// And of one failure: each takes the disk about a millisecond, and the
/// kernel ends a driver that keeps the desktop waiting for 500.
const EACH: usize = 24;

pub struct Trace {
    write: fn(&str),
    left: Cell<u32>,
    began: Cell<u64>,
    /// Of the present failure, not written yet.
    kept: RefCell<Vec<String>>,
    /// Jobs since the last failure, once there was one.
    since: Cell<Option<u32>>,
}

impl Trace {
    pub fn new(write: fn(&str)) -> Self {
        Self {
            write,
            left: Cell::new(MOST),
            began: Cell::new(0),
            kept: RefCell::default(),
            since: Cell::new(None),
        }
    }

    fn line(&self, what: &str) {
        if let Some(left) = self.left.get().checked_sub(1) {
            self.left.set(left);
            (self.write)(&format!("intel-gen7: {what}"));
        }
    }

    /// Not a word more, and nothing of what was not written yet: an engine
    /// hangs and will go on so, and the disk may be what stops the computer.
    pub fn hush(&self) {
        self.left.set(0);
        self.since.set(None);
        self.kept.take();
    }

    /// A step after a failure, at `now` (microseconds).
    pub fn tell(&self, what: Arguments, now: u64) {
        if self.left.get() == 0 {
            return;
        }
        let mut kept = self.kept.borrow_mut();
        if kept.is_empty() {
            self.began.set(now);
        }
        self.since.set(Some(0));
        if kept.len() < EACH {
            let ms = now.wrapping_sub(self.began.get()) / 1000;
            kept.push(format!("+{ms} ms: {what}"));
        }
    }

    fn put_down(&self) -> bool {
        let kept = self.kept.take();
        kept.iter().for_each(|l| self.line(l));
        !kept.is_empty()
    }

    /// Around every job.
    pub fn before(&self) {
        self.put_down();
        if self.since.get() == Some(0) {
            self.line("the next job begins");
        }
    }
    pub fn after(&self) {
        // One that failed is not counted.
        if !self.put_down()
            && let Some(n) = self.since.get()
        {
            let n = n.saturating_add(1);
            self.since.set(Some(n));
            if n.is_power_of_two() {
                self.line(&format!("{n} jobs went well since"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    fn said() -> Vec<String> {
        core::mem::take(&mut *SAID.lock().unwrap())
    }

    /// One test: they share what was said.
    #[test]
    fn the_trace_says_little_and_not_too_early() {
        let t = Trace::new(|l| SAID.lock().unwrap().push(l.into()));
        let good = |n: u32| {
            (0..n).for_each(|_| {
                t.before();
                t.after();
            })
        };
        good(1000);
        assert!(said().is_empty());
        t.before();
        t.tell(format_args!("a"), 5);
        t.tell(format_args!("b"), 70_005);
        assert!(said().is_empty(), "not while an engine hangs");
        t.after();
        assert_eq!(said(), ["intel-gen7: +0 ms: a", "intel-gen7: +70 ms: b"]);
        // One more after the job, as the answer to a program.
        t.tell(format_args!("c"), 80_000);
        good(5);
        let after = ["ms: c", "the next job begins", "1 jobs", "2 jobs", "4 jobs"];
        let is = said();
        assert_eq!(is.len(), after.len());
        assert!(is.iter().zip(after).all(|(l, a)| l.contains(a)), "{is:?}");
        for _ in 0..100 {
            (0..100).for_each(|n| t.tell(format_args!("{n}"), 0));
            t.after();
        }
        assert!(said().len() < MOST as usize);
        good(9);
        assert!(said().is_empty());
        let t = Trace::new(|l| SAID.lock().unwrap().push(l.into()));
        t.tell(format_args!("a"), 5);
        t.hush();
        t.tell(format_args!("b"), 6);
        t.after();
        t.before();
        t.after();
        assert!(said().is_empty());
    }
}
