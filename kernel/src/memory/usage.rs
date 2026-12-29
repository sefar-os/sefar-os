// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How programs use the memory they map (/proc/sefar-mem). Memory is
//! given to a mapping when it is made, all of it at once, and a file
//! mapping is a copy of the file: "mapped" against "touched" shows what
//! that costs.

use alloc::string::String;
use core::fmt::Write;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// File mappings made, and the bytes copied from files into them.
static FILE_MAPS: AtomicU64 = AtomicU64::new(0);
static FILE_COPIED: AtomicU64 = AtomicU64::new(0);
/// Linux programs that ended: pages they had mapped, and touched.
static ENDED: AtomicU64 = AtomicU64::new(0);
static ENDED_MAPPED: AtomicU64 = AtomicU64::new(0);
static ENDED_TOUCHED: AtomicU64 = AtomicU64::new(0);

/// A file mapping copied `bytes` of the file.
pub fn file_mapped(bytes: u64) {
    FILE_MAPS.fetch_add(1, Relaxed);
    FILE_COPIED.fetch_add(bytes, Relaxed);
}

fn mib(pages: u64) -> u64 {
    pages * super::PAGE_SIZE / (1024 * 1024)
}

/// A Linux program ends with `mapped` pages, `touched` of them used.
/// Large ones are logged.
pub fn ended(p: &crate::process::Process, mapped: u64, touched: u64) {
    ENDED.fetch_add(1, Relaxed);
    ENDED_MAPPED.fetch_add(mapped, Relaxed);
    ENDED_TOUCHED.fetch_add(touched, Relaxed);
    if mib(mapped) >= 32 {
        crate::kprintln!(
            "[mem] pid {} {} ended with {} MiB mapped, {} MiB of it touched",
            p.pid,
            p.name(),
            mib(mapped),
            mib(touched)
        );
    }
}

// First observation at each milestone, even if the screen is reopened.
// These are system-wide snapshots. Concurrent init tasks may overlap.
static BOOT_USED: [AtomicU64; 8] = [const { AtomicU64::new(u64::MAX) }; 8];
pub fn sample(stage: usize) {
    let m = super::pmm::stats();
    let _ = BOOT_USED[stage].compare_exchange(
        u64::MAX,
        mib(m.total_pages.saturating_sub(m.free_pages)),
        Relaxed,
        Relaxed,
    );
}

/// The text of /proc/sefar-mem, listing the processes `visible` allows.
pub fn report(visible: impl Fn(&crate::process::Process) -> bool) -> String {
    let m = super::pmm::stats();
    let heap = super::heap::stats();
    let mut s = String::new();
    let _ = writeln!(
        s,
        "physical used {} MiB, kernel heap {} MiB mapped / {} MiB live",
        mib(m.total_pages.saturating_sub(m.free_pages)),
        heap.mapped >> 20,
        heap.used >> 20
    );
    let _ = writeln!(
        s,
        "file cache {} MiB, boot snapshots (MiB used):",
        mib(super::pagecache::pages() as u64)
    );
    let (live, loads, hits) = crate::fs::demand::stats();
    let _ = writeln!(
        s,
        "deferred apps: {} KiB live, {} loads, {} reuses",
        live / 1024,
        loads,
        hits
    );
    let (cached, evicted) = crate::fs::demand::cache_stats();
    let _ = writeln!(
        s,
        "decode cache: {} KiB, {} evictions",
        cached / 1024,
        evicted
    );
    for (idx, label) in [
        "memory", "devices", "initrd", "mounts", "init", "pre-GPU", "post-GPU", "desktop",
    ]
    .iter()
    .enumerate()
    {
        let value = BOOT_USED[idx].load(Relaxed);
        if value != u64::MAX {
            let _ = write!(s, "{}={} ", label, value);
        }
        if idx % 4 == 3 {
            s.push('\n');
        }
    }
    let _ = writeln!(
        s,
        "memory: {} MiB free of {} MiB",
        mib(m.free_pages),
        mib(m.total_pages)
    );
    let _ = writeln!(
        s,
        "file mappings: {}, {} MiB copied from files",
        FILE_MAPS.load(Relaxed),
        FILE_COPIED.load(Relaxed) / (1024 * 1024)
    );
    let _ = writeln!(
        s,
        "Linux programs that ended: {}, {} MiB mapped, {} MiB of it touched",
        ENDED.load(Relaxed),
        mib(ENDED_MAPPED.load(Relaxed)),
        mib(ENDED_TOUCHED.load(Relaxed))
    );
    s.push_str("running (pid, name, MiB mapped, MiB touched):\n");
    for p in crate::process::all() {
        if crate::process::finished(&p) || !visible(&p) {
            continue;
        }
        let (mapped, touched, _) = p.space.lock().usage();
        let _ = writeln!(s, "{} {} {} {}", p.pid, p.name(), mib(mapped), mib(touched));
    }
    s
}
