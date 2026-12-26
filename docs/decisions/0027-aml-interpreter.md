# 0027: An AML interpreter written from scratch

## Status
Accepted (roadmap phase D, step 13b; part 1 in 0.32.0: loading the namespace).

## Context
Battery state, the lid, control-method power buttons, and the shutdown
values on many machines are described in ACPI Machine Language (AML),
small programs in the firmware's DSDT and SSDT tables. Reading them needs
an interpreter. The person chose to write it from scratch rather than use
an existing crate.

## Decision
- A separate crate, `crates/aml` (`no_std` + `alloc`), built into the kernel
  and tested on the host with `cargo test` (part of `make test`).
- **Sources:** opcode values and argument lists are taken from ACPICA's
  `amlcode.h` and `acopcode.h` (the reference implementation) as data; a
  test checks that every opcode listed there is known. Each is either run
  or marked unsupported, in which case the method using it fails with an
  error instead of misbehaving.
- **Loading, in two passes:** the namespace is built from the DSDT and every
  SSDT; methods are kept as a byte range and an argument count and parsed
  only when called (how many arguments a call takes is known only from the
  method's declaration, possibly later or in another table).
- **Never panics on bad input:** checked reads and arithmetic, bounded
  recursion, object, package and buffer sizes. A table it cannot read is
  reported and the namespace is not used.
- **Never on the boot or shutdown path:** the namespace loads in its own
  kernel thread after boot; `noaml` on the kernel command line turns it off;
  the byte scan for `\_S5` stays as the fallback.
- Integer width follows the DSDT revision (32-bit below revision 2).
- Name lookup follows the ACPI search rule: only a single plain segment is
  searched upwards through enclosing scopes.

## Plan
1. ✅ Load the namespace (0.32.0). Tests: hand-built tables, QEMU's own DSDT
   (`PCI0` is `PNP0A08`, the LPC bridge at 00:1f.0, `\_S5` agrees with the
   byte scan, also on the live tables in the kernel), 3000 damaged tables.
2. ✅ Run methods (0.33.0): methods are parsed as they run, straight from
   the table; the hardware is reached only through a `Host` interface
   (ports, physical memory, PCI configuration space, sleep, a clock), so
   the same code runs in the kernel and in host tests with a pretend
   machine. Integers, strings, buffers, packages, references (`RefOf`,
   `Index`, `DerefOf`, `CondRefOf`), buffer fields, conditions and loops,
   conversions, fields in system memory, system I/O and PCI configuration
   regions (access widths and update rules; index and bank fields).
   **Limits per evaluation:** 32 nested calls, 2 million steps, 2 seconds;
   `Sleep` at most 2 s, `Stall` 100 µs; an error ends that evaluation only.
   Mutexes are always acquired (one interpreter, one thread); `Notify` is
   logged, not delivered yet. `_OSI` answers as Linux does (Windows
   versions yes, "Linux" no), since firmware is tested against Windows;
   `_REV` is 2. After loading, module-level code runs, then `\_SB._INI`,
   then `_STA`/`_INI` of every device, parents first; a device neither
   present nor functioning is skipped with its children.
   Tests: hand-written methods (loops, conditions, fields through the
   pretend machine with Preserve, packages, `_OSI`), an endless loop and
   endless recursion stopped, every argument-free method of QEMU's DSDT
   run without error, `_PRT` shape, 300 damaged tables with all their
   methods run; in the kernel on QEMU's live tables, `_PRT` and the
   `_STA` of every PCI interrupt link.
3. ✅ Power devices (0.34.0), in the kernel's `power` module:
   - **Embedded controller** (`PNP0C09`): its ports from `_CRS` (data,
     then command/status), set up before devices are initialized, then
     `_REG (EmbeddedControl, 1)`. Reads (0x80), writes (0x81) and queries
     (0x84) with a 10 ms limit per step; an EC that does not answer makes
     that method fail, nothing more. ECDT is not read yet.
   - **General-purpose events:** every GPE with a `\_GPE._Lxx`/`_Exx`
     handler, and the EC's `_GPE`, is turned on. The SCI only masks a
     GPE that fired; the `powerd` thread runs its handler (edge: clear
     first; level: clear after), or the EC's `_Qxx` for each query, and
     turns it back on. A handler that fails leaves its GPE off, so one
     broken handler cannot cause an interrupt storm.
   - **Control-method power button** (`PNP0C0C`): its `Notify (…, 0x80)` is
     a press, handled like the fixed button (the desktop, or shutdown).
   - **Battery** (`PNP0C0A`, present by `_STA` bit 4): `_BIX`, else `_BIF`,
     for the full capacity; `_BST` for the state and what remains; AC
     adapters (`ACPI0003`) by `_PSR`. Read every 5 s by `powerd`, at once
     after a battery's `Notify`. Syscall 62 (BATTERY) gives the state in one
     word; the desktop's top bar shows the level and percentage (jade on
     mains power, saffron at 15% and below).
   Tests: QEMU has no battery, so `scripts/make-battery-ssdt.py` assembles
   an SSDT by hand (a battery at 75%, an adapter, a button) that the
   kernel tests are run with (`-acpitable`); on the host, the same table
   through the interpreter, `_CRS` port parsing, `Notify` delivery. Not
   checked in QEMU: the EC (QEMU has none) and a GPE actually firing.
   The step is not complete until a battery is shown on a real laptop.
