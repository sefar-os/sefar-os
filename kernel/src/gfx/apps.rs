// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Programs that draw with the card (docs/gpu-3d-plan.md, step B). A
//! program gets one piece of memory it shares with the display driver and
//! the card, and says "do what is written there". Nothing here reads that
//! memory or knows a card: the driver checks it, the remapping unit holds
//! the card to it, `sefar_gpu::apps::Table` keeps the book.
//!
//! The desktop comes first: its requests have their own place and are
//! taken before these.
use super::{CLAIM, TO_ASKER, TO_DRIVER, own_claim};
use crate::{
    errno::{Errno, KResult},
    fs::file::FileObj,
    iommu,
    process::Process,
    shm::Shm,
    sync::{Mutex, SpinLock},
    syscall::user,
};
use alloc::{
    format,
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use core::sync::atomic::{AtomicU64, Ordering};
use sefar_gpu::apps::{self as abi, Look, No, Table};

// Never held while waking anybody: a sleeper checks it under the scheduler.
static TABLE: SpinLock<Table<Arc<Shm>>> = SpinLock::new(Table::new());
/// Memory counts until its last mapping is gone, whoever has it.
static ALLOCATIONS: Mutex<Vec<(Weak<Shm>, u64)>> = Mutex::new(Vec::new());
/// Ticks (10 ms) until a driver takes an order, and until it answers. One
/// that keeps an order longer is stopped, as with the desktop's.
const PATIENCE: [u64; 2] = [500, 100];

const NEVER: u64 = u64::MAX;
/// Microseconds the card's engines have worked, as the driver says.
static WORKED: AtomicU64 = AtomicU64::new(NEVER);
// Diagnostic attribution only. Never grant permissions based on the name.
static BROWSER_DONE: AtomicU64 = AtomicU64::new(0);
static BROWSER_MISSED: AtomicU64 = AtomicU64::new(0);

fn counted_run(p: &Process, words: u64) -> KResult<u64> {
    let result = run(p, words);
    if p.cmd.lock().0 == "/bin/sefar-browser" {
        let counter = if result.is_ok() {
            &BROWSER_DONE
        } else {
            &BROWSER_MISSED
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
    result
}
static DONE: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

impl From<No> for Errno {
    fn from(n: No) -> Self {
        match n {
            No::Device => Errno::NoDev,
            No::Busy => Errno::Busy,
        }
    }
}

pub(super) fn call(p: &Process, cmd: u64, a: u64, b: u64) -> KResult<u64> {
    match cmd {
        abi::OPEN | abi::RUN | abi::CLOSE => {
            // Not for Linux programs, nor for one that handles what
            // strangers send, unless it was started for just that.
            let s = p.sandbox.lock();
            if p.is_linux() || (s.read_roots.is_some() && !s.card) || s.jit {
                return Err(Errno::Perm);
            }
            drop(s);
            match cmd {
                abi::OPEN => open(p, a, b),
                abi::RUN if b == 0 => counted_run(p, a),
                abi::CLOSE if (a, b) == (0, 0) => {
                    leave(p.pid);
                    Ok(0)
                }
                _ => Err(Errno::Inval),
            }
        }
        abi::SERVE if a <= 1 && b == 0 => {
            own_claim(p)?;
            TABLE.lock().serve(p.pid, a == 1);
            TO_ASKER.wake_all();
            Ok(0)
        }
        abi::TAKE => take(p, a, b),
        abi::BUSY if b == 0 && a != NEVER => {
            own_claim(p)?;
            WORKED.store(a, Ordering::Relaxed);
            Ok(0)
        }
        abi::POINTER if (a, b) == (0, 0) => {
            own_claim(p)?;
            // Order 0: the driver answers for no order here.
            Ok(super::packaged::take_pointer(p.pid, 0)
                .filter(|(x, y)| x | y < 1 << 16)
                .map_or(0, |(x, y)| 1 << 32 | y << 16 | x))
        }
        _ => Err(Errno::Inval),
    }
}

fn open(p: &Process, bytes: u64, out: u64) -> KResult<u64> {
    if bytes == 0 || bytes > abi::MOST_BYTES || bytes % 4096 != 0 {
        return Err(Errno::Inval);
    }
    user::check_range(out, 8, true)?;
    let mut allocations = ALLOCATIONS.lock();
    TABLE.lock().room(p.pid)?;
    allocations.retain(|(pages, _)| pages.strong_count() != 0);
    if allocations.iter().map(|a| a.1).sum::<u64>() + bytes > abi::ALL_BYTES {
        return Err(Errno::NoMem);
    }
    let fd = crate::shm::memfd();
    fd.truncate(bytes)?;
    let pages = fd.shm().ok_or(Errno::NoMem)?;
    allocations.push((Arc::downgrade(&pages), bytes));
    let (at, len) = p.mmap_file(pages.clone())?;
    let opened = TABLE.lock().open(p.pid, pages);
    if let Err(e) = opened {
        let _ = p.munmap(at, len);
        return Err(e.into());
    }
    user::put_u64s(out, &[at])?;
    Ok(0)
}

fn run(p: &Process, words: u64) -> KResult<u64> {
    let id = TABLE.lock().ask(p.pid, words, crate::time::ticks())?;
    TO_DRIVER.wake_all();
    loop {
        TO_ASKER.wait_unless(10, || TABLE.lock().answered(id));
        let found = TABLE.lock().look(id, crate::time::ticks(), PATIENCE);
        match found {
            Look::Answer(abi::DONE) => {
                DONE.fetch_add(1, Ordering::Relaxed);
                return Ok(0);
            }
            Look::Answer(why) => {
                REFUSED.fetch_add(1, Ordering::Relaxed);
                let refused = why == abi::REFUSED;
                return Err(if refused { Errno::Inval } else { Errno::NoDev });
            }
            Look::Over => return Err(Errno::NoDev),
            Look::Withdrawn => return Err(Errno::Busy),
            Look::Silent(driver) => {
                super::stop_silent(p, driver, PATIENCE[1]);
                return Err(Errno::NoDev);
            }
            // The order stays in the driver's hands; the end of the process
            // gives the memory back.
            Look::Wait if p.killed.load(Ordering::SeqCst) => return Err(Errno::Intr),
            Look::Wait => {}
        }
    }
}

/// The driver maps the memory of a program whose order it has.
fn take(p: &Process, id: u64, out: u64) -> KResult<u64> {
    let claim = own_claim(p)?;
    user::check_range(out, 24, true)?;
    let pages = TABLE.lock().pages(p.pid, id).ok_or(Errno::Again)?;
    let (at, len) = p.mmap_file(pages.clone())?;
    let mut card = 0;
    if claim.dma {
        match iommu::give(&claim.dev, pages, iommu::Kind::Program) {
            Ok(v) => card = v,
            Err(why) => {
                let _ = p.munmap(at, len);
                crate::kprintln!("[gfx] a program's memory refused: {why}");
                return Err(Errno::NoMem);
            }
        }
    }
    TABLE.lock().know(p.pid, id, card);
    user::put_u64s(out, &[at, card, len])?;
    Ok(0)
}

fn leave(pid: u64) {
    let unseen = TABLE.lock().leave(pid);
    drop(unseen);
    TO_DRIVER.wake_all();
}

// ---- Called by GFX_NEXT for driver `pid` ----

pub(super) fn waits(pid: u64) -> bool {
    TABLE.lock().waits(pid)
}

pub(super) fn next(pid: u64, order: u64) -> Option<[u64; 4]> {
    let (op, id, words) = TABLE.lock().take(pid, order, crate::time::ticks())?;
    Some([order, op, id, words])
}

pub(super) fn answer(pid: u64, order: u64, result: u64) {
    let gone = TABLE.lock().answer(pid, order, result);
    if let Some((pages, card)) = gone {
        // The card first, then the pages.
        let claim = *CLAIM.lock();
        if let (Some(c), Some(at)) = (claim, card)
            && c.dma
        {
            iommu::take(&c.dev, at, iommu::Kind::Program);
        }
        drop(pages);
    }
}

// ---- Ends ----

pub fn process_exited(pid: u64) {
    if TABLE.lock().count() != 0 {
        leave(pid);
    }
}

/// After the card was taken off all memory.
pub(super) fn driver_gone(pid: u64) {
    let pages = TABLE.lock().driver_gone(pid);
    drop(pages);
    WORKED.store(NEVER, Ordering::Relaxed);
    TO_ASKER.wake_all();
}

/// /proc/sefar-gpu. The first line only when the driver measures it.
pub fn report() -> String {
    let mut s = match WORKED.load(Ordering::Relaxed) {
        NEVER => String::new(),
        us => format!("engines worked {us} us\n"),
    };
    s.push_str(&format!(
        "programs open {} done {} refused {}\n",
        TABLE.lock().count(),
        DONE.load(Ordering::Relaxed),
        REFUSED.load(Ordering::Relaxed)
    ));
    s.push_str(&format!(
        "browser 3D orders done {} missed {} (driver replies)\n",
        BROWSER_DONE.load(Ordering::Relaxed),
        BROWSER_MISSED.load(Ordering::Relaxed)
    ));
    s
}
