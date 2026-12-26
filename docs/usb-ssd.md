# Running Sefar OS from an external SSD or USB drive, with files kept

The kernel reads USB drives (USB Mass Storage, the bulk-only protocol). When a drive holds a **FAT32 partition**, it is mounted at `/disk`, and passwords, settings, the audit log and files are saved there.

```
External SSD (GPT)
├── boot partitions from the ISO (EFI + ISO data)   ← read by UEFI and the boot loader
└── a FAT32 partition named OPENOS                  ← mounted by the kernel at /disk
```

> **Since 0.26.0 every ISO carries a save partition (OPENOS, 64 MiB).** Writing the ISO to the drive is enough (steps 1 to 3, or balenaEtcher, or Rufus in DD mode as in [usb-drive.md](usb-drive.md)). Step 4 and the tool `add-save-partition.py` are only for older ISOs; the tool refuses a drive that already has an OPENOS partition.

## Steps on macOS

> ⚠️ These commands **erase the whole drive**. Check the drive's number before each one.

1. Build the ISO:
   ```bash
   make iso MODE=console
   ```
2. Find the external drive's number (for example `disk7`):
   ```bash
   diskutil list external
   ```
3. Unmount it and write the ISO to it (change `7` to your drive's number):
   ```bash
   diskutil unmountDisk /dev/disk7
   ```
   ```bash
   sudo dd if=build/sefar-os.iso of=/dev/rdisk7 bs=4m
   ```
4. Older ISOs only: add the save partition. The tool extends the partition table to the end of the drive, adds a FAT32 partition named OPENOS after the system, formats it, and writes a file `hello.txt`:
   ```bash
   sudo python3 scripts/add-save-partition.py disk7
   ```
   It shows what it will do and asks you to type the drive's name (`disk7`) to confirm. It refuses internal drives, disk images, any drive without Sefar OS on it (or Miux OS or Open OS, its earlier names), and any drive that already has an OPENOS partition.
5. `diskutil repairDisk` and `addPartition` are not needed. They failed with the ISO, because its partition table ends where the ISO ends.
6. Eject the drive:
   ```bash
   diskutil eject disk7
   ```

When the other computer starts, the log should show:
```
[usb] port N: mass storage (bulk-only)
[block] usb0: ... sectors
[vfs] usb0 mounted at /disk
```
After step 4, `cat /disk/hello.txt` works in the shell.

## Notes

- **Windows and macOS sometimes offer to initialise the drive**, because they do not understand the ISO's partition. **Choose "Ignore"**, or the drive is erased.
- When the computer starts from the USB drive itself, that drive's partition is `/disk`, even if the computer has an internal FAT32 drive.
- Drives need 512-byte sectors and at most 2 TiB. Drives that only support UAS, without bulk-only, do not work.
- `add-save-partition.py` was tried on a disk image laid out like the SSD: macOS reads the new table, and the system mounts the partition at `/disk`. It was not tried on a real drive.
