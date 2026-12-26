# ADR 0018 USB mass storage and GPT

**Status:** Accepted (2026-11-22)

**Context:** On real machines Open OS boots from an external SSD written from the ISO. UEFI reads that drive, but the kernel could not, so nothing was persistent: no `/disk`, so the root password was asked on every boot.

**Decisions:**
- **Bulk-only transport (BOT) with SCSI, not UAS.** BOT is what every USB drive and SATA bridge supports (UAS drives also offer a BOT alternate setting), and it needs one command at a time: CBW, data, CSW. UAS's streams and command queueing can come later if speed matters.
- **The storage driver uses the xHCI driver's rings and lock.** The controller's single event ring is shared, so a disk command holds the xHCI lock (now a sleeping `Mutex`) for the whole command. Events for other devices that arrive meanwhile (key presses) are dispatched to their handler instead of dropped.
- **USB is enumerated before mounting.** `xhci::probe` runs with the other disk drivers; its waits poll while interrupts are off. `usbd` (key and mouse polling) starts later, once the scheduler runs.
- **GPT support lives in the FAT mount.** The mount tries every partition start (whole disk, FAT32 MBR entries, every GPT entry) and keeps the first that is valid FAT32. This avoids a separate partition layer for now, and the ISO's own partitions (ISO 9660 data, the small FAT EFI partition) are rejected by the FAT32 checks.
- **The test builds the same layout as a real drive.** `make-usb-disk.py` appends a FAT32 GPT partition to the ISO, the same layout as `dd` plus `diskutil addPartition` on macOS.

**Consequences:** A USB drive keeps passwords, settings and files across boots on any PC. Limits: no hubs, 512-byte sectors, READ (10) (2 TiB), one command at a time. A drive whose firmware speaks only UAS is not supported.
