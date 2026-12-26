// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Pages of files shared by every private mapping of them (Linux's page
//! cache, `mm/filemap.c`), so a library such as Firefox's `libxul.so` is
//! read from disk once and kept once in memory however many processes map
//! it. docs/memory-performance-plan.md, stage C2.
//!
//! - Only files whose file system reports every change (`FileObj::
//!   page_cacheable`, ext2 today) are cached: ext2 calls `invalidate` for
//!   an inode whenever it writes the inode back (every data write,
//!   truncate, chmod, link change) or frees it.
//! - The cache owns one share of each frame (`pmm::share`); every mapping
//!   owns another. A process never writes to a cached frame: writable
//!   private mappings get it copy-on-write, and `mprotect`/`madvise` give a
//!   process its own frame first (`pmm::is_shared`).
//! - A page read while its file changes is not kept (`GEN`).
//! - Frames only the cache holds are given back when memory runs short
//!   (`shrink`) and when the cache passes its limit.

use super::{PAGE_SIZE, phys_to_virt, pmm};
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;

/// (inode, device, page index) -> frame.
type Key = (u64, u64, u64);

struct Cache {
    pages: BTreeMap<Key, u64>,
    /// Inode -> changes seen (bumped by `invalidate`).
    stamp: BTreeMap<u64, u64>,
}

static CACHE: SpinLock<Cache> = SpinLock::new(Cache {
    pages: BTreeMap::new(),
    stamp: BTreeMap::new(),
});

/// Pages found in the cache, and pages read into it.
pub static HITS: crate::net::counters::Counter = crate::net::counters::Counter::new();
pub static MISSES: crate::net::counters::Counter = crate::net::counters::Counter::new();

/// The cache keeps at most a quarter of the machine's memory.
fn limit() -> usize {
    (pmm::stats().total_pages / 4) as usize
}

/// The file's inode changed or was freed: forget its pages (on every ext2
/// volume; dropping a few pages too many only costs a re-read).
pub fn invalidate(ino: u64) {
    let dropped: alloc::vec::Vec<u64> = {
        let mut c = CACHE.lock();
        *c.stamp.entry(ino).or_insert(0) += 1;
        let keys: alloc::vec::Vec<Key> = c
            .pages
            .range((ino, 0, 0)..(ino + 1, 0, 0))
            .map(|(k, _)| *k)
            .collect();
        keys.iter().filter_map(|k| c.pages.remove(k)).collect()
    };
    // Outside the cache lock: `free_frame` may take the heap.
    for f in dropped {
        pmm::free_frame(f);
    }
}

/// The change count of `ino`, to pass to `insert`.
pub fn generation(ino: u64) -> u64 {
    CACHE.lock().stamp.get(&ino).copied().unwrap_or(0)
}

/// Is page `page` of (`dev`, `ino`) cached?
pub fn has(dev: u64, ino: u64, page: u64) -> bool {
    CACHE.lock().pages.contains_key(&(ino, dev, page))
}

/// The cached frame of page `page` of (`dev`, `ino`), with one more share
/// taken for the caller's mapping.
pub fn get(dev: u64, ino: u64, page: u64) -> Option<u64> {
    let c = CACHE.lock();
    let f = *c.pages.get(&(ino, dev, page))?;
    pmm::share(f);
    HITS.inc();
    Some(f)
}

/// Put a page read at change count `stamp` into the cache, unless the file
/// changed since (or another reader was first). Returns the frame the
/// caller maps, with a share for it: the cached one, or `fresh` itself
/// when it is not kept (the caller then owns it alone).
pub fn insert(dev: u64, ino: u64, page: u64, stamp: u64, fresh: u64) -> u64 {
    MISSES.inc();
    let mut c = CACHE.lock();
    if c.stamp.get(&ino).copied().unwrap_or(0) != stamp {
        return fresh;
    }
    if let Some(&f) = c.pages.get(&(ino, dev, page)) {
        pmm::share(f);
        drop(c);
        pmm::free_frame(fresh);
        return f;
    }
    c.pages.insert((ino, dev, page), fresh);
    pmm::share(fresh); // the caller's mapping; the cache keeps the first
    let over = c.pages.len() > limit();
    drop(c);
    if over {
        shrink(64);
    }
    fresh
}

/// Give back up to `n` frames that only the cache holds. Returns how many.
pub fn shrink(n: usize) -> usize {
    let dropped: alloc::vec::Vec<u64> = {
        let mut c = CACHE.lock();
        let idle: alloc::vec::Vec<Key> = c
            .pages
            .iter()
            .filter(|(_, f)| !pmm::is_shared(**f))
            .take(n)
            .map(|(k, _)| *k)
            .collect();
        idle.iter().filter_map(|k| c.pages.remove(k)).collect()
    };
    let k = dropped.len();
    for f in dropped {
        pmm::free_frame(f);
    }
    k
}

/// Pages held, for `/proc/sefar-perf`.
pub fn pages() -> usize {
    CACHE.lock().pages.len()
}

/// Copy `data` (at most a page; the rest zero) into a new frame.
pub fn frame_with(data: &[u8]) -> Option<u64> {
    let f = pmm::alloc_zeroed()?;
    let n = data.len().min(PAGE_SIZE as usize);
    // SAFETY: a fresh frame of ours, reachable through the HHDM.
    unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), phys_to_virt(f) as *mut u8, n) };
    Some(f)
}
