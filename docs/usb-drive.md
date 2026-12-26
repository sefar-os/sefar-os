# Putting Open OS on a USB drive

The ISO is a complete USB-drive image: the boot loader, the system, and a ready
64 MiB save partition (FAT32, named OPENOS). Written to a USB drive *as an
image*, the drive starts Open OS and keeps your files (passwords, settings,
the audit log, everything under `/disk`) from the first start.

**Writing erases the whole USB drive.** Choose the right drive.

## balenaEtcher (Windows, macOS, Linux)
1. Open balenaEtcher and choose **Flash from file**: `open-os-…-desktop.iso`.
2. **Select target**: the USB drive.
3. **Flash!**

Etcher writes the image byte for byte, which is what Open OS needs.

## Rufus (Windows)
1. Choose the USB drive under **Device**, then the ISO under **Boot selection** (SELECT).
2. **Partition scheme: GPT**, **Target system: UEFI (non CSM)**.
3. Press **START**. When Rufus asks how to write the image, choose
   **Write in DD Image mode** (not ISO Image mode), then OK.

In ISO Image mode Rufus copies the files onto a new partition it makes
itself: the save partition is lost and the drive may not start Open OS.

> These Rufus steps follow Rufus's own documentation and have not been
> tried on Windows by the project yet. The DD write itself (what Etcher and
> `dd` do) is tested in QEMU: `scripts/test-usb.py` writes the image to a
> drive larger than itself, starts from it with no CD, and checks that files
> are saved on it.

## dd (macOS, Linux)
See [usb-ssd.md](usb-ssd.md).

## Starting from the drive
- Choose the USB drive in the computer's boot menu (often F12, F10 or Esc
  while the computer starts).
- **Secure Boot must be off** (the boot loader is not signed yet), and the
  computer must start in UEFI mode.
- The welcome window offers to try Open OS from the drive or to install it on
  the computer's disk ([install.md](install.md)).

## Notes
- The save partition is 64 MiB, whatever the size of the drive. The rest
  of the drive is left empty.
- Burned to a CD or attached as a CD in a virtual machine, the save
  partition is not used. Nothing is kept between starts unless a disk with
  a FAT32 partition is attached.
- When the system starts from the USB drive, its save partition is `/disk`
  even when the computer has other disks with FAT32 partitions.
