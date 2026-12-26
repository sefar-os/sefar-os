// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Intel UHD Graphics 630 (Comet Lake desktop, "Gen9.5"): the size of the
//! picture (`screen.rs`), the pointer (`pointer.rs`) and copies by the card's
//! blitter (`copy.rs`).
//!
//! Written from Intel's public Kaby Lake PRM (January 2017): volumes 2a
//! (commands), 2c (registers), 5 (memory views), 6 (command streamer), 11
//! (blitter), 12 (display), 16 (workarounds). Intel published no volume for
//! Comet Lake itself. What is not in them says so where it stands.
//!
//! The bin supplies the registers through [`Io`]; the tests supply a model.

#[path = "gen9/copy.rs"]
pub mod copy;
#[path = "gen9/pointer.rs"]
pub mod pointer;
#[path = "gen9/screen.rs"]
pub mod screen;

pub type Done<T = ()> = Result<T, &'static str>;

pub const PAGE: u32 = 4096;

/// The card and the driver's own pages. The blitter passes the CPU's
/// caches by, so everything it reads or writes is flushed by hand.
pub trait Io {
    fn reg(&self, r: u32) -> u32;
    fn write(&mut self, r: u32, v: u32);
    /// An entry of the graphics address table, 64 bits in one access.
    fn entry(&self, page: u32) -> u64;
    fn set_entry(&mut self, page: u32, v: u64);
    /// Microseconds.
    fn now(&self) -> u64;
    fn store(&mut self, page: usize, word: usize, v: u32);
    /// From memory, not from a cache.
    fn load(&self, page: usize, word: usize) -> u32;
    /// The first `words` of a page go out to memory.
    fn publish(&mut self, page: usize, words: usize);
    /// Write back and forget the CPU's copies of a part of a bank.
    fn flush(&mut self, bank: usize, pitch: u32, r: Rect);
    /// For the log.
    fn say(&self, _what: core::fmt::Arguments) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Wait until the bits `mask` of a register are `value`. All ones is a
/// card that does not answer.
fn wait(io: &impl Io, r: u32, mask: u32, value: u32, limit_us: u64) -> bool {
    let start = io.now();
    loop {
        let v = io.reg(r);
        if v != u32::MAX && v & mask == value {
            return true;
        }
        if io.now().wrapping_sub(start) >= limit_us {
            return false;
        }
        core::hint::spin_loop();
    }
}

#[cfg(test)]
#[path = "gen9/tests.rs"]
mod tests;
