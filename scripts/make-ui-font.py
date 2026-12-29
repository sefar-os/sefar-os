#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Build the desktop's UI font atlas (userspace/gui/fonts/ui.font).

Reads Readex Pro (SIL Open Font License, see userspace/gui/fonts/OFL.txt),
picks the Latin and Arabic glyphs the desktop uses, including the Arabic
joining forms (initial, medial, final) and the lam-alef ligatures from the
font's GSUB table, and rasterises them with 8x8 anti-aliasing.

Run once; the output is committed, so building the OS needs neither the font
nor fontTools:

    python3 -m venv build/venv && build/venv/bin/pip install fonttools
    build/venv/bin/python scripts/make-ui-font.py build/font/ReadexPro.ttf

File format (little-endian):
    "OOF1", u8 faces
    per face: u8 px, u8 ascent, u8 descent, u8 line height, u32 glyph count,
              then per glyph (sorted by key): u32 key, u8 advance (1/4 px),
              i8 left, i8 top (pixels above the baseline), u8 w, u8 h,
              u8 0, u32 offset (14 bytes) of the w*h alpha bytes from the file start
    key = code point | form << 21  (form: 0 isolated, 1 initial, 2 medial,
          3 final); lam-alef ligatures use 0x1F0000 + alef code point.
"""
import struct
import sys

from fontTools.pens.basePen import BasePen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

OUT = "userspace/gui/fonts/ui.font"
# (pixel size, weight, Latin only?): body, strong, title, small, the lock
# screen clock (digits only), heading.
FACES = [(15, 450, False), (15, 600, False), (24, 600, False), (12, 450, False), (96, 250, "clock"), (19, 600, False)]
CLOCK = [ord(c) for c in " 0123456789:"]
# With what a French keyboard types: £ ¤ § ¨ ° ² µ €, and the letters with accents.
LATIN = list(range(0x20, 0x7F)) + [0xA3, 0xA4, 0xA7, 0xA8, 0xB0, 0xB2, 0xB5, 0x20AC] + sorted(set(range(0xC0, 0x100)) - {0xD7}) + [0xAB, 0xB7, 0xBB, 0xD7, 0x2014, 0x201C, 0x201D, 0x2022, 0x2026, 0x2190, 0x2192, 0x2212]
# What documents of other programs hold: French quotes and œ, the space that
# does not break a line, ± © ® ª º ¹ ³ ¼ ½ ¾ ‰ ≈ ≠ ≤ ≥ ∞ and the like.
LATIN += [0xA0, 0xA1, 0xA2, 0xA5, 0xA9, 0xAA, 0xAE, 0xB1, 0xB3, 0xB4, 0xB6, 0xB9, 0xBA, 0xBC, 0xBD, 0xBE, 0xBF, 0x152, 0x153, 0x178, 0x2013, 0x2018, 0x2019, 0x201A, 0x201E, 0x2030, 0x2033, 0x2039, 0x203A, 0x221E, 0x2248, 0x2260, 0x2264, 0x2265]
ARABIC = (
    list(range(0x621, 0x63B))
    + list(range(0x640, 0x64B))
    + list(range(0x660, 0x66A))
    + [0x60C, 0x61B, 0x61F, 0x66A, 0x66B, 0x66C, 0x671, 0x6A4]
)
LAM = 0x644
ALEFS = [0x622, 0x623, 0x625, 0x627]
# Drawn here, in thousandths of the size: a box for a letter the font lacks,
# and a line break (as a field shows it).
DRAWN = {
    0xFFFD: (640, [[(80, 0), (560, 0), (560, 700), (80, 700)], [(145, 65), (145, 635), (495, 635), (495, 65)]]),
    0x21B5: (800, [[(60, 240), (300, 440), (300, 280), (640, 280), (640, 640), (720, 640), (720, 200), (300, 200), (300, 40)]]),
}
SS = 8  # samples per pixel in each direction


class FlatPen(BasePen):
    """Collect contours as lists of points, flattening curves."""

    def __init__(self, glyphset):
        super().__init__(glyphset)
        self.contours, self.cur = [], []

    def _moveTo(self, p):
        self.cur = [p]

    def _lineTo(self, p):
        self.cur.append(p)

    def _curveToOne(self, p1, p2, p3):
        p0 = self.cur[-1]
        for i in range(1, 9):
            t = i / 8
            u = 1 - t
            self.cur.append(
                tuple(
                    u**3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t**3 * d
                    for a, b, c, d in zip(p0, p1, p2, p3)
                )
            )

    def _qCurveToOne(self, p1, p2):
        p0 = self.cur[-1]
        for i in range(1, 7):
            t = i / 6
            u = 1 - t
            self.cur.append(
                tuple(u * u * a + 2 * u * t * b + t * t * c for a, b, c in zip(p0, p1, p2))
            )

    def _closePath(self):
        if len(self.cur) > 2:
            self.contours.append(self.cur)
        self.cur = []

    _endPath = _closePath


def raster(contours, scale):
    """Anti-aliased bitmap: (left, top, w, h, alpha bytes)."""
    pts = [(x * scale, -y * scale) for c in contours for x, y in c]
    if not pts:
        return 0, 0, 0, 0, b""
    x0 = int(min(p[0] for p in pts)) - 1
    y0 = int(min(p[1] for p in pts)) - 1
    x1 = int(max(p[0] for p in pts)) + 2
    y1 = int(max(p[1] for p in pts)) + 2
    w, h = x1 - x0, y1 - y0
    cov = [0] * (w * h)
    edges = []
    for c in contours:
        sc = [((x * scale - x0) * SS, (-y * scale - y0) * SS) for x, y in c]
        for i in range(len(sc)):
            a, b = sc[i], sc[(i + 1) % len(sc)]
            if a[1] != b[1]:
                edges.append((a, b))
    for sy in range(h * SS):
        yc = sy + 0.5
        xs = []
        for (ax, ay), (bx, by) in edges:
            if (ay <= yc < by) or (by <= yc < ay):
                x = ax + (yc - ay) * (bx - ax) / (by - ay)
                xs.append((x, 1 if by > ay else -1))
        xs.sort()
        wind = 0
        row = (sy // SS) * w
        for i in range(len(xs) - 1):
            wind += xs[i][1]
            if wind != 0:
                a = max(0, int(xs[i][0] + 0.5))
                b = min(w * SS, int(xs[i + 1][0] + 0.5))
                for sx in range(a, b):
                    cov[row + sx // SS] += 1
    alpha = bytes(min(255, v * 255 // (SS * SS)) for v in cov)
    # Trim empty rows and columns.
    rows = [r for r in range(h) if any(alpha[r * w : (r + 1) * w])]
    cols = [x for x in range(w) if any(alpha[r * w + x] for r in range(h))]
    if not rows:
        return 0, 0, 0, 0, b""
    r0, r1, c0, c1 = rows[0], rows[-1] + 1, cols[0], cols[-1] + 1
    data = b"".join(alpha[r * w + c0 : r * w + c1] for r in range(r0, r1))
    return x0 + c0, -(y0 + r0), c1 - c0, r1 - r0, data


def lookups(gsub, tags):
    """Indices of GSUB lookups used by `tags` for the Arabic script."""
    feats = gsub.FeatureList.FeatureRecord
    out = set()
    for sr in gsub.ScriptList.ScriptRecord:
        if sr.ScriptTag != "arab":
            continue
        langs = [sr.Script.DefaultLangSys] + [l.LangSys for l in sr.Script.LangSysRecord]
        for ls in langs:
            if ls is None:
                continue
            for fi in ls.FeatureIndex:
                if feats[fi].FeatureTag in tags:
                    out.update(feats[fi].Feature.LookupListIndex)
    return sorted(out)


def subtables(lk):
    for st in lk.SubTable:
        yield st.ExtSubTable if lk.LookupType == 7 else st


def single_map(gsub, tag):
    m = {}
    for i in lookups(gsub, {tag}):
        for st in subtables(gsub.LookupList.Lookup[i]):
            if hasattr(st, "mapping"):
                for k, v in st.mapping.items():
                    m.setdefault(k, v)
    return m


def ligatures(gsub):
    m = {}
    for i in lookups(gsub, {"rlig", "liga", "calt"}):
        for st in subtables(gsub.LookupList.Lookup[i]):
            if hasattr(st, "ligatures"):
                for first, ligs in st.ligatures.items():
                    for lg in ligs:
                        m.setdefault((first, tuple(lg.Component)), lg.LigGlyph)
    return m


def face(path, px, wght, only=False):
    font = TTFont(path)
    font = instancer.instantiateVariableFont(font, {"wght": wght, "HEXP": 0})
    upem = font["head"].unitsPerEm
    scale = px / upem
    cmap = font.getBestCmap()
    gsub = font["GSUB"].table
    forms = {1: single_map(gsub, "init"), 2: single_map(gsub, "medi"), 3: single_map(gsub, "fina")}
    ligs = ligatures(gsub)
    gs = font.getGlyphSet()
    hm = font["hmtx"]

    want = {}
    if only == "clock":
        for cp in CLOCK:
            want[cp] = cmap[cp]
        want[ord("?")] = cmap[ord("?")]
    for cp in ([] if only else LATIN + ARABIC):
        if cp in cmap:
            want[cp] = cmap[cp]
    for cp in [] if only else ARABIC:
        if cp not in cmap:
            continue
        for f, m in forms.items():
            if cmap[cp] in m:
                want[cp | f << 21] = m[cmap[cp]]
    lam = cmap[LAM]
    for a in [] if only else ALEFS:
        if a not in cmap:
            continue
        alef_f = forms[3].get(cmap[a], cmap[a])
        for lam_form, out_form in ((forms[1].get(lam), 0), (forms[2].get(lam), 3)):
            for comp in (alef_f, cmap[a]):
                g = ligs.get((lam_form, (comp,)))
                if g:
                    want[(0x1F0000 + a) | out_form << 21] = g
                    break

    glyphs = []
    for key, name in sorted(want.items()):
        pen = FlatPen(gs)
        gs[name].draw(pen)
        left, top, w, h, data = raster(pen.contours, scale)
        adv = round(hm[name][0] * scale * 4)  # quarter pixels
        glyphs.append((key, adv, left, top, w, h, data))
    for key, (adv, contours) in ({} if only else DRAWN).items():
        glyphs.append((key, round(adv * px / 250), *raster(contours, px / 1000)))
    glyphs.sort()
    hh = font["hhea"]
    asc = round(hh.ascent * scale)
    desc = round(-hh.descent * scale)
    return px, asc, desc, asc + desc + 2, glyphs


def main():
    src = sys.argv[1] if len(sys.argv) > 1 else "build/font/ReadexPro.ttf"
    levels = (115, 130, 150) if "--desktop" in sys.argv else (100,)
    target = "userspace/desktop/src/reading.font" if "--desktop" in sys.argv else OUT
    faces = [face(src, (px * level + 50) // 100, w, o)
             for level in levels for px, w, o in (FACES[:4] if level != 100 else FACES)]
    head = bytearray(b"OOF1" + bytes([len(faces)]))
    table_size = sum(8 + 14 * len(f[4]) for f in faces)
    blob = bytearray()
    base = len(head) + table_size
    for px, asc, desc, line, glyphs in faces:
        head += struct.pack("<BBBBI", px, asc, desc, line, len(glyphs))
        for key, adv, left, top, w, h, data in glyphs:
            head += struct.pack(
                "<IBbbBBBI", key, min(adv, 255), left, top, w, h, 0, base + len(blob)
            )
            blob += data
    with open(target, "wb") as f:
        f.write(head + blob)
    print(f"{target}: {len(faces)} faces, {sum(len(f[4]) for f in faces)} glyphs, {len(head) + len(blob)} bytes")


if __name__ == "__main__":
    main()
