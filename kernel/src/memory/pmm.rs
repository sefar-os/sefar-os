// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Physical Memory Manager: one bit per 4 KiB frame (1 = used).
//!
//! Only `USABLE` memory is ever handed out. Bootloader-reclaimable memory
//! (Limine's responses and our boot stack) is deliberately kept reserved.

use super::{PAGE_SIZE, align_down, align_up, phys_to_virt};
use crate::boot::memtype;
use crate::sync::SpinLock;

struct Bitmap {
    words: *mut u64,
    frames: u64,
    total: u64,
    free: u64,
    hint: u64,
}

// SAFETY: the raw pointer refers to PMM-owned memory; access is serialised
// by the enclosing SpinLock.
unsafe impl Send for Bitmap {}

static PMM: SpinLock<Bitmap> = SpinLock::new(Bitmap {
    words: core::ptr::null_mut(),
    frames: 0,
    total: 0,
    free: 0,
    hint: 0,
});

/// Pages kept for starting the other CPUs (`arch::ap`).
const AP_PAGES: u64 = boot_info::AP_PAGES;
static AP_BASE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Physical address of the `AP_PAGES` pages kept below 1 MiB, if any.
pub fn ap_pages() -> Option<u64> {
    Some(AP_BASE.load(core::sync::atomic::Ordering::Relaxed)).filter(|a| *a != 0)
}

#[derive(Debug, Clone, Copy)]
pub struct Stats {
    pub total_pages: u64,
    pub free_pages: u64,
}

impl Bitmap {
    fn word(&self, i: u64) -> u64 {
        assert!(i < self.frames.div_ceil(64));
        // SAFETY: `i` is within the bitmap allocated in `init`.
        unsafe { *self.words.add(i as usize) }
    }
    fn is_used(&self, frame: u64) -> bool {
        self.word(frame / 64) & (1 << (frame % 64)) != 0
    }
    fn set(&mut self, frame: u64, used: bool) {
        let i = frame / 64;
        assert!(i < self.frames.div_ceil(64));
        // SAFETY: `i` is in bounds; `&mut self` gives exclusive access.
        let w = unsafe { &mut *self.words.add(i as usize) };
        if used {
            *w |= 1 << (frame % 64);
        } else {
            *w &= !(1 << (frame % 64));
        }
    }
}

pub fn init() {
    let map = || crate::boot::memmap().expect("Limine memmap response missing");
    let usable = |e: &crate::boot::MemmapEntry| e.kind == memtype::USABLE;

    let top = map()
        .filter(usable)
        .map(|e| e.base + e.length)
        .max()
        .expect("no usable memory");
    let frames = top / PAGE_SIZE;
    let bytes = align_up(frames.div_ceil(64) * 8, PAGE_SIZE);
    // The pages other CPUs start in must lie below 640 KiB: chosen first, at
    // the end of the highest region there, so the bitmap does not take them.
    let search = crate::boot::native_smp() && crate::boot::ap_pages().is_none();
    let ap = search
        .then(|| {
            map()
                .filter(usable)
                .filter_map(|e| {
                    let end = align_down((e.base + e.length).min(0xA0000), PAGE_SIZE);
                    let start = align_up(e.base, PAGE_SIZE).max(PAGE_SIZE);
                    (start + AP_PAGES * PAGE_SIZE <= end).then(|| end - AP_PAGES * PAGE_SIZE)
                })
                .max()
        })
        .flatten()
        .unwrap_or(0);
    let ap_end = if ap == 0 {
        0
    } else {
        ap + AP_PAGES * PAGE_SIZE
    };
    let bitmap_phys = map()
        .filter(usable)
        .find_map(|e| {
            let start = align_up(e.base, PAGE_SIZE);
            let fits = start + bytes <= e.base + e.length;
            (fits && (start >= ap_end || start + bytes <= ap)).then_some(start)
        })
        .expect("no room for the PMM bitmap");

    let mut pmm = PMM.lock();
    pmm.words = phys_to_virt(bitmap_phys) as *mut u64;
    pmm.frames = frames;
    // SAFETY: the region is usable RAM, mapped by Limine's HHDM, large
    // enough for `bytes`, and not yet used by anyone.
    unsafe { core::ptr::write_bytes(pmm.words as *mut u8, 0xFF, bytes as usize) };

    for e in map().filter(usable) {
        let start = align_up(e.base, PAGE_SIZE) / PAGE_SIZE;
        let end = align_down(e.base + e.length, PAGE_SIZE) / PAGE_SIZE;
        for f in start..end {
            pmm.set(f, false);
        }
        pmm.total += end.saturating_sub(start);
    }
    for f in bitmap_phys / PAGE_SIZE..(bitmap_phys + bytes) / PAGE_SIZE {
        pmm.set(f, true);
    }
    for f in ap / PAGE_SIZE..ap_end / PAGE_SIZE {
        pmm.set(f, true);
    }
    // Sefar Boot keeps such pages itself (not usable memory in its map).
    let ap = crate::boot::ap_pages().unwrap_or(ap);
    AP_BASE.store(ap, core::sync::atomic::Ordering::Relaxed);
    // Never hand out frame 0, so a physical address of 0 can mean "none".
    if !pmm.is_used(0) {
        pmm.set(0, true);
        pmm.total -= 1;
    }
    pmm.free = (0..frames).filter(|&f| !pmm.is_used(f)).count() as u64;
    crate::kprintln!(
        "[pmm] bitmap: {} frames, {} KiB at {:#x}",
        frames,
        bytes / 1024,
        bitmap_phys
    );
}

/// Allocate one 4 KiB frame. Contents are undefined.
pub fn alloc_frame() -> Option<u64> {
    let t0 = crate::time::rdtsc();
    let mut pmm = PMM.lock();
    crate::perf::PMM_WAIT.note(crate::time::rdtsc().saturating_sub(t0));
    let words = pmm.frames.div_ceil(64);
    for n in 0..words {
        let i = (pmm.hint + n) % words;
        let w = pmm.word(i);
        if w != u64::MAX {
            let frame = i * 64 + (!w).trailing_zeros() as u64;
            if frame >= pmm.frames {
                continue;
            }
            pmm.set(frame, true);
            pmm.free -= 1;
            pmm.hint = i;
            crate::perf::PMM_WALK.note(n + 1);
            return Some(frame * PAGE_SIZE);
        }
    }
    None
}

/// Allocate `n` physically contiguous, zeroed frames (for DMA rings).
pub fn alloc_contiguous(n: u64) -> Option<u64> {
    let mut pmm = PMM.lock();
    let mut run = 0;
    for f in 1..pmm.frames {
        run = if pmm.is_used(f) { 0 } else { run + 1 };
        if run == n {
            let first = f + 1 - n;
            for g in first..=f {
                pmm.set(g, true);
            }
            pmm.free -= n;
            drop(pmm);
            crate::perf::PMM_CONTIG.note(f);
            // SAFETY: we own these frames; they are RAM reachable via HHDM.
            unsafe {
                core::ptr::write_bytes(
                    phys_to_virt(first * PAGE_SIZE) as *mut u8,
                    0,
                    (n * PAGE_SIZE) as usize,
                )
            };
            return Some(first * PAGE_SIZE);
        }
    }
    None
}

/// Allocate one zero-filled frame.
pub fn alloc_zeroed() -> Option<u64> {
    let f = alloc_frame()?;
    // SAFETY: we exclusively own the freshly allocated frame, which is
    // reachable through the HHDM.
    unsafe { core::ptr::write_bytes(phys_to_virt(f) as *mut u8, 0, PAGE_SIZE as usize) };
    Some(f)
}

/// Frames mapped by more than one address space (copy-on-write after
/// `fork`): frame -> number of extra owners. A frame not listed has one.
static SHARED: SpinLock<alloc::collections::BTreeMap<u64, u32>> =
    SpinLock::new(alloc::collections::BTreeMap::new());

/// Record one more owner of `phys` (it will be freed by the last one).
pub fn share(phys: u64) {
    *SHARED.lock().entry(phys).or_insert(0) += 1;
}

/// Is `phys` owned by more than one address space?
pub fn is_shared(phys: u64) -> bool {
    SHARED.lock().contains_key(&phys)
}

/// Return a frame. Panics on double free or a misaligned address. A frame
/// with other owners only loses this one.
pub fn free_frame(phys: u64) {
    {
        let mut sh = SHARED.lock();
        if let Some(n) = sh.get_mut(&phys) {
            *n -= 1;
            if *n == 0 {
                sh.remove(&phys);
            }
            return;
        }
    }
    free_private_frame(phys);
}

/// Return a frame that was never shared (the kernel heap's own pages).
/// Touches only the frame bitmap and never allocates, so it may be called
/// with the heap lock held: `free_frame` may free nodes of the shared-frame
/// map, which needs the heap, and taking the two locks in both orders
/// deadlocked two CPUs (one freeing a large heap block, one dropping a
/// shared frame).
pub fn free_private_frame(phys: u64) {
    assert!(
        phys.is_multiple_of(PAGE_SIZE),
        "free_frame: misaligned {:#x}",
        phys
    );
    let mut pmm = PMM.lock();
    let f = phys / PAGE_SIZE;
    assert!(
        f < pmm.frames && pmm.is_used(f),
        "free_frame: double free {:#x}",
        phys
    );
    pmm.set(f, false);
    pmm.free += 1;
}

pub fn stats() -> Stats {
    let pmm = PMM.lock();
    Stats {
        total_pages: pmm.total,
        free_pages: pmm.free,
    }
}
