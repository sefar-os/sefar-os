# ADR 0035 Sefar Boot is the boot loader

**Status:** Accepted (2026-12-26). Supersedes [ADR 0003](0003-limine-bootloader.md).

- **Decision:** Sefar OS is started by Sefar Boot (`boot/sefar-boot`), our own UEFI loader in Rust without outside crates. It is the default of the build and what the installer puts on the disk.
- **Tried on:** QEMU (CD, USB drive, installed disk), the Samsung laptop and the MacBook Pro of 2012 in HARDWARE.md. The HP desktop has not been tried with it yet.
- **What is left of Limine:** `make iso LOADER=limine` still builds with it, to compare the two, and only then is it fetched. The kernel still understands its protocol, and systems installed with it can be updated. This goes when the HP desktop has started with Sefar Boot.
- **Published images:** 0.61.0 and earlier were started by Limine.
