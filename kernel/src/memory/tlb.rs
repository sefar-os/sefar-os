// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Deferred freeing of user frames that other CPUs may still reach through
//! stale TLB entries (there is no TLB-shootdown interrupt).
//!
//! `munmap` in a process with other running threads unmaps the pages at
//! once but hands the frames here. Each CPU, at its next scheduler pass,
//! sees the newer flush request, reloads CR3 (dropping every non-global
//! translation) and records the request it has seen. A frame is freed
//! once every online CPU has seen the request that came after its
//! unmapping. Scheduler passes happen at least 100 times a second.

use crate::smp::MAX_CPUS;
use crate::sync::SpinLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// Newest flush request.
static REQUEST: AtomicU64 = AtomicU64::new(0);
/// Newest request each CPU has flushed for.
static SEEN: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// (request, frame) waiting to be freed.
static PENDING: SpinLock<Vec<(u64, u64)>> = SpinLock::new(Vec::new());

/// Free `frames` once no CPU can hold a stale translation to them.
pub fn free_later(frames: Vec<u64>) {
    if frames.is_empty() {
        return;
    }
    let req = REQUEST.fetch_add(1, Ordering::SeqCst) + 1;
    PENDING.lock().extend(frames.into_iter().map(|f| (req, f)));
}

/// Ask every CPU to flush its TLB at its next scheduler pass (after
/// permissions were reduced).
pub fn flush_others() {
    request_flush();
}

/// Ask every CPU to flush; returns the request, for [`flushed`].
pub fn request_flush() -> u64 {
    REQUEST.fetch_add(1, Ordering::SeqCst) + 1
}

/// Has every online CPU flushed its TLB for request `req`?
pub fn flushed(req: u64) -> bool {
    let n = crate::smp::online().clamp(1, MAX_CPUS);
    (0..n).all(|c| SEEN[c].load(Ordering::SeqCst) >= req)
}

/// Called by the scheduler on CPU `cpu` with interrupts off: flush this
/// CPU's TLB if a request is outstanding.
pub fn on_schedule(cpu: usize) {
    let req = REQUEST.load(Ordering::SeqCst);
    if cpu < MAX_CPUS && SEEN[cpu].load(Ordering::Relaxed) < req {
        let cr3 = crate::arch::regs::read_cr3();
        // SAFETY: reloading the current CR3 only drops cached translations.
        unsafe { crate::arch::regs::write_cr3(cr3 & 0x000f_ffff_ffff_f000) };
        SEEN[cpu].store(req, Ordering::SeqCst);
    }
}

/// Free the frames every CPU has flushed for. Called from process context
/// (never from the scheduler: freeing takes the frame allocator's lock).
pub fn drain() {
    let n = crate::smp::online().clamp(1, MAX_CPUS);
    let done = (0..n)
        .map(|c| SEEN[c].load(Ordering::SeqCst))
        .min()
        .unwrap_or(0);
    let ready: Vec<u64> = {
        let mut p = PENDING.lock();
        if p.is_empty() {
            return;
        }
        let (now, later): (Vec<_>, Vec<_>) = p.drain(..).partition(|&(r, _)| r <= done);
        *p = later;
        now.into_iter().map(|(_, f)| f).collect()
    };
    for f in ready {
        super::pmm::free_frame(f);
    }
}

/// Frames still waiting (for tests and diagnostics).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn pending() -> usize {
    PENDING.lock().len()
}
