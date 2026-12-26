# Installing Open OS on a computer's disk

`install` puts Open OS on a disk inside the computer, so it starts without the USB drive or the ISO.

**The whole disk is erased.** Everything on it (Windows, files, other partitions) is lost. Install on a spare disk, or one whose contents you have saved elsewhere.

## What it makes
| Partition | Size | Contents |
|---|---|---|
| EFI System Partition (FAT32) | 1 GiB on disks of 8 GiB or more, else 256 MiB | the boot loader (`EFI/BOOT/BOOTX64.EFI`), its menu, the kernel and the system image, as on the ISO. With Sefar Boot: up to two versions of them, in `boot/a` and `boot/b` |
| OPENOS (FAT32) | the rest (up to 2 TiB) | your saved files: `/disk` on the installed system |

The files copied are exactly the ones the running system started from.

## On the desktop
Started from the USB drive, Open OS shows a welcome window: choose the language, then **Install Open OS** (or open **Install Open OS** from the dock or Start later), choose the disk, confirm, and approve the system request that appears. When it says "Open OS is installed", remove the USB drive and press **Restart now**.

## In the terminal
1. Start Open OS from the USB drive or the ISO.
2. Log in as root, or open the Terminal on the desktop.
3. List the disks:
   ```
   install
   ```
   The disk the system started from (the USB drive), the one holding `/disk`, and read-only disks cannot be used. "has partitions" means something is on the disk now and will be erased.
4. Install, on the disk's name (for example `nvme0`):
   ```
   install nvme0
   ```
   Type the disk's name again, then `yes`.
5. When it says "Done", shut down, remove the USB drive, and start the computer.

## Updating without installing again
Accounts, settings, apps, drivers and files stay. QEMU only so far.

- **From a USB drive** with the newer version: start from it, choose **Install**, choose the disk, then **Update, keep my files**. In the terminal: `install --update DISK`. This works for disks installed by earlier images too.
- **From inside the system:** open `sefar-VERSION.update` in Files, give an administrator's password, restart. In the terminal: `install --file FILE.update`. It needs the 1 GiB boot partition; a smaller one is updated from USB.
- **Going back:** press the space bar while the computer starts and choose the previous version. If the new one's files cannot be read, the previous one starts by itself. A boot partition of 256 MiB may hold one version only; then there is none to go back to.
- An update file that is not signed with the system's key, was changed, or holds the same or an older version is refused.
- Packages installed with `apt` lie over the image's `/usr`, `/etc`, `/lib`, `/var`, `/bin` and `/sbin`, as before: a file they brought stays in front of the update's own.

To make an update file (on the computer that builds the system):
```
build/sefar-sdk/bin/ssdk system-update VERSION LOADER boot.conf kernel initrd.tar.gz KEY OUT.update
```

## If the computer starts another system
- **Boot entry:** after writing the disk, the installer adds an "Open OS" entry to the computer's UEFI boot menu and puts it first in the boot order (an entry of an earlier Open OS install is reused; other entries are never removed). This changes a firmware setting of the computer. It is checked in QEMU with OVMF firmware only; real firmware may refuse it or reset it. If that fails, the install is still complete: the installer says so, and the disk still starts through the standard path `EFI/BOOT/BOOTX64.EFI` when chosen. (A firmware that crashes during that call stops the computer; the disk is complete by then, so restarting from it works.) Normal starts never call the firmware.
- **Boot menu:** if another system still starts, choose the disk in the firmware's boot menu (often F12, F10 or Esc while the computer starts; F12 on Acer), or move "Open OS" up in the firmware's boot order.
- **Secure Boot** must be off: Open OS's boot loader is not signed yet.
- The computer must start in UEFI mode, not legacy BIOS/CSM.

## Safety
- The disk the system started from is recognised (from the boot loader's record of it) and refused.
- With the desktop running, the kernel asks you in its own request sheet before it erases anything (once only); no program can draw or answer that sheet. The desktop itself cannot install without it.
- Only root can install, and only from an unsandboxed program: the AI assistant and other agents cannot, whatever they are told. The system call refuses them before it looks at any disk.
- The disk is named by its index and its size, so a change in the device list cannot make the installer write elsewhere.
- Every attempt (refused, started, done or failed) is in the kernel audit log.
- Disks with 4096-byte logical sectors are not supported yet (most disks present 512-byte sectors).

`scripts/test-install.py` checks all of this in QEMU: install on a blank NVMe disk, check the partition table from the host, then start from that disk alone and check that the firmware started it through the "Open OS" boot entry (`BootCurrent`).

To put Open OS on a USB drive first, see [usb-drive.md](usb-drive.md).
