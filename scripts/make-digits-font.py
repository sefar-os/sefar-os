#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Build the large digits (userspace/gui/fonts/digits.font), which
`Canvas::digits` draws at any size: the calculator's numbers and signs.

Readex Pro (SIL Open Font License, userspace/gui/fonts/OFL.txt), rasterised
once at PX pixels by the same code as the desktop's font; the drawing
averages it down. Run once; the output is committed. fontTools as for
make-ui-font.py:

    PYTHON scripts/make-digits-font.py FONT.ttf

File format (little-endian): "SFD1", u8 px, u8 pixels above the baseline of
a digit, u8 glyph count, u8 0; then per glyph, sorted: u32 code point,
u16 advance (1/4 px), i8 left, i8 top (above the baseline), u8 w, u8 h,
u32 offset of its w*h alpha bytes from the file's start (14 bytes).
"""
import importlib.util
import os
import struct
import sys

from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "../userspace/gui/fonts/digits.font")
PX = 104
CHARS = "0123456789.,%C±÷×−+=-e "

spec = importlib.util.spec_from_file_location("ui_font", os.path.join(HERE, "make-ui-font.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def main():
    font = instancer.instantiateVariableFont(TTFont(sys.argv[1]), {"wght": 400, "HEXP": 0})
    scale = PX / font["head"].unitsPerEm
    cmap, shapes, hm = font.getBestCmap(), font.getGlyphSet(), font["hmtx"]
    glyphs = []
    for cp in sorted(map(ord, CHARS)):
        pen = ui.FlatPen(shapes)
        shapes[cmap[cp]].draw(pen)
        glyphs.append((cp, round(hm[cmap[cp]][0] * scale * 4), *ui.raster(pen.contours, scale)))
    height = next(g[3] for g in glyphs if g[0] == ord("1"))
    head = b"SFD1" + bytes([PX, height, len(glyphs), 0])
    at = len(head) + 14 * len(glyphs)
    blob = b""
    for cp, adv, left, top, w, h, data in glyphs:
        head += struct.pack("<IHbbBBI", cp, adv, left, top, w, h, at + len(blob))
        blob += data
    with open(OUT, "wb") as f:
        f.write(head + blob)
    print(f"{len(glyphs)} glyphs, {len(head) + len(blob)} bytes, digits {height} px high")


main()
