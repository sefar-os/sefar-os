# 0026: The power button (ACPI fixed feature)

## Status
Accepted (0.31.0, roadmap phase D, step 13a).

## Context
Shutdown and restart already worked (`acpi::shutdown` writes the `\_S5`
sleep type found by a byte scan of the DSDT; `acpi::reboot` uses the FADT
reset register). The computer's power button did nothing. Most PCs report
it as an ACPI *fixed feature*: a status bit in the PM1 event registers and
an SCI interrupt, with no AML needed. Laptops that use a control-method
button, and hardware-reduced ACPI, need an AML interpreter (step 13b).

## Decision
- At boot, after interrupts are on: read the FADT. If it says hardware
  reduced or control-method button, log it and stop (no pretending). If ACPI
  mode is off (`SCI_EN`), ask the firmware through `SMI_CMD`/`ACPI_ENABLE`.
- Before the SCI is unmasked, every GPE is disabled and cleared, PM1 status
  is cleared, and only `PWRBTN_EN` is enabled: a GPE the firmware left on
  would keep a level-triggered line asserted (an interrupt storm).
- The SCI is routed with the MADT's override for its IRQ; without one,
  level-triggered and active low, as the specification says.
- The handler only reads and clears the status and sets a flag. A kernel
  thread (`powerd`) acts on it:
  - a display owner that is not an agent gets an input event
    (`EV_POWER`); the desktop opens the Start menu with Restart and Shut down
    (on the lock screen it stays locked);
  - otherwise (server or console mode, or an agent holding the display) the
    kernel writes the audit line and switches off.
  The event is made only by the kernel; no system call can send it.

## Not done / not checked
- Checked in QEMU (q35, OVMF) only.
- Shutdown does not stop programs first; files are safe because the FAT
  cache is write-through.
- Battery, lid, sleep buttons, and control-method buttons need AML (13b).
