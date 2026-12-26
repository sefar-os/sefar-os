#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Build a USB-drive image like a real SSD written from the ISO: the ISO,
then an extra FAT32 GPT partition ("SEFAR") that Sefar OS mounts as /disk.

Usage: make-usb-disk.py [--no-note] ISO OUT [SIZE_MIB]

The ISO build itself uses this (--no-note) so that every ISO carries a
ready save partition. Given an ISO that already has one, OUT is a copy with
the test note written into that partition.

The same layout on a real drive is made with `dd` of the ISO followed by
adding a FAT32 partition in the free space (see docs/usb-ssd.md).
"""
import os
import struct
import subprocess
import sys
import tempfile
import uuid
import zlib

SECTOR = 512
# "Microsoft basic data" (EBD0A0A2-B9E5-4433-87C0-68B6B72699C7), GPT byte order.
BASIC_DATA = uuid.UUID("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7").bytes_le


def sefar_offset(data):
    """Byte offset of the save partition (named SEFAR; MIUX or OPENOS under earlier names), or None."""
    hdr = data[SECTOR:2 * SECTOR]
    if hdr[:8] != b"EFI PART":
        return None
    entries_lba, count, esize = struct.unpack("<QII", hdr[72:88])
    for i in range(count):
        e = entries_lba * SECTOR + i * esize
        name = data[e + 56:e + 128].decode("utf-16le", "replace").split("\0")[0]
        if name in ("SEFAR", "MIUX", "OPENOS"):
            return struct.unpack("<Q", data[e + 32:e + 40])[0] * SECTOR
    return None


def write_note(img, offset):
    with tempfile.TemporaryDirectory() as tmp:
        note = os.path.join(tmp, "usb.txt")
        open(note, "w").write("hello from the USB drive\n")
        subprocess.run(["mcopy", "-o", "-i", f"{img}@@{offset}", note, "::/USB.TXT"], check=True)


def main():
    args = sys.argv[1:]
    note = "--no-note" not in args
    args = [a for a in args if a != "--no-note"]
    repo = None
    if "--repo" in args:
        i = args.index("--repo")
        repo = args[i + 1]
        del args[i:i + 2]
    iso, out = args[0], args[1]
    size_mib = int(args[2]) if len(args) > 2 else 64
    data = bytearray(open(iso, "rb").read())
    hdr = data[SECTOR:2 * SECTOR]
    if hdr[:8] != b"EFI PART":
        sys.exit("ISO has no GPT")
    entries_lba, count, esize = struct.unpack("<QII", hdr[72:88])
    existing = sefar_offset(data)
    if existing is not None:
        open(out, "wb").write(data)
        if note:
            write_note(out, existing)
        print(f"usb disk: {out} (the ISO's own save partition at byte {existing})")
        return

    mib = 1 << 20
    start = (len(data) + mib - 1) // mib * mib // SECTOR
    part_sectors = size_mib * mib // SECTOR
    total = start + part_sectors + mib // SECTOR  # 1 MiB room for the backup GPT
    data += bytes(total * SECTOR - len(data))

    # FAT32 file system for the new partition, with one file from the host.
    with tempfile.TemporaryDirectory() as tmp:
        img = os.path.join(tmp, "part.img")
        subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", img,
                        str(part_sectors // 2)], check=True, stdout=subprocess.DEVNULL)
        if note:
            write_note(img, 0)
        if repo:
            # A Debian archive (signed InRelease, Packages.xz, pool/) as
            # /disk/repo: the installer copies it to the installed disk.
            # mtools may write "_" for "+" in long names; apt reading a
            # file:// archive tries that name too (and checks SHA-256).
            subprocess.run(["mcopy", "-s", "-i", img, repo, "::/repo"], check=True)
        fat = open(img, "rb").read()
    data[start * SECTOR:start * SECTOR + len(fat)] = fat

    # Add the partition entry in the first free slot.
    table = entries_lba * SECTOR
    for i in range(count):
        e = table + i * esize
        if not any(data[e:e + 16]):
            break
    else:
        sys.exit("no free GPT entry")
    entry = bytearray(esize)
    entry[0:16] = BASIC_DATA
    entry[16:32] = uuid.uuid4().bytes_le
    entry[32:48] = struct.pack("<QQ", start, start + part_sectors - 1)
    entry[56:56 + 10] = "SEFAR".encode("utf-16le")
    data[e:e + esize] = entry

    # Primary header: disk now ends later; fix the CRCs. Then a backup copy.
    entries = bytes(data[table:table + count * esize])
    tsectors = (count * esize + SECTOR - 1) // SECTOR
    last_usable = total - 2 - tsectors

    def header(my, alt, elba):
        h = bytearray(hdr[:92])
        h[16:20] = b"\0\0\0\0"
        h[24:48] = struct.pack("<QQQ", my, alt, struct.unpack("<Q", hdr[40:48])[0])
        h[48:56] = struct.pack("<Q", last_usable)
        h[72:80] = struct.pack("<Q", elba)
        h[88:92] = struct.pack("<I", zlib.crc32(entries))
        h[16:20] = struct.pack("<I", zlib.crc32(bytes(h)))
        return bytes(h) + bytes(SECTOR - 92)

    data[SECTOR:2 * SECTOR] = header(1, total - 1, entries_lba)
    backup_entries = total - 1 - tsectors
    data[backup_entries * SECTOR:backup_entries * SECTOR + len(entries)] = entries
    data[(total - 1) * SECTOR:total * SECTOR] = header(total - 1, 1, backup_entries)
    # Protective MBR covers the whole disk.
    struct.pack_into("<I", data, 446 + 12, min(total - 1, 0xFFFFFFFF))

    open(out, "wb").write(data)
    print(f"usb disk: {out} (FAT32 partition at sector {start}, {size_mib} MiB)")


if __name__ == "__main__":
    main()
