// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Memory management: physical frames (PMM), page tables (VMM), kernel heap.

pub mod heap;
pub mod kstack;
pub mod pagecache;
pub mod pmm;
pub mod tlb;
pub mod usage;
pub mod vmm;

use core::sync::atomic::{AtomicU64, Ordering};

pub const PAGE_SIZE: u64 = 4096;

static HHDM_OFFSET: AtomicU64 = AtomicU64::new(0);

/// Virtual address of a physical address via the higher-half direct map.
pub fn phys_to_virt(phys: u64) -> u64 {
    phys + HHDM_OFFSET.load(Ordering::Relaxed)
}

pub const fn align_down(x: u64, a: u64) -> u64 {
    x & !(a - 1)
}

pub const fn align_up(x: u64, a: u64) -> u64 {
    (x + a - 1) & !(a - 1)
}

/// Bring up PMM, switch to our own page tables, then start the heap.
pub fn init() {
    let hhdm = crate::boot::hhdm_offset().expect("Limine HHDM response missing");
    HHDM_OFFSET.store(hhdm, Ordering::Relaxed);
    crate::kprintln!("[mem] HHDM offset {:#x}", hhdm);

    pmm::init();
    vmm::init();
    heap::init();

    let s = pmm::stats();
    crate::kprintln!(
        "[mem] physical: {} KiB usable, {} KiB free, {} KiB used",
        s.total_pages * 4,
        s.free_pages * 4,
        (s.total_pages - s.free_pages) * 4
    );
    let h = heap::stats();
    crate::kprintln!(
        "[mem] heap: {} KiB mapped, {} B used",
        h.mapped / 1024,
        h.used
    );
}
