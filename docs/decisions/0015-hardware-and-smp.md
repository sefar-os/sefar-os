# ADR 0015 Real-hardware drivers and SMP

**Status:** Accepted (2026-11-16)

**Context:** Open OS only ran on QEMU's paravirtual devices (VirtIO, PS/2). Real machines need USB input, NVMe/SATA storage, common NICs, multiple cores and ACPI power control. Every driver must stay testable in CI, so we only add devices that QEMU emulates.

**Decisions:**
- **ACPI power:** PM1a/PM1b control registers from the FADT, and SLP_TYP for `\_S5` found in the DSDT by its byte pattern. There is no AML interpreter, the usual approach in small kernels. Reboot tries the FADT reset register, then the 8042 controller, then a triple fault. A `power` syscall is available to unrestricted processes only. Tested by `shutdown` really switching QEMU off.
- **NVMe:** admin queue, Identify Namespace, one polled I/O queue pair, a one-page bounce buffer (8 sectors per command, single PRP). 512-byte LBA format only.
- **AHCI:** per-port command list, FIS area and table, command slot 0, IDENTIFY, READ/WRITE DMA EXT, 64 KiB bounce buffer. ATAPI ports (the boot CD) are skipped.
- **Intel e1000 (8254x):** 64-entry RX/TX rings, MAC from RAL/RAH or EEPROM, polled. It becomes the main NIC only when there is no VirtIO card. The server-mode test runs entirely over it.
- **USB xHCI:** BIOS hand-off, reset, scratchpads, command and event rings, root-port reset, Enable Slot, Address Device, configuration descriptor, SET_CONFIGURATION/SET_PROTOCOL(boot)/SET_IDLE, and the interrupt-IN endpoint. A `usbd` thread turns HID boot reports into the same key and mouse events as PS/2, through a shared `keyboard::deliver`. No hubs, no mass storage.
- **SMP:** Limine starts the APs (MP request). Each CPU has its own GDT/TSS/IST stacks, syscall MSRs and per-CPU block, LAPIC timer, and an idle thread made from its boot context. Every CPU sets up NX/WP/SMEP/SMAP.
  - **Scheduler:** per-CPU current and idle threads, one shared ready queue. An `on_cpu` flag stops another CPU from picking a thread whose registers are still being saved. `finish_switch` clears it after `context_switch`, and in `thread_start` for new threads.
  - **Kernel stacks** are never unmapped. Freed stacks go to a reuse pool, so no TLB shootdown is needed.
  - **Clock:** only CPU 0 advances it.
  - **Device interrupts** still go to CPU 0.

**Testing:** `make test` attaches NVMe, SATA and a second e1000 card (`HW=1`). It runs the kernel suite with 2 CPUs (128 MiB) and 4 CPUs (4 GiB), the server-mode test over e1000, and a USB keyboard test. The SMP test checks that work spreads over the CPUs and that a contended lock loses no updates.

**Not done / known limits:**
- Interrupts for the NVMe, AHCI and e1000 drivers (all polled), and NVMe LBA formats other than 512 bytes.
- USB hubs and storage, Realtek and Wi-Fi NICs (not emulated by QEMU, so untestable here).
- Per-CPU run queues, and interrupt distribution to CPUs other than 0.
- **Still not tried on a physical machine.**
