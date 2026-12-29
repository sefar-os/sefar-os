#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Add a data volume to an ISO, for a trial of language models from a USB
drive (docs/sefar-ai-model-plan.md): the ISO with its SEFAR part as it is,
then an ext2 partition labelled SEFAR-DATA that holds DIR.

Usage: make-model-stick.py ISO OUT DIR
"""
import os, pathlib, shutil, struct, subprocess, sys, uuid, zlib

SECTOR, MIB = 512, 1 << 20
LINUX = uuid.UUID("0FC63DAF-8483-4772-8E79-3D69D8477DE4").bytes_le

iso, out, tree = sys.argv[1:4]
need = sum(f.stat().st_size for f in pathlib.Path(tree).rglob("*") if f.is_file())
size = (need + need // 50 + 64 * MIB) // MIB * MIB
shutil.copyfile(iso, out)
with open(out, "r+b") as f:
    f.seek(SECTOR)
    hdr = f.read(SECTOR)
    assert hdr[:8] == b"EFI PART", "the ISO has no GPT"
    table, count, esize = struct.unpack("<QII", hdr[72:88])
    f.seek(table * SECTOR)
    entries = bytearray(f.read(count * esize))
    used = [i for i in range(count) if any(entries[i * esize:i * esize + 16])]
    last = max(struct.unpack_from("<Q", entries, i * esize + 40)[0] for i in used)
    start = ((last + 1) * SECTOR + MIB - 1) // MIB * MIB
    total = (start + size) // SECTOR + MIB // SECTOR
    # The old backup table would lie inside the new volume.
    f.truncate((last + 1) * SECTOR)
    f.truncate(total * SECTOR)
subprocess.run(["mke2fs", "-q", "-F", "-t", "ext2", "-b", "4096", "-I", "128", "-m", "0",
                "-O", "^resize_inode,^dir_index,^ext_attr", "-L", "SEFAR-DATA", "-d", tree,
                "-E", f"offset={start},root_owner=0:0", out, f"{size // 1024}k"],
               check=True, stderr=subprocess.DEVNULL)
free = next(i for i in range(count) if i not in used)
e = bytearray(esize)
e[0:16], e[16:32] = LINUX, uuid.uuid4().bytes_le
e[32:48] = struct.pack("<QQ", start // SECTOR, (start + size) // SECTOR - 1)
name = "SEFAR-DATA".encode("utf-16le")
e[56:56 + len(name)] = name
entries[free * esize:(free + 1) * esize] = e
tsec = (count * esize + SECTOR - 1) // SECTOR


def header(mine, other, at):
    h = bytearray(hdr[:92])
    h[16:20] = bytes(4)
    h[24:40] = struct.pack("<QQ", mine, other)
    h[48:56] = struct.pack("<Q", total - 2 - tsec)
    h[72:80] = struct.pack("<Q", at)
    h[88:92] = struct.pack("<I", zlib.crc32(entries))
    h[16:20] = struct.pack("<I", zlib.crc32(h))
    return bytes(h) + bytes(SECTOR - 92)


with open(out, "r+b") as f:
    for at, data in ((SECTOR, header(1, total - 1, table)), (table * SECTOR, entries),
                     ((total - 1 - tsec) * SECTOR, entries),
                     ((total - 1) * SECTOR, header(total - 1, 1, total - 1 - tsec)),
                     (446 + 12, struct.pack("<I", min(total - 1, 0xFFFFFFFF)))):
        f.seek(at)
        f.write(data)
print(f"{out}: {total * SECTOR / MIB:.0f} MiB, the models at sector {start // SECTOR}")
