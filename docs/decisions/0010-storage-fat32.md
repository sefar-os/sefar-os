# ADR 0010 Storage: PCI, VirtIO-blk (legacy, polled) and FAT32

**Status:** Accepted (2026-11-15)

- **PCI** uses the legacy configuration mechanism (`0xCF8`/`0xCFC`) and scans all buses at boot. ECAM (MCFG) can replace it when PCIe extended config space is needed.
- **VirtIO-blk** uses the legacy 0.9.5 interface (I/O BAR). QEMU needs `disable-legacy=off` for it. There is one virtqueue with one request in flight. Completion is polled and yields every few thousand spins, so no interrupt routing is needed. Data goes through a 64 KiB physically contiguous bounce buffer (`pmm::alloc_contiguous`). A modern (1.0) interface and interrupts can come later for performance.
- **Locking:** a new sleeping `Mutex` (waiters yield, interrupts stay on) protects the disk and the FAT driver, so long I/O does not block the timer. Order: fat → block → spin locks.
- **FAT32** is the first disk format (blueprint §10).
  - Layouts: superfloppy, or the first FAT32 MBR partition.
  - Long names (VFAT) can be read. New names must be 8.3; all-lowercase or all-uppercase names keep their case through the NT case bits. Mixed-case or long names return `ENAMETOOLONG`.
  - Writes go straight through to disk via a 512 KiB sector cache, and data is on disk when `write` returns.
  - The FSInfo free count is set to "unknown" at mount instead of being maintained. That is valid, and fsck reports it as informational.
  - Timestamps are fixed at 2026-01-01 because there is no RTC driver yet.
  - The disk is untrusted: geometry is validated, cluster chains are bounded, and the root must be in range.
- **VFS mount table:** a `FileSystem` trait with `stat`, `readdir`, `open`, `mkdir` and `unlink` on relative paths, using longest-prefix matching. The first FAT32 disk is mounted at `/disk`.
- **Verification:** `make test` creates a fresh image with the host's `mkfs.fat` and `mcopy`, runs the kernel tests on it, and then checks on the host with `fsck.fat -n` and `mtype` that the files the OS wrote are really on the disk.

**Known side effect:** without a separate OVMF variable store, the firmware saves an `NvVars` file onto the first FAT disk. It is harmless.
