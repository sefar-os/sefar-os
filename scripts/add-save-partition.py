#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Add the SEFAR save partition to an external drive written from the ISO.

After `dd` of the ISO onto a USB stick or SSD, the drive's GPT still
describes only the ISO (its backup header sits where the ISO ended), so
macOS cannot add a partition (`diskutil addPartition` fails). This tool
extends the GPT to the whole drive, adds a FAT32 partition named SEFAR in
the free space after the system, formats it, and writes a test file.
Sefar OS then mounts it at /disk.

Usage (macOS):  sudo python3 scripts/add-save-partition.py disk7
Tests:          python3 scripts/add-save-partition.py --file IMAGE
                (rewrites the table of a raw image file; no formatting)

Safety: it refuses internal disks, disk images (unless --image, for tests),
disks whose first partition table is not the Sefar OS one, and asks you to
type the disk name before writing anything.
"""
import os
import plistlib
import struct
import subprocess
import sys
import uuid
import zlib

SECTOR = 512
MIB = 1 << 20
BASIC_DATA = uuid.UUID("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7").bytes_le
LABEL = "SEFAR"
OLD_LABELS = ("MIUX", "OPENOS")  # drives written under earlier names


def die(msg):
    sys.exit(f"add-save-partition: {msg}")


def info(dev):
    out = subprocess.run(["diskutil", "info", "-plist", dev], capture_output=True, check=True).stdout
    return plistlib.loads(out)


def read(fd, lba, count):
    return os.pread(fd, count * SECTOR, lba * SECTOR)


def write(fd, lba, data):
    assert len(data) % SECTOR == 0
    if os.pwrite(fd, data, lba * SECTOR) != len(data):
        die("short write")


def extend_gpt(fd, total, ask):
    """Extend the GPT on `fd` (a drive or image of `total` sectors) and add
    the SEFAR entry after the last partition. `ask(start, end, size_mib,
    last_used)` must return True to go ahead. Returns (start, end, MiB)."""
    head = read(fd, 0, 2048)  # first MiB: MBR, GPT header and entries
    hdr = head[SECTOR:2 * SECTOR]
    if hdr[:8] != b"EFI PART":
        die("no GPT: write the Sefar OS ISO to the drive first (see docs/usb-ssd.md)")
    entries_lba, count, esize = struct.unpack("<QII", hdr[72:88])
    if entries_lba != 2 or esize != 128 or count * esize > 2047 * SECTOR - SECTOR:
        die("unexpected GPT layout; refusing")
    table = bytearray(head[2 * SECTOR:2 * SECTOR + count * esize])
    used = []
    free_slot = None
    for i in range(count):
        e = table[i * esize:(i + 1) * esize]
        if not any(e[:16]):
            if free_slot is None:
                free_slot = i
            continue
        first, last = struct.unpack("<QQ", e[32:48])
        label = e[56:128].decode("utf-16le", "ignore").rstrip("\0")
        if label == LABEL or label in OLD_LABELS:
            die(f"there is already an {label} partition; nothing to do")
        used.append((first, last))
    if not used or free_slot is None:
        die("no partitions or no free GPT entry; is this the Sefar OS ISO?")
    tsectors = (count * esize + SECTOR - 1) // SECTOR
    last_used = max(l for _, l in used)
    start = (last_used + 1 + 2047) // 2048 * 2048
    # Leave room at the end for the backup GPT, aligned down to 1 MiB.
    end = (total - 1 - tsectors - 1) // 2048 * 2048 - 1
    if end - start < 64 * MIB // SECTOR:
        die("less than 64 MiB free after the system")
    size_mib = (end - start + 1) * SECTOR // MIB
    if not ask(start, end, size_mib, last_used):
        die("cancelled; nothing was written")

    entry = bytearray(esize)
    entry[0:16] = BASIC_DATA
    entry[16:32] = uuid.uuid4().bytes_le
    entry[32:48] = struct.pack("<QQ", start, end)
    entry[56:56 + 2 * len(LABEL)] = LABEL.encode("utf-16le")
    table[free_slot * esize:(free_slot + 1) * esize] = entry
    entries = bytes(table)
    last_usable = total - 2 - tsectors
    first_usable = struct.unpack("<Q", hdr[40:48])[0]

    def header(my, alt, elba):
        h = bytearray(hdr[:92])
        h[16:20] = b"\0\0\0\0"
        h[24:48] = struct.pack("<QQQ", my, alt, first_usable)
        h[48:56] = struct.pack("<Q", last_usable)
        h[72:80] = struct.pack("<Q", elba)
        h[88:92] = struct.pack("<I", zlib.crc32(entries))
        h[16:20] = struct.pack("<I", zlib.crc32(bytes(h)))
        return bytes(h) + bytes(SECTOR - 92)

    padded = entries + bytes(tsectors * SECTOR - len(entries))
    backup_lba = total - 1 - tsectors
    # Backup first, then the primary: a crash in between leaves the old
    # primary table, which still describes the system correctly.
    write(fd, backup_lba, padded)
    write(fd, total - 1, header(total - 1, 1, backup_lba))
    write(fd, 2, padded)
    write(fd, 1, header(1, total - 1, 2))
    # The protective MBR covers the whole drive.
    mbr = bytearray(head[:SECTOR])
    struct.pack_into("<I", mbr, 446 + 12, min(total - 1, 0xFFFFFFFF))
    write(fd, 0, bytes(mbr))
    # Clear the start of the new partition so no old file system shows.
    write(fd, start, bytes(MIB))
    os.fsync(fd)
    return start, end, size_mib


def main():
    if "--file" in sys.argv:
        path = sys.argv[sys.argv.index("--file") + 1]
        fd = os.open(path, os.O_RDWR)
        total = os.fstat(fd).st_size // SECTOR
        start, end, mib = extend_gpt(fd, total, lambda *a: True)
        os.close(fd)
        print(f"{path}: {LABEL} partition at sectors {start}..{end} ({mib} MiB), not formatted")
        return
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    image_ok = "--image" in sys.argv
    yes = "--yes" in sys.argv
    if len(args) != 1:
        die("usage: sudo python3 scripts/add-save-partition.py diskN")
    disk = args[0].removeprefix("/dev/")
    if not disk.startswith("disk") or "s" in disk[4:]:
        die(f"give a whole disk such as disk7, not {args[0]}")
    if disk in ("disk0", "disk1", "disk2", "disk3"):
        die(f"{disk} is one of the Mac's own disks; refusing")

    d = info(disk)
    internal = d.get("Internal", True)
    virtual = d.get("VirtualOrPhysical", "") == "Virtual"
    if internal and not (image_ok and virtual):
        die(f"{disk} is an internal disk; refusing")
    if virtual and not image_ok:
        die(f"{disk} is a disk image, not a drive; refusing (use --image for tests)")
    if image_ok and not virtual:
        die(f"--image is for test disk images, and {disk} is a real drive; refusing")
    if d.get("DeviceBlockSize", SECTOR) != SECTOR:
        die(f"{disk} has {d.get('DeviceBlockSize')}-byte sectors; only 512 is supported")
    total = d["TotalSize"] // SECTOR
    name = d.get("MediaName", "?")

    subprocess.run(["diskutil", "unmountDisk", f"/dev/{disk}"], check=True, stdout=subprocess.DEVNULL)
    fd = os.open(f"/dev/r{disk}", os.O_RDWR)
    try:

        def ask(start, end, size_mib, last_used):
            print(f"Drive:      /dev/{disk} ({name}), {d['TotalSize'] / 1e9:.1f} GB, external")
            print(f"System:     ends at sector {last_used}")
            print(f"New:        FAT32 partition {LABEL}, {size_mib} MiB, sectors {start}..{end}")
            print("Nothing on the system partitions changes. Free space after them is used.")
            return yes or input(f"Type {disk} to continue: ").strip() == disk

        start, end, size_mib = extend_gpt(fd, total, ask)
    finally:
        os.close(fd)

    # Let macOS read the new table, then find and format the partition.
    subprocess.run(["diskutil", "list", disk], check=False, stdout=subprocess.DEVNULL)
    part = None
    for k in range(1, 16):
        try:
            p = info(f"{disk}s{k}")
        except subprocess.CalledProcessError:
            continue
        if p.get("PartitionMapPartitionOffset") == start * SECTOR:
            part = f"{disk}s{k}"
            break
    if part is None:
        die("partition table written, but macOS has not picked it up yet: unplug and "
            "replug the drive, then run: sudo newfs_msdos -F 32 -v SEFAR /dev/rdiskNsK "
            "(the partition with the SEFAR name in `diskutil list`)")
    subprocess.run(["diskutil", "unmount", part], check=False, stdout=subprocess.DEVNULL)
    subprocess.run(["newfs_msdos", "-F", "32", "-v", LABEL, f"/dev/r{part}"], check=True,
                   stdout=subprocess.DEVNULL)
    subprocess.run(["diskutil", "mount", part], check=False, stdout=subprocess.DEVNULL)
    vol = info(part).get("MountPoint")
    if vol:
        with open(os.path.join(vol, "hello.txt"), "w") as f:
            f.write("hello from my Mac\n")
    print(f"Done: {part} is FAT32 '{LABEL}' ({size_mib} MiB)"
          + (f", mounted at {vol} with hello.txt." if vol else "."))
    print(f"Eject before unplugging:  diskutil eject {disk}")


if __name__ == "__main__":
    main()
