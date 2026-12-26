# 0030: USB hubs, hotplug and report-protocol HID

## Status
Accepted (roadmap phase D, step 16; 0.37.0). Checked in QEMU only: its
USB 1.1 hub, keyboards, tablet and drive. USB 3 hubs, high-speed hubs
(transaction translators) and the internal hubs of real laptops have not
run yet, so the step is not complete.

## Context
The xHCI driver enumerated the root ports once, at boot, and knew boot
keyboards, boot mice and USB drives. Devices behind a hub (every laptop's
internal webcam/keyboard/Bluetooth hub, every desk hub) were not seen, a
device plugged in after boot was ignored, and pointers that are not boot
mice (tablets, touchscreens, many gaming mice) did nothing. The person
chose hubs, hotplug and HID for this step.

## Decision
- **Places, not port numbers.** A device's place is its root port, the
  route string of hub ports below it (4 bits per tier, as xHCI wants it),
  its depth, speed and transaction translator (the high-speed hub and port
  a low/full-speed device behind it uses). Ports are logged by path:
  "5.3" is port 3 of the hub on root port 5, numbered as the controller
  numbers them (QEMU puts its USB 3 ports first).
- **Root ports** report changes with Port Status Change events. They are
  only noted when the event arrives (often while waiting for something
  else); `usbd` deals with them afterwards: connected and unknown means
  reset and enumerate; gone, or a new connection on a known port, means
  forget.
- **Hubs** (USB 2 descriptor 0x29, USB 3 descriptor 0x2A plus Set Hub
  Depth) are told to the controller (slot context: hub bit, port count),
  their ports powered, and every 250 ms each port's status is read; a
  connection change is handled like a root port's (reset with the hub's
  Port Reset, speed from the port status). The hub's interrupt endpoint
  is not used: polling is simpler and 250 ms is quick enough for a person.
- **Forgetting** a device forgets everything behind it, deepest first:
  Disable Slot, its context pointer cleared. A drive pulled out stays a
  block device whose every request fails at once; waits for a transfer end
  after 2 seconds, so a drive pulled out mid-transfer cannot hang `usbd`.
  Pages of a forgotten device are not freed (a small leak per unplug):
  the controller owned them until the slot was disabled, and simplicity
  wins for something this rare.
- **Hot-added drives** are registered by `usbd` after it lets go of the
  controller lock, because the drive's set-up (SCSI) needs that lock.
- **HID:** keyboards keep the boot protocol (the keys are the same, and it
  is the most robust). For every other HID interface the report
  descriptor is read (crates/hid); a pointer found there is used in report
  protocol, except a boot mouse with relative X/Y, which keeps the boot
  protocol. Absolute pointers are scaled to the screen and turned into
  movements from the last position, since the desktop's pointer events
  are movements; the first report only sets the position.
- A HID endpoint whose transfer fails is no longer asked (it would only
  fail again while the port change is on its way).

## Consequences
- USB devices can come and go; hubs work, nested too (up to 15 ports
  each).
- Not done: interrupts (still polled), USB 3 hubs and transaction
  translators beyond what QEMU shows, isochronous devices (audio,
  webcams), the wheel (the pointer event has no field for it yet), EHCI
  and OHCI controllers on old computers.
- Tests: scripts/test-usb-hotplug.py (a hub with a keyboard behind it, a
  tablet; a keyboard plugged into and pulled from a root port and a hub
  port; a USB drive plugged in, registered, pulled out) and the earlier
  USB test; host tests for absolute pointers in crates/hid.
