// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How long jobs took, and the steps after one that failed: what the
//! drivers of all cards say about them.
use super::Io;

/// What is about to be done after a failure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Turn the engine off.
    Off = 1,
    /// Restart it.
    Restart,
    /// It has: turn it off.
    Restarted,
    /// Try it.
    Test,
    /// It works, or is left alone: look at what faults there were.
    Look,
    /// Nothing: this is over.
    Over,
    /// Nothing, and the engine still hangs (`Io::hands_off`).
    Left,
}

/// Where the time of jobs went, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stages {
    pub jobs: u64,
    /// Writing back the CPU's caches, before and after.
    pub flush: u64,
    /// Waking the engines up, and seeing them go to sleep.
    pub wake: u64,
    pub start: u64,
    /// The engine itself.
    pub work: u64,
    pub stop: u64,
    /// How often the render engine did not say it was awake.
    pub drowsy: u64,
}
impl Stages {
    pub fn add(&mut self, n: Self) {
        self.jobs += n.jobs;
        self.flush += n.flush;
        self.wake += n.wake;
        self.start += n.start;
        self.work += n.work;
        self.stop += n.stop;
        self.drowsy += n.drowsy;
    }
}
pub fn lap(io: &impl Io, at: &mut u64, sum: &mut u64) {
    let now = io.now();
    *sum += now.wrapping_sub(*at);
    *at = now;
}
impl core::fmt::Display for Stages {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let [flush, wake, start, work, stop] =
            [self.flush, self.wake, self.start, self.work, self.stop]
                .map(|us| us.checked_div(self.jobs).unwrap_or(0));
        write!(
            f,
            "{} jobs, us each: caches {flush}, waking {wake}, starting {start}, \
             the engine {work}, stopping {stop}",
            self.jobs
        )?;
        match self.drowsy {
            0 => Ok(()),
            n => write!(f, "; not seen awake {n} times"),
        }
    }
}
