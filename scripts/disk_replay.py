# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""A disk as it would be found if the power had gone at any moment, from what
QEMU's blklogwrites wrote down; and the files of a FAT32 or ext2 volume read
from it. For test-save-power.py and test-accounts-power.py."""
import os, struct


def writes(path):
    """What QEMU wrote down: (sector, data), or None for a flush."""
    found = []
    with open(path, "rb") as f:
        size, at = os.path.getsize(path), 512
        while at + 32 <= size:
            f.seek(at)
            sector, n, flags, _ = struct.unpack("<4Q", f.read(32))
            if not (n or flags):
                break
            at += 512
            if flags & 1:
                found.append(None)
            if n and not flags & 4:
                f.seek(at)
                found.append((sector, f.read(n * 512)))
                at += n * 512
    return found


class Disk:
    """An image, and what was written over it."""

    def __init__(self, image):
        self.image, self.over = image, {}

    def put(self, sector, data):
        for i in range(0, len(data), 512):
            self.over[sector + i // 512] = data[i:i + 512]

    def read(self, at, n):
        first, last = at // 512, (at + n - 1) // 512
        parts = [self.over.get(s) or self.image[s * 512:s * 512 + 512] for s in range(first, last + 1)]
        return b"".join(parts)[at % 512:at % 512 + n]


def u16(b, o): return struct.unpack_from("<H", b, o)[0]
def u32(b, o): return struct.unpack_from("<I", b, o)[0]


def fat_folder(d, path, places=False):
    """The files of a folder of a FAT32 volume ("" is the first): name -> its
    content; `places`: its first cluster and size."""
    b = d.read(0, 512)
    per, start, fats, size = b[13], u16(b, 14), b[16], u32(b, 36)
    data = start + fats * size
    entry = lambda c: u32(d.read(start * 512 + c * 4, 4), 0) & 0xfffffff

    def chain(c, most=1 << 20):
        got = []
        while 2 <= c < 0xffffff8 and len(got) * per * 512 < most:
            got.append(d.read((data + (c - 2) * per) * 512, per * 512))
            c = entry(c)
        return b"".join(got)

    def entries(c):
        long, raw = {}, chain(c)
        for o in range(0, len(raw), 32):
            e = raw[o:o + 32]
            if e[0] == 0:
                break
            if e[0] == 0xe5:
                long = {}
            elif e[11] == 15:
                long[e[0] & 31] = e[1:11] + e[14:26] + e[28:32]
            elif not e[11] & 8:
                name = b"".join(long[k] for k in sorted(long)).decode("utf-16le", "replace").split("\0")[0]
                if not name:
                    a, z = e[:8].decode("latin1").rstrip(), e[8:11].decode("latin1").rstrip()
                    name = (a + "." + z if z else a).lower()
                yield name, u16(e, 20) << 16 | u16(e, 26), u32(e, 28)
                long = {}

    c = u32(b, 44)
    for part in filter(None, path.split("/")):
        c = next(first for name, first, _ in entries(c) if name == part.lower() or name == part)
    return {name: (first, size) if places else chain(first, size + 1)[:size]
            for name, first, size in entries(c) if name.strip(".")}


def ext2_folder(d, path, places=False):
    """The same of an ext2 volume; `places`: where each one's inode is."""
    s = d.read(1024, 1024)
    bs, ipg, isz = 1024 << u32(s, 24), u32(s, 40), u16(s, 88)
    block = lambda b: d.read(b * bs, bs)
    groups = (u32(s, 20) + 1) * bs

    def place(n):
        g, i = divmod(n - 1, ipg)
        return u32(d.read(groups + g * 32 + 8, 4), 0) * bs + i * isz

    def content(n):
        node = d.read(place(n), 128)
        size, got = u32(node, 4), []

        def walk(b, deep):
            if len(got) * bs >= size:
                return
            if deep == 0:
                got.append(block(b) if b else bytes(bs))
            else:
                for x in struct.unpack(f"<{bs // 4}I", block(b) if b else bytes(bs)):
                    walk(x, deep - 1)

        for k, b in enumerate(struct.unpack_from("<15I", node, 40)):
            walk(b, max(0, k - 11))
        return b"".join(got)[:size]

    def entries(n):
        raw, o = content(n), 0
        while o + 8 <= len(raw):
            child, long, name = u32(raw, o), u16(raw, o + 4), raw[o + 6]
            if child:
                yield raw[o + 8:o + 8 + name].decode("utf-8", "replace"), child
            o += max(long, 8)

    n = 2
    for part in path.split("/"):
        n = next(c for name, c in entries(n) if name == part)
    return {name: place(c) if places else content(c) for name, c in entries(n) if places or name.strip(".")}


def states(image, all_writes, start, rnd):
    """Every state the disk may be found in from write `start` on, with a
    name for it."""
    d = Disk(image)
    for w in all_writes[:start]:
        if w:
            d.put(*w)
    turns, turn = [], []
    for w in all_writes[start:] + [None]:
        if w:
            turn += [(w[0] + i // 512, w[1][i:i + 4096]) for i in range(0, len(w[1]), 4096)]
        elif turn:
            turns.append(turn)
            turn = []
    for t, turn in enumerate(turns):
        done_before = dict(d.over)
        for k, w in enumerate(turn):
            d.put(*w)
            yield f"turn {t + 1} of {len(turns)}, {k + 1} of {len(turn)} written", d
        whole = d.over
        few = len(turn) <= 6
        for r in range(2 ** len(turn) if few else 64):
            d.over = dict(done_before)
            for k, w in enumerate(turn):
                if r >> k & 1 if few else rnd.random() < 0.5:
                    d.put(*w)
            yield f"turn {t + 1} of {len(turns)}, some of {len(turn)} written", d
        d.over = whole
