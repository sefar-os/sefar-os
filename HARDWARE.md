# Hardware

Sefar OS is developed and tested mostly in QEMU. These are the real computers it has run on, and what was confirmed on each. Something not listed here was not confirmed on that machine.

The results below come from the versions named with them, the latest being 0.70.0 (Samsung), 0.69.0 (HP) and 0.64.1 (MacBook Pro). Version 0.71.0 was tested in QEMU and on models of the graphics cards; it was also installed on one of these computers on 2026-12-29 and runs well there, but nothing has been measured with it yet. Version 0.71.1, with security fixes and the same drivers, runs well on the Samsung laptop since 2027-01-01.

## Samsung laptop (2012)

| Part | Model |
|---|---|
| CPU | Intel Core i5-3210M (Ivy Bridge), 6 GB RAM |
| Graphics | Intel HD Graphics 4000 (8086:0166) |
| Disk | 500 GB SATA HDD (AHCI) |
| Wi-Fi | Intel Centrino Advanced-N 6235 |
| Wired network | Realtek RTL8168 |
| Sound | Intel HD Audio (Panther Point, 8086:1e20) |
| Firmware | Aptio UEFI |

| Confirmed | Notes |
|---|---|
| Boot from a USB stick, install to the internal disk, boot from it | |
| Built-in keyboard, USB stick files | |
| Wi-Fi | scan, WPA2 association and "connected" |
| Sefar Browser | pages and YouTube, with sound |
| Text editor, picture viewer, calculator, the assistant | |
| Starting from the disk with Sefar Boot | |
| Installing a signed app and a display driver from a USB stick | |
| Sound through the speakers | after clearing the firmware's No Snoop setting on the HDA controller |
| Screen brightness | through ACPI `_BCM` |
| Intel HD 4000 driver (`intel-gen7`) | runs as a signed package outside the kernel; copies, hardware cursor, 3D for programs with vertex programs on the card (0.12.0 and later); WebGL 1 pages of Sefar Browser (0.15.0 and later) |
| Updating from a USB stick, without installing again | from 0.68.0 to 0.70.0 |
| Memory in use at the desktop | 218 MiB since large programs stay packed until they are opened, 471 before |
| At rest | 0.8% of the four threads busy over 106 s, on battery (0.70.0, one run) |
| A language model on the processor, no network | qwen3 4B writes 4.3 tokens a second, qwen 0.5B 28.5 (a trial drive, in no image) |

Long use of 3D froze the whole computer with drivers up to 0.11.3. Driver 0.13.1 drew for a whole night (8 h 15 min) without a failed job, and two more nights, with 0.17.0 and with version 0.70.0 of the system, passed without a freeze. The cause was never proven. Moving a window took 27 ms a picture in 0.65.0 and takes 4.8 ms since 0.65.1 (over a somewhat smaller part of the screen). In Sefar Browser small changes take 16.7 ms a picture since 0.65.3, 24.9 before. With 0.66.2 four measured WebGL scenes of 640 x 360 are shown at 60 pictures a second; at 1200 x 560 they take 19 to 35 ms a picture (one run).

Does not work there yet: closing the lid does not lock the computer (0.66.2). The screen going dark after a chosen time works.

Not confirmed one by one: the touchpad, USB hubs, the wired network.

Firmware notes: Secure Boot and Fast BIOS Mode must be off. The firmware boots the internal disk only through its own boot entry (F10 boot menu, F2 setup).

## HP Desktop Pro 300 G6

| Part | Model |
|---|---|
| CPU | Intel Comet Lake, 12 threads |
| Graphics | Intel UHD Graphics 630 (8086:9BC8) |
| Disk | 1 TB SATA HDD |

| Confirmed | Notes |
|---|---|
| Boot from a USB stick, install to the internal disk, run from it | installing erases the disk |
| All 12 threads (SMP) | |
| The desktop, another resolution, and copies by the card | display driver `intel-gen9` 0.2.0 |
| Starting from the disk with Sefar Boot | 0.69.0 |
| 3D by the card: a cube with a picture on it, and corners worked out by the card | `intel-gen9` 0.7.0; the scene of a room falls back to the processor, cause not known yet |
| SATA disk | only after setting the firmware's SATA mode from RAID to AHCI (F10, Configuration) |

Not tried there: WebGL pages on the card, a whole night, `intel-gen9` 0.8.0, smooth edges.

## MacBook Pro 15-inch (2012)

| Part | Model |
|---|---|
| CPU | Intel Core i7 |
| Graphics | NVIDIA GeForce GT 650M (10DE:0FD5) drives the screen; no driver for it, the processor draws |

| Confirmed | Notes |
|---|---|
| Boot from a USB stick, install to the internal disk (0.64.1), reach the desktop | |
| Start by itself from the disk | after holding Option at power-on and choosing EFI Boot with Ctrl+Enter once |

Not confirmed: the built-in keyboard and trackpad, and the 200% size. Both were written for this machine and have run in QEMU only.

## Reporting a result

Tested Sefar OS on another computer? Open an issue with the computer's model, the image you used, what worked and what did not, and a photo of the boot log if it stopped. Results from machines with Intel graphics, Realtek or Intel network cards and Intel HD Audio help the most.
