#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Convert an 8x16 BDF font into a flat 256*16-byte glyph table (code points 0-255).

Usage: bdf2bin.py font.bdf out.bin
Missing glyphs stay blank. Glyphs are aligned to the font bounding box.
"""
import sys

src, dst = sys.argv[1], sys.argv[2]
W, H = 8, 16
out = bytearray(256 * H)
fbb_y = 0
enc = None
bbx = None
rows = None
for line in open(src, encoding="ascii"):
    parts = line.split()
    if not parts:
        continue
    key = parts[0]
    if key == "FONTBOUNDINGBOX":
        fbb_y = int(parts[4])
    elif key == "ENCODING":
        enc = int(parts[1])
    elif key == "BBX":
        bbx = list(map(int, parts[1:5]))
    elif key == "BITMAP":
        rows = []
    elif key == "ENDCHAR":
        if enc is not None and 0 <= enc < 256 and rows is not None:
            w, h, x, y = bbx
            top = H - (h + y - fbb_y)
            for i, r in enumerate(rows):
                v = int(r, 16) >> (len(r) * 4 - 8) if len(r) * 4 >= 8 else int(r, 16)
                row = top + i
                if 0 <= row < H:
                    out[enc * H + row] = (v >> x) & 0xFF if x >= 0 else v
        enc, bbx, rows = None, None, None
    elif rows is not None:
        rows.append(key)
open(dst, "wb").write(out)
print(f"wrote {dst}: {len(out)} bytes")
