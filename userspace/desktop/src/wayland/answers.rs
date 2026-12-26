// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How long programs take to answer with a picture, while the desktop is
//! timed (`timing.rs`, docs/gpu-3d-plan.md, C5-1).
use alloc::{format, string::String, vec::Vec};

/// A picture of a screen that shows 60 in a second.
pub const FRAME_US: u64 = 16_667;
/// A picture this long after what was done is no answer to it.
const ANSWER_US: u64 = 1_000_000;
const PROGRAMS: usize = 16;

/// Of many times: how many, all together, the longest.
#[derive(Clone, Copy, Default)]
pub struct Times {
    pub count: u64,
    pub sum: u64,
    pub longest: u64,
    /// Longer than a picture may take.
    pub late: u64,
}
impl Times {
    pub fn add(&mut self, us: u64) {
        self.count += 1;
        self.sum += us;
        self.longest = self.longest.max(us);
        self.late += u64::from(us > FRAME_US);
    }
    pub fn mean(&self) -> u64 {
        self.sum / self.count.max(1)
    }
}
impl core::fmt::Display for Times {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let (mean, longest) = (self.mean(), self.longest);
        write!(f, "{}, mean {mean} us, longest {longest} us", self.count)
    }
}

struct Program {
    name: String,
    answer: Times,
    taken: Times,
}

/// How long programs take to answer with a picture.
#[derive(Default)]
pub struct Answers {
    programs: Vec<Program>,
    /// Client and when it was first told something since its last picture.
    asked: Vec<(u32, u64)>,
}
impl Answers {
    /// A line for each program.
    pub fn lines(&self) -> String {
        let line =
            |a: &Program| format!("  {}: answers {}; pictures {}\n", a.name, a.answer, a.taken);
        self.programs.iter().map(line).collect()
    }

    pub fn ask(&mut self, client: u32, now: u64) {
        if self.asked.len() < PROGRAMS && self.asked.iter().all(|a| a.0 != client) {
            self.asked.push((client, now));
        }
    }

    /// Its picture came at `start` and was copied at `now`.
    pub fn picture(&mut self, client: u32, app: &str, (start, now): (u64, u64)) {
        let asked = self.asked.iter().position(|a| a.0 == client);
        let asked = asked.map(|n| self.asked.swap_remove(n).1);
        let name = |c: &char| c.is_ascii_alphanumeric() || "._-".contains(*c);
        let name: String = app.chars().filter(name).take(40).collect();
        let n = match self.programs.iter().position(|p| p.name == name) {
            Some(n) => n,
            None if self.programs.len() < PROGRAMS => {
                self.programs.push(Program {
                    name,
                    answer: Times::default(),
                    taken: Times::default(),
                });
                self.programs.len() - 1
            }
            None => return,
        };
        let p = &mut self.programs[n];
        p.taken.add(now.saturating_sub(start));
        if let Some(us) = asked.map(|a| start.saturating_sub(a))
            && us < ANSWER_US
        {
            p.answer.add(us);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_answer_what_was_done_first() {
        let mut a = Answers::default();
        a.ask(7, 1000);
        a.ask(7, 9000);
        a.ask(8, 2000);
        a.picture(7, "org.sefar.images", (21_000, 22_000));
        // Nobody asked for this one, and this answer is none.
        a.picture(7, "org.sefar.images", (50_000, 53_000));
        a.picture(8, "a\nb/c", (5_000_000, 5_000_001));
        let s = a.lines();
        assert!(s.contains(
            "org.sefar.images: answers 1, mean 20000 us, longest 20000 us; pictures 2, mean 2000 us, longest 3000 us\n"
        ), "{s}");
        assert!(s.contains("  abc: answers 0,"), "{s}");
        for n in 0..100 {
            a.ask(n, 0);
            a.picture(n, &format!("p{n}"), (1, 2));
        }
        assert!(a.programs.len() == PROGRAMS && a.asked.len() <= PROGRAMS);
    }
}
