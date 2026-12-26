// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Programs that draw with the card. Each has one piece of memory shared
//! with the display driver: it writes what it wants there and finds the
//! picture there. The kernel passes on a number and waits; what is in the
//! memory is between the program and the driver, who trusts none of it.
//!
//! [`Table`] is the kernel's book of them, without the kernel's own types.

/// A program: (bytes, where to write the address), (words of the order),
/// nothing.
pub const OPEN: u64 = 16;
pub const RUN: u64 = 17;
pub const CLOSE: u64 = 18;
/// The driver: takes orders of programs (1) or not (0); wants the memory of
/// a program (its number, where to write its address, the card's, bytes);
/// says how many microseconds the card's engines have worked so far.
pub const SERVE: u64 = 19;
pub const TAKE: u64 = 20;
pub const BUSY: u64 = 21;
/// The driver, in the middle of a job: where the pointer has moved to, as
/// 1 << 32 | y << 16 | x, or 0. It does not wait.
pub const POINTER: u64 = 22;

/// What the driver is told (`GFX_NEXT`): an order (program, words), and
/// that a program is gone (program, 0). Once the second is answered the
/// kernel takes the memory from the card.
pub const JOB: u64 = 0x302;
pub const GONE: u64 = 0x303;

/// The driver's answers to JOB: done, not this one, never again.
pub const DONE: u64 = 0;
pub const REFUSED: u64 = 1;
pub const STOPPED: u64 = 2;

/// The browser keeps all pictures of its pages there (step D-4).
pub const MOST_BYTES: u64 = 128 << 20;
/// All programs together.
pub const ALL_BYTES: u64 = 192 << 20;
pub const MOST_PROGRAMS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    None,
    Waiting { words: u64, since: u64 },
    Taken { order: u64, since: u64 },
    Answer(u64),
}

struct Program<P> {
    id: u64,
    pid: u64,
    pages: P,
    /// The driver asked for the memory; where its card sees it (0: no card).
    known: Option<u64>,
    job: Job,
    /// The driver takes nothing more of it.
    over: bool,
    /// The program is gone, and the order that told the driver.
    left: bool,
    goodbye: u64,
}

/// What became of an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Wait,
    Answer(u64),
    Over,
    /// Nobody took it for too long: withdrawn.
    Withdrawn,
    /// This driver took it and does not answer.
    Silent(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// No driver that takes orders, or the program has nothing open.
    Device,
    Busy,
}

pub struct Table<P> {
    driver: u64,
    serves: bool,
    next: u64,
    all: [Option<Program<P>>; MOST_PROGRAMS],
}

impl<P: Clone> Table<P> {
    pub const fn new() -> Self {
        Self {
            driver: 0,
            serves: false,
            next: 1,
            all: [const { None }; MOST_PROGRAMS],
        }
    }

    fn of(&mut self, pid: u64) -> Option<&mut Program<P>> {
        self.all
            .iter_mut()
            .flatten()
            .find(|a| a.pid == pid && !a.left)
    }
    fn number(&mut self, driver: u64, id: u64) -> Option<&mut Program<P>> {
        let mine = self.driver == driver;
        self.all.iter_mut().flatten().find(|a| a.id == id && mine)
    }

    /// The driver `pid` takes orders from now on, or none any more. Then
    /// it still hears of every program it knows when that one ends.
    pub fn serve(&mut self, pid: u64, on: bool) {
        (self.driver, self.serves) = (pid, on);
        if !on {
            self.all.iter_mut().flatten().for_each(|a| a.over = true);
        }
    }

    /// Can a program open now? Before its memory is made.
    pub fn room(&self, pid: u64) -> Result<(), No> {
        if !self.serves || pid == self.driver {
            return Err(No::Device);
        }
        let mut all = self.all.iter();
        let twice = all.clone().flatten().any(|a| a.pid == pid && !a.left);
        if twice || !all.any(Option::is_none) {
            return Err(No::Busy);
        }
        Ok(())
    }

    pub fn open(&mut self, pid: u64, pages: P) -> Result<(), No> {
        self.room(pid)?;
        let slot = self.all.iter_mut().find(|a| a.is_none()).ok_or(No::Busy)?;
        *slot = Some(Program {
            id: self.next,
            pid,
            pages,
            known: None,
            job: Job::None,
            over: false,
            left: false,
            goodbye: 0,
        });
        self.next += 1;
        Ok(())
    }

    /// The program closes or ends. What the driver never saw goes at once
    /// (returned, to be dropped outside the lock); the rest once it says so.
    pub fn leave(&mut self, pid: u64) -> Option<P> {
        let a = self.of(pid)?;
        a.left = true;
        if a.known.is_some() || matches!(a.job, Job::Taken { .. }) {
            return None;
        }
        let id = a.id;
        self.remove(id).map(|a| a.0)
    }
    fn remove(&mut self, id: u64) -> Option<(P, Option<u64>)> {
        let here = |a: &&mut Option<Program<P>>| a.as_ref().is_some_and(|a| a.id == id);
        let a = self.all.iter_mut().find(here)?.take()?;
        Some((a.pages, a.known))
    }

    /// The driver is gone and its card holds nothing any more.
    pub fn driver_gone(&mut self, pid: u64) -> [Option<P>; MOST_PROGRAMS] {
        if self.driver != pid {
            return [const { None }; MOST_PROGRAMS];
        }
        (self.driver, self.serves) = (0, false);
        core::array::from_fn(|n| self.all[n].take().map(|a| a.pages))
    }

    /// An order; its number for `look`.
    pub fn ask(&mut self, pid: u64, words: u64, now: u64) -> Result<u64, No> {
        let a = self.of(pid).filter(|a| !a.over).ok_or(No::Device)?;
        if a.job != Job::None {
            return Err(No::Busy);
        }
        a.job = Job::Waiting { words, since: now };
        Ok(a.id)
    }

    /// Something to say about program `id`'s order?
    pub fn answered(&self, id: u64) -> bool {
        let a = self.all.iter().flatten().find(|a| a.id == id);
        a.is_none_or(|a| match a.job {
            Job::Taken { .. } => false,
            Job::Waiting { .. } => a.over,
            _ => true,
        })
    }

    /// `patience`: ticks until a driver takes it, and until it answers.
    pub fn look(&mut self, id: u64, now: u64, patience: [u64; 2]) -> Look {
        let driver = self.driver;
        let Some(a) = self.all.iter_mut().flatten().find(|a| a.id == id) else {
            return Look::Over;
        };
        match a.job {
            Job::Answer(v) => {
                a.job = Job::None;
                a.over |= v == STOPPED;
                Look::Answer(v)
            }
            Job::Taken { since, .. } if now >= since + patience[1] => Look::Silent(driver),
            Job::Waiting { .. } if a.over => {
                a.job = Job::None;
                Look::Over
            }
            Job::Waiting { since, .. } if now >= since + patience[0] => {
                a.job = Job::None;
                Look::Withdrawn
            }
            Job::None => Look::Over,
            _ => Look::Wait,
        }
    }

    /// Does the driver have something to do for a program?
    pub fn waits(&self, driver: u64) -> bool {
        self.driver == driver && self.all.iter().flatten().any(Program::wants)
    }

    /// The next order for the driver, as number `order`: what, program,
    /// words. Who left comes first, then who waits longest.
    pub fn take(&mut self, driver: u64, order: u64, now: u64) -> Option<(u64, u64, u64)> {
        if self.driver != driver {
            return None;
        }
        let all = self.all.iter_mut().flatten().filter(|a| a.wants());
        let a = all.min_by_key(|a| match a.job {
            Job::Waiting { since, .. } if !a.left => since + 1,
            _ => 0,
        })?;
        if a.left {
            a.goodbye = order;
            return Some((GONE, a.id, 0));
        }
        let Job::Waiting { words, .. } = a.job else {
            return None;
        };
        a.job = Job::Taken { order, since: now };
        Some((JOB, a.id, words))
    }

    /// The driver is done with `order`. If it gave a program's memory back:
    /// that, and where its card saw it.
    pub fn answer(&mut self, driver: u64, order: u64, result: u64) -> Option<(P, Option<u64>)> {
        if self.driver != driver || order == 0 {
            return None;
        }
        let mut gone = None;
        for a in self.all.iter_mut().flatten() {
            if a.goodbye == order {
                gone = Some(a.id);
            } else if matches!(a.job, Job::Taken { order: o, .. } if o == order) {
                a.job = Job::Answer(result);
                // It never asked for the memory: nothing to give back.
                if a.left && a.known.is_none() {
                    gone = Some(a.id);
                }
            }
        }
        self.remove(gone?)
    }

    /// The memory of a program whose order the driver has in hand.
    pub fn pages(&mut self, driver: u64, id: u64) -> Option<P> {
        let a = self.number(driver, id)?;
        let in_hand = matches!(a.job, Job::Taken { .. });
        (in_hand && a.known.is_none()).then(|| a.pages.clone())
    }
    pub fn know(&mut self, driver: u64, id: u64, card: u64) -> bool {
        let Some(a) = self.number(driver, id) else {
            return false;
        };
        a.known = Some(card);
        true
    }

    pub fn count(&self) -> usize {
        self.all.iter().flatten().filter(|a| !a.left).count()
    }
}

impl<P: Clone> Default for Table<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P> Program<P> {
    fn wants(&self) -> bool {
        if self.left {
            return self.goodbye == 0 && !matches!(self.job, Job::Taken { .. });
        }
        !self.over && matches!(self.job, Job::Waiting { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// One large program, and three as large as programs were before.
    const _: () = assert!(ALL_BYTES >= MOST_BYTES + 3 * (16 << 20));
    const D: u64 = 7;
    const PATIENCE: [u64; 2] = [500, 100];

    fn table() -> Table<&'static str> {
        let mut t = Table::new();
        assert_eq!(t.open(1, "early"), Err(No::Device));
        t.serve(D, true);
        t
    }

    #[test]
    fn an_order_goes_there_and_back() {
        let mut t = table();
        t.open(1, "one").unwrap();
        assert_eq!(t.open(1, "again"), Err(No::Busy));
        assert_eq!(t.open(D, "the driver"), Err(No::Device));
        assert_eq!(t.ask(2, 5, 0), Err(No::Device));
        let id = t.ask(1, 5, 0).unwrap();
        assert_eq!(t.ask(1, 5, 0), Err(No::Busy));
        assert!(t.waits(D) && !t.waits(D + 1) && !t.answered(id));
        // Its memory only while its order is in hand, only for the driver.
        assert!(t.pages(D, id).is_none());
        assert_eq!(t.take(D + 1, 90, 1), None);
        assert_eq!(t.take(D, 90, 1), Some((JOB, id, 5)));
        assert_eq!((t.take(D, 91, 1), t.waits(D)), (None, false));
        assert!(t.pages(D + 1, id).is_none());
        assert_eq!(t.pages(D, id), Some("one"));
        assert!(t.know(D, id, 0x5000) && t.pages(D, id).is_none());
        assert_eq!(t.look(id, 50, PATIENCE), Look::Wait);
        // Not another order's answer, nor another program's.
        assert!(t.answer(D, 91, DONE).is_none() && t.answer(D + 1, 90, DONE).is_none());
        assert!(!t.answered(id));
        assert!(t.answer(D, 90, REFUSED).is_none() && t.answered(id));
        assert_eq!(t.look(id, 60, PATIENCE), Look::Answer(REFUSED));
        // Refused is not the end, stopped is.
        t.ask(1, 5, 70).unwrap();
        t.take(D, 92, 70).unwrap();
        t.answer(D, 92, STOPPED);
        assert_eq!(t.look(id, 70, PATIENCE), Look::Answer(STOPPED));
        assert_eq!(t.ask(1, 5, 70), Err(No::Device));
    }

    #[test]
    fn memory_leaves_the_card_before_it_is_used_again() {
        let mut t = table();
        // The driver never saw it: at once.
        t.open(1, "one").unwrap();
        t.ask(1, 5, 0).unwrap();
        assert_eq!(t.leave(1), Some("one"));
        assert!(!t.waits(D) && t.leave(1).is_none());
        // It knows it: when it says so.
        t.open(1, "two").unwrap();
        let id = t.ask(1, 5, 0).unwrap();
        t.take(D, 90, 0).unwrap();
        t.know(D, id, 0x5000);
        // Even in the middle of a job.
        assert!(t.leave(1).is_none() && !t.waits(D));
        // The next program with the same number is another one.
        t.open(1, "three").unwrap();
        assert!(t.answer(D, 90, DONE).is_none());
        assert_eq!(t.take(D, 91, 0), Some((GONE, id, 0)));
        assert_eq!(t.take(D, 92, 0), None);
        assert_eq!(t.answer(D, 91, DONE), Some(("two", Some(0x5000))));
        assert_eq!(t.count(), 1);
        // Left during its first job, which never asked for the memory.
        let id = t.ask(1, 5, 0).unwrap();
        t.take(D, 93, 0).unwrap();
        assert!(t.leave(1).is_none());
        assert_eq!(t.answer(D, 93, REFUSED), Some(("three", None)));
        assert_eq!(t.look(id, 0, PATIENCE), Look::Over);
        // Left between the driver's question for the memory and the kernel's
        // note of where the card has it.
        t.open(1, "four").unwrap();
        let id = t.ask(1, 5, 0).unwrap();
        t.take(D, 94, 0).unwrap();
        assert_eq!(t.pages(D, id), Some("four"));
        assert!(t.leave(1).is_none());
        assert!(t.know(D, id, 0x9000));
        assert!(t.answer(D, 94, DONE).is_none());
        assert_eq!(t.take(D, 95, 0), Some((GONE, id, 0)));
        assert_eq!(t.answer(D, 95, DONE), Some(("four", Some(0x9000))));
        assert!(t.all.iter().all(Option::is_none));
    }

    #[test]
    fn nobody_waits_for_ever() {
        let mut t = table();
        for pid in 1..=4 {
            t.open(pid, "x").unwrap();
        }
        assert_eq!(t.open(5, "x"), Err(No::Busy));
        let id = [2, 1, 3].map(|pid| t.ask(pid, pid, 10 - pid).unwrap());
        // The longest wait goes first.
        assert_eq!(t.take(D, 90, 10), Some((JOB, id[2], 3)));
        assert_eq!(t.look(id[2], 109, PATIENCE), Look::Wait);
        assert_eq!(t.look(id[2], 110, PATIENCE), Look::Silent(D));
        assert_eq!(t.look(id[0], 508, PATIENCE), Look::Withdrawn);
        t.ask(2, 9, 508).unwrap();
        // No more orders: those that wait hear it, the one in hand ends.
        t.serve(D, false);
        assert_eq!(t.room(6), Err(No::Device));
        assert!(!t.waits(D) && t.answered(id[0]) && !t.answered(id[2]));
        assert_eq!(t.look(id[0], 508, PATIENCE), Look::Over);
        t.know(D, id[2], 1);
        t.answer(D, 90, DONE);
        assert_eq!(t.look(id[2], 508, PATIENCE), Look::Answer(DONE));
        assert!(t.leave(3).is_none());
        assert_eq!(t.take(D, 94, 0), Some((GONE, id[2], 0)));
        // The driver dies: everyone is free at once.
        assert!(t.driver_gone(D + 1).iter().all(Option::is_none));
        assert_eq!(t.driver_gone(D).iter().flatten().count(), 4);
        assert!(t.answered(id[1]) && t.look(id[1], 0, PATIENCE) == Look::Over);
        assert_eq!(t.room(1), Err(No::Device));
        // Its successor.
        t.serve(D + 2, true);
        t.open(1, "x").unwrap();
        assert!(t.ask(1, 1, 0).unwrap() > id[2]);
    }
}
