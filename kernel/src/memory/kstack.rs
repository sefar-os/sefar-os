// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Kernel stacks with guard pages.
//!
//! Each stack gets a 64 KiB slot in a dedicated window. Only the top
//! `STACK_PAGES` pages are mapped; the rest of the slot stays unmapped, so
//! an overflow page-faults (and escalates to the double-fault IST stack)
//! instead of silently corrupting a neighbour.

use super::vmm::{KERNEL_SPACE, flags};
use super::{PAGE_SIZE, pmm};
use crate::sync::SpinLock;
use alloc::vec::Vec;

const KSTACK_BASE: u64 = 0xffff_e000_0000_0000;
const SLOT_SIZE: u64 = 64 * 1024;
pub const STACK_PAGES: u64 = 8; // 32 KiB usable
const MAX_SLOTS: u64 = 4096;
/// Large stacks (for code that recurses deeply: the AML interpreter) in
/// their own window after the normal ones: 2 MiB slots, 1 MiB mapped.
const LARGE_BASE: u64 = KSTACK_BASE + MAX_SLOTS * SLOT_SIZE;
const LARGE_SLOT_SIZE: u64 = 2 * 1024 * 1024;
pub const LARGE_STACK_PAGES: u64 = 256;
const MAX_LARGE_SLOTS: u64 = 64;

struct Slots {
    /// Freed slots whose pages are still mapped and can be reused as-is.
    free: Vec<u64>,
    next: u64,
}

static SLOTS: SpinLock<Slots> = SpinLock::new(Slots {
    free: Vec::new(),
    next: 0,
});
static LARGE_SLOTS: SpinLock<Slots> = SpinLock::new(Slots {
    free: Vec::new(),
    next: 0,
});

pub struct KernelStack {
    slot: u64,
    large: bool,
}

impl KernelStack {
    pub fn new() -> Option<Self> {
        Self::alloc(false)
    }

    /// A 1 MiB stack, for threads that run the AML interpreter.
    pub fn new_large() -> Option<Self> {
        Self::alloc(true)
    }

    fn alloc(large: bool) -> Option<Self> {
        let (slots, max, pages) = if large {
            (&LARGE_SLOTS, MAX_LARGE_SLOTS, LARGE_STACK_PAGES)
        } else {
            (&SLOTS, MAX_SLOTS, STACK_PAGES)
        };
        // Reuse a freed slot: its pages are still mapped (see Drop).
        if let Some(slot) = slots.lock().free.pop() {
            return Some(Self { slot, large });
        }
        let slot = {
            let mut s = slots.lock();
            if s.next >= max {
                return None;
            }
            s.next += 1;
            s.next - 1
        };
        let stack = Self { slot, large };
        let mut space = KERNEL_SPACE.lock();
        for i in 0..pages {
            let frame = pmm::alloc_frame()?;
            space
                .map_4k(
                    stack.top() - (i + 1) * PAGE_SIZE,
                    frame,
                    flags::WRITABLE | flags::NO_EXECUTE,
                )
                .expect("kernel stack slot already mapped");
        }
        Some(stack)
    }

    /// One past the highest usable byte (initial RSP).
    pub fn top(&self) -> u64 {
        if self.large {
            LARGE_BASE + (self.slot + 1) * LARGE_SLOT_SIZE
        } else {
            KSTACK_BASE + (self.slot + 1) * SLOT_SIZE
        }
    }

    /// Lowest address of the unmapped guard region.
    #[cfg_attr(not(feature = "ktest"), allow(dead_code))]
    pub fn guard(&self) -> u64 {
        if self.large {
            LARGE_BASE + self.slot * LARGE_SLOT_SIZE
        } else {
            KSTACK_BASE + self.slot * SLOT_SIZE
        }
    }
}

impl Drop for KernelStack {
    /// Keep the pages mapped and park the slot for reuse. Unmapping would
    /// require flushing other CPUs' TLBs (a stale entry could let one CPU
    /// write into a stack after its frames were reused).
    fn drop(&mut self) {
        if self.large {
            LARGE_SLOTS.lock().free.push(self.slot);
        } else {
            SLOTS.lock().free.push(self.slot);
        }
    }
}

/// Stacks currently handed out (allocated slots minus parked ones).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn in_use() -> u64 {
    let n = |s: &SpinLock<Slots>| {
        let s = s.lock();
        s.next - s.free.len() as u64
    };
    n(&SLOTS) + n(&LARGE_SLOTS)
}
