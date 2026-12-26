# ADR 0017 Kernel performance: disk interrupts, threads, poll, shared memory

**Status:** Accepted (2026-11-18)

**Context:** Phase 3 of roadmap 2. Disk drivers spun until each request finished, programs had a fixed 512 KiB heap and one thread, and a server could wait on only one descriptor at a time. Phase 5 (Linux compatibility, musl) needs threads, `mmap` and a real heap underneath.

**Decisions:**
- **One shared disk vector (0x31), one wait queue.** Every disk driver uses `block::wait_done`: a short spin of 16 checks, then sleep on the queue until the interrupt. The sleep has a 1-tick timeout, which covers an interrupt that fires between the last check and going to sleep. The handler only counts and wakes, and any disk wakes all waiters, each of whom re-checks its own device. That is simple and fine for a few disks; per-device queues can come later.
- **MSI/MSI-X only, no legacy INTx routing.** VirtIO-blk and NVMe use MSI-X, AHCI uses MSI. A device without them keeps polling. So does early boot (interrupts off), which needs no special case: `wait_done` looks at the interrupt flag.
- **Threads are scheduler threads that share the process.** No per-thread signals or TLS yet (phase 5 adds `arch_prctl`). The main thread's exit ends the process, as in POSIX.
- **`poll` checks readiness on each timer tick** instead of keeping wake-up lists in every file type. Latency is at most 10 ms, and the code stays small.
- **Shared memory is a named object of frames.** Mappings do not own frames; the object (reference counted from fds and from the process's `shm_maps`) frees them. Mapping an ordinary file makes a private copy, because there is no page cache yet (phase 4).

**Consequences:** A thread waiting for the disk no longer uses CPU, and other threads run on that CPU. The `disk:` kernel test prints the poll-vs-interrupt numbers as the before/after measurement. QEMU's NVMe finishes most commands within the 16-check spin, so it benefits least in emulation.
