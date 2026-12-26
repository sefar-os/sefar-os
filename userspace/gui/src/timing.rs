// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Where the time of drawing one picture goes (docs/gpu-3d-plan.md, C5-1).
//!
//! Every moment between [`begin`] and [`end`] belongs to one part: the
//! innermost [`within`]. Outside of the two a `within` costs one load, and
//! only the desktop calls them, when a person asked for it. For one thread.
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// Working out what is where, and what has no part of its own.
    Rest,
    /// Plain areas and lines, but those of shadows, glass and so on.
    Shapes,
    Wallpaper,
    Shadow,
    Glass,
    Text,
    Icons,
    /// Pictures of programs into the desktop's.
    Programs,
    ProgramsByDriver,
    /// The desktop's picture to the screen.
    Screen,
    ScreenByDriver,
}
pub const PARTS: usize = 11;
pub const NAMES: [&str; PARTS] = [
    "rest",
    "shapes",
    "wallpaper",
    "shadows",
    "glass",
    "text",
    "icons",
    "programs",
    "programs (driver)",
    "screen",
    "screen (driver)",
];

const NONE: usize = PARTS;
static AT: AtomicUsize = AtomicUsize::new(NONE);
static SINCE: AtomicU64 = AtomicU64::new(0);
static SUMS: [AtomicU64; PARTS] = [const { AtomicU64::new(0) }; PARTS];

/// The processor's own clock. A call of the system for each piece of text
/// would be most of what is measured.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn ticks() -> u64 {
    // SAFETY: every x86-64 processor has it, and it only reads.
    unsafe { core::arch::x86_64::_rdtsc() }
}
#[cfg(all(not(target_arch = "x86_64"), not(test)))]
pub fn ticks() -> u64 {
    0
}
#[cfg(test)]
use tests::ticks;

fn turn(to: usize) {
    let now = ticks();
    let at = AT.swap(to, Relaxed);
    let took = now.wrapping_sub(SINCE.swap(now, Relaxed));
    if let Some(sum) = SUMS.get(at) {
        sum.store(sum.load(Relaxed) + took, Relaxed);
    }
}

pub fn begin() {
    SUMS.iter().for_each(|s| s.store(0, Relaxed));
    turn(Part::Rest as usize);
}

/// Ticks of each part since `begin`.
pub fn end() -> [u64; PARTS] {
    turn(NONE);
    core::array::from_fn(|n| SUMS[n].load(Relaxed))
}

/// As long as it lives, time belongs to its part.
#[must_use]
pub struct Within(usize);

pub fn within(part: Part) -> Within {
    let before = AT.load(Relaxed);
    if before != NONE {
        turn(part as usize);
    }
    Within(before)
}
/// The same for a shape, which belongs to what it is drawn for.
pub fn shape() -> Within {
    if AT.load(Relaxed) == Part::Rest as usize {
        return within(Part::Shapes);
    }
    Within(NONE)
}
impl Drop for Within {
    fn drop(&mut self) {
        if self.0 != NONE && AT.load(Relaxed) != NONE {
            turn(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{cell::Cell, sync::Mutex};

    std::thread_local! { static NOW: Cell<u64> = const { Cell::new(0) }; }
    pub fn ticks() -> u64 {
        NOW.get()
    }
    fn pass(n: u64) {
        NOW.set(NOW.get() + n);
    }
    /// The counters are one for all.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn each_moment_belongs_to_one_part() {
        let _one = ONE.lock().unwrap();
        pass(1000);
        begin();
        pass(1);
        {
            let _shape = shape();
            pass(3);
        }
        {
            let _glass = within(Part::Glass);
            let _shape = shape();
            pass(10);
            {
                let _text = within(Part::Text);
                pass(100);
                let _again = within(Part::Text);
                pass(100);
            }
            pass(20);
        }
        pass(2);
        let _open = within(Part::Screen);
        pass(5);
        let sums = end();
        pass(7000);
        drop(_open);
        let mut want = [0; PARTS];
        want[Part::Rest as usize] = 3;
        want[Part::Shapes as usize] = 3;
        want[Part::Glass as usize] = 30;
        want[Part::Text as usize] = 200;
        want[Part::Screen as usize] = 5;
        assert_eq!(sums, want);
        // The next picture starts from nothing.
        begin();
        pass(4);
        assert_eq!(end().iter().sum::<u64>(), 4);
    }

    #[test]
    fn nothing_is_counted_outside_a_picture() {
        let _one = ONE.lock().unwrap();
        begin();
        end();
        let before = SINCE.load(Relaxed);
        pass(50);
        drop(within(Part::Text));
        assert_eq!(SINCE.load(Relaxed), before);
        assert_eq!(AT.load(Relaxed), NONE);
    }
}
