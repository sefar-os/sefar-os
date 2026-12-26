// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Block device interface: fixed 512-byte sectors.

use crate::errno::KResult;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const SECTOR: usize = 512;

pub trait BlockDevice: Send + Sync {
    fn name(&self) -> &str;
    fn sectors(&self) -> u64;
    fn read_only(&self) -> bool;
    /// Read `buf.len() / 512` sectors starting at `lba`.
    fn read(&self, lba: u64, buf: &mut [u8]) -> KResult<()>;
    /// Write `buf.len() / 512` sectors starting at `lba`.
    fn write(&self, lba: u64, buf: &[u8]) -> KResult<()>;
    /// Make the writes done so far last through a power cut: the drive
    /// writes its own cache to the medium (ATA FLUSH CACHE EXT, NVMe
    /// Flush). Devices without a write cache have nothing to do.
    fn flush(&self) -> KResult<()> {
        Ok(())
    }
    /// The tick of the last write that `flush` was not asked for yet, for
    /// drives that a person pulls out without a word.
    fn unsaved(&self) -> Option<u64> {
        None
    }
    /// False once the device is gone (a USB drive pulled out).
    fn present(&self) -> bool {
        true
    }
}

static DEVICES: SpinLock<Vec<Arc<dyn BlockDevice>>> = SpinLock::new(Vec::new());

pub fn register(d: Arc<dyn BlockDevice>) {
    crate::kprintln!(
        "[block] {}: {} sectors ({} MiB){}",
        d.name(),
        d.sectors(),
        d.sectors() * SECTOR as u64 / (1024 * 1024),
        if d.read_only() { ", read-only" } else { "" }
    );
    DEVICES.lock().push(d);
}

/// Bytes all drives read and wrote, for System Monitor.
pub static READ: AtomicU64 = AtomicU64::new(0);
pub static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// A driver takes a request of so many bytes.
pub fn count(write: bool, bytes: usize) {
    let which = if write { &WRITTEN } else { &READ };
    which.fetch_add(bytes as u64, Ordering::Relaxed);
}

pub fn devices() -> Vec<Arc<dyn BlockDevice>> {
    DEVICES.lock().clone()
}

/// Ask every drive still plugged in to write its cache to the medium.
pub fn flush_all() {
    for d in devices() {
        if d.present() && !d.read_only() && d.flush().is_err() {
            crate::kprintln!("[block] {}: flush failed", d.name());
        }
    }
}

/// Ticks without a write (a third of a second), then a drive is quiet.
const QUIET: u64 = 33;
/// Some drive has something `unsaved`. Without it `save_idle`, called at
/// every tick, leaves the list of drives and the memory alone.
pub static UNSAVED: AtomicBool = AtomicBool::new(false);

/// Save what was written to drives a person may pull out, once they are
/// quiet: whoever wrote it, nobody has to ask.
pub fn save_idle() {
    if !UNSAVED.swap(false, Ordering::Relaxed) {
        return;
    }
    for d in devices() {
        if let Some(t) = d.unsaved()
            && d.present()
            && crate::time::ticks() >= t + QUIET
            && d.flush().is_err()
        {
            crate::kprintln!("[block] {}: saving what was written failed", d.name());
        }
        if d.present() && d.unsaved().is_some() {
            UNSAVED.store(true, Ordering::Relaxed);
        }
    }
}

// ---- Completion waiting (shared by all disk drivers) ----

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Woken by the disk interrupt (one vector shared by every disk).
static DISK_IRQ: crate::sched::WaitQueue = crate::sched::WaitQueue::new();
/// Disk interrupts received.
pub static IRQS: AtomicU64 = AtomicU64::new(0);
/// Times a driver checked the device for completion (lower is better).
pub static POLLS: AtomicU64 = AtomicU64::new(0);
/// Test switch: ignore interrupts and poll, as before (for benchmarks).
pub static FORCE_POLL: AtomicBool = AtomicBool::new(false);

/// Disk interrupt handler body.
pub fn on_interrupt() {
    IRQS.fetch_add(1, Ordering::Relaxed);
    DISK_IRQ.wake_all();
}

/// Wait until `done()` is true; `Err(Io)` after about `timeout_ms`.
///
/// With `irq` (the device interrupts on completion) and interrupts on,
/// the thread sleeps until the disk interrupt, so the CPU is free while
/// the disk works. A 1-tick timeout covers an interrupt that fired just
/// before we went to sleep. Otherwise (early boot, no interrupts) it polls.
pub fn wait_done(irq: bool, timeout_ms: u64, mut done: impl FnMut() -> bool) -> KResult<()> {
    let mut check = || {
        POLLS.fetch_add(1, Ordering::Relaxed);
        done()
    };
    // A quick spin first: very fast completions should not pay for a sleep.
    for _ in 0..16 {
        if check() {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    let were = crate::arch::interrupts_disable_save();
    if were {
        crate::arch::interrupts_enable();
    }
    let sleep = irq && were && !FORCE_POLL.load(Ordering::Relaxed);
    let start = crate::time::ticks();
    let limit = timeout_ms
        .div_ceil(1000 / crate::arch::apic::TIMER_HZ)
        .max(2);
    let mut spins = 0u64;
    loop {
        if check() {
            return Ok(());
        }
        if were && crate::time::ticks() - start > limit {
            return Err(crate::errno::Errno::Io);
        }
        if sleep {
            DISK_IRQ.wait(1);
        } else {
            core::hint::spin_loop();
            spins += 1;
            if !were && spins > 200_000_000 {
                return Err(crate::errno::Errno::Io); // no timer to count on
            }
            if were && spins % 4096 == 0 {
                crate::sched::yield_now();
            }
        }
    }
}
