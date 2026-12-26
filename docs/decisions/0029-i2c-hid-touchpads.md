# 0029: I2C-HID touchpads

## Status
Accepted (roadmap phase D, step 15; 0.36.0). The ACPI part is checked in
QEMU; the I2C controller and the touchpad have not run on hardware yet,
so the step is not complete.

## Context
PS/2 touchpads (older laptops) already work: they present themselves as a
PS/2 mouse. Nearly every laptop since about 2016 instead has a touchpad on
an I2C bus, speaking HID over I2C, which did not work at all. The person
chose to start with these.

## Decision
- **Sources:** Microsoft's HID-over-I2C 1.0 and the USB HID 1.11
  specifications, with OpenBSD's dwiic(4), ihidev(4), hid(4) and hidmt(4)
  (BSD licence) read for the facts. Code written here.
- **`crates/hid`** (no_std, host-tested, like `crates/aml`): a report
  descriptor parser (fields with bit positions, report ids, usages with
  pages, push/pop; never panics: 20 000 damaged descriptors in the tests)
  and the I2C-HID protocol behind a `Bus` trait: the 30-byte HID
  descriptor (checked: length 30, version 1.00), SET_POWER, RESET with its
  completion (an empty report within 5 s), the report descriptor, input
  reports (two length bytes, then the report), SET_REPORT of feature
  reports (with the escape for ids from 15 up). Tested with a pretend
  touchpad that checks every byte sent.
- **Found through ACPI, not PCI ids:** a device with `_HID`/`_CID` PNP0C50
  or ACPI0C50; its `_CRS` gives the I2C address and the controller's path
  (I2cSerialBus descriptor, parsed in `crates/aml`); `_DSM` (UUID
  3cdff6f7-4267-4555-ad05-b30a3d8938de, revision 1, function 1) gives the
  HID descriptor's register. The controller's registers come from its
  `_CRS` memory range or, for Intel's LPSS, from the PCI function its
  `_ADR` names. So no list of controller ids is needed, and the kernel
  checks it really is a DesignWare controller (COMP_TYPE 0x44570140)
  before using it. `_PS0` powers the controller and the touchpad on; the
  firmware's `SSCN`/`FMCN` bus timings are used when present.
- **DesignWare I2C driver** (`drivers/dwi2c.rs`): master, fast mode, 7-bit
  addresses, polled; on Intel LPSS the function's reset is released
  first. A transfer writes the register bytes and reads with a repeated
  start, never asking for more bytes than the receive FIFO holds; a NACK
  (TX_ABRT) is an error, never a hang (time limits on every wait).
- **Mouse mode:** until it is switched to multi-touch, a Precision
  Touchpad reports through a mouse collection (relative movement and
  buttons; taps and clicks decided by the touchpad itself). The
  `touchpad` kernel thread reads it every 10 ms and delivers mouse events,
  like PS/2 and USB mice. The thread exists only when a touchpad starts.

## Not done
- Multi-touch mode (Input Mode 3) and two-finger scrolling: the parser
  already finds the Input Mode feature; the contacts and gestures are
  the next part.
- Interrupts (GpioInt): polling is used, so no GPIO controller driver is
  needed; it costs a little CPU while the touchpad is in use.
- A touchpad without a mouse collection is reported and not used.
- I2C controllers that ACPI describes without a memory range or `_ADR`.

## Tests
- `crates/hid`: the HID specification's boot mouse, a touchpad-like
  descriptor with report ids, a wheel and the Input Mode feature, bit
  fields across bytes, damaged descriptors, and the protocol against a
  pretend device (power, reset, reports, feature encoding, a reset that
  never completes).
- `crates/aml`: an I2cSerialBusV2 and Memory32Fixed resource template.
- In the kernel on QEMU: the test SSDT adds a touchpad on a controller with
  no hardware behind it; it is followed through `_CID`, `_CRS` and `_DSM`
  to the controller, which is then refused (not a DesignWare), and no
  thread starts.
