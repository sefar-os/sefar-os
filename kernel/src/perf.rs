// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Cost counters for the memory and scheduler work in
//! `docs/memory-performance-plan.md` (stage A: measure only, nothing here
//! changes behaviour). `cat /proc/sefar-perf`; Linux gives similar numbers
//! in `/proc/vmstat`, `/proc/slabinfo` and `/proc/schedstat`.
//!
//! Only atomics: the heap and the frame allocator count themselves here, so
//! this module must never allocate on those paths.

use crate::net::counters::Counter;
use alloc::format;
use alloc::string::String;

/// A total, a count and the largest single value.
pub struct Sum {
    pub n: Counter,
    pub total: Counter,
    pub max: Counter,
}

impl Sum {
    pub const fn new() -> Self {
        Self {
            n: Counter::new(),
            total: Counter::new(),
            max: Counter::new(),
        }
    }
    pub fn note(&self, v: u64) {
        self.n.inc();
        self.total.add(v);
        self.max.max(v);
    }
    fn line(&self, name: &str, unit: &str) -> String {
        let n = self.n.get();
        format!(
            "{}: {}  avg {} {}  max {} {}\n",
            name,
            n,
            self.total.get() / n.max(1),
            unit,
            self.max.get(),
            unit
        )
    }
}

/// Kernel heap: free-list blocks walked per small allocation.
pub static HEAP_WALK: Sum = Sum::new();
/// Kernel heap: allocations of 128 KiB and more (own pages).
pub static HEAP_LARGE: Counter = Counter::new();
/// Kernel heap: cycles waited for the heap lock.
pub static HEAP_WAIT: Sum = Sum::new();
/// Frame allocator: bitmap words read per frame.
pub static PMM_WALK: Sum = Sum::new();
/// Frame allocator: cycles waited for its lock.
pub static PMM_WAIT: Sum = Sum::new();
/// Contiguous allocations: frames scanned.
pub static PMM_CONTIG: Sum = Sum::new();
/// Scheduler passes: threads looked at, and cycles under the lock.
pub static SCHED_SCAN: Sum = Sum::new();
pub static SCHED_SKIPPED: Counter = Counter::new();
pub static SCHED_CYCLES: Sum = Sum::new();
/// Futex waits that ended by a wake-up: microseconds waited.
pub static FUTEX_WAIT_US: Sum = Sum::new();
/// New threads: microseconds from creation to first run.
pub static THREAD_START_US: Sum = Sum::new();
/// ext2 reads from the disk: commands, and blocks they fetched.
pub static EXT2_READS: Counter = Counter::new();
pub static EXT2_READ_BLOCKS: Counter = Counter::new();
/// Promised pages given on first touch.
pub static LAZY_FAULTS: Counter = Counter::new();
/// `mmap` of a file: bytes read and copied, and microseconds taken.
pub static MMAP_FILE_BYTES: Sum = Sum::new();
pub static BOOT_PAGE_HITS: Counter = Counter::new();
pub static BOOT_PAGE_LOADS: Counter = Counter::new();
pub static MMAP_FILE_US: Sum = Sum::new();
/// `mmap` without a file: pages zeroed at once.
pub static MMAP_ANON_PAGES: Sum = Sum::new();

/// The text of `/proc/sefar-perf`.
pub fn report() -> String {
    let mhz = crate::time::tsc_per_us().max(1);
    let mut s = format!("cycles per microsecond: {}\n", mhz);
    s += &HEAP_WALK.line("heap small allocs (blocks walked)", "blocks");
    s += &format!("heap large allocs: {}\n", HEAP_LARGE.get());
    s += &HEAP_WAIT.line("heap lock (wait)", "cycles");
    s += &PMM_WALK.line("frame allocs (bitmap words read)", "words");
    s += &PMM_WAIT.line("frame lock (wait)", "cycles");
    s += &PMM_CONTIG.line("contiguous allocs (frames scanned)", "frames");
    s += &SCHED_SCAN.line("scheduler passes (threads scanned)", "threads");
    s += &format!("scheduler scans skipped: {}\n", SCHED_SKIPPED.get());
    s += &format!(
        "boot file pages: {} reused, {} loaded\n",
        BOOT_PAGE_HITS.get(),
        BOOT_PAGE_LOADS.get()
    );
    s += &SCHED_CYCLES.line("scheduler passes (time under lock)", "cycles");
    s += &FUTEX_WAIT_US.line("futex waits woken (time)", "us");
    s += &THREAD_START_US.line("new threads (creation to first run)", "us");
    s += &format!("pages given on first touch: {}\n", LAZY_FAULTS.get());
    s += &format!(
        "page cache: {} pages, {} found, {} read\n",
        crate::memory::pagecache::pages(),
        crate::memory::pagecache::HITS.get(),
        crate::memory::pagecache::MISSES.get()
    );
    s += &format!(
        "ext2 disk reads: {} commands, {} blocks\n",
        EXT2_READS.get(),
        EXT2_READ_BLOCKS.get()
    );
    s += &MMAP_FILE_BYTES.line("file mmaps (bytes copied)", "bytes");
    s += &MMAP_FILE_US.line("file mmaps (time)", "us");
    s += &MMAP_ANON_PAGES.line("anonymous mmaps (pages zeroed)", "pages");
    s
}
