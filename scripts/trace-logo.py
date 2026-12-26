#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Trace the Sefar OS logo (the M of docs/design/mockups/logo.jpg) into the
outlines and colours that userspace/gui/src/logo.rs draws.

    python3 -I scripts/trace-logo.py docs/design/mockups/logo.jpg [--preview DIR]

The picture is the M in blue and cyan pieces on a dark navy ground, with the
name below it. Each piece is found as a connected area of non-navy pixels,
its edge is followed at sub-pixel precision (marching squares over a lightly
blurred mask) and simplified to a polygon in design units (1000 across the
logo). Its colour is fitted as a plane per channel (a + b u + c v) and kept
between the 2nd and 98th percentile of what the picture holds. The Rust
tables are printed; with --preview, DIR gets compare.png (picture and traced
logo side by side) and small.png (the logo at 20, 32, 48 and 96 pixels).
"""
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from collections import deque

GROUND = (0x0F, 0x17, 0x24)  # the navy around the M
AREA = (240, 200, 790, 640)  # where the M is in the 1024 x 1024 picture
GRID = 1000  # design units across the logo
NAMES = ("UPPER_LEFT", "STROKE", "LOWER_LEFT", "LOWER_RIGHT")


def to_bmp(src, tmp):
    """The picture as an uncompressed BMP (sips on macOS, else ImageMagick)."""
    out = os.path.join(tmp, "logo.bmp")
    if shutil.which("sips"):
        subprocess.run(["sips", "-s", "format", "bmp", src, "--out", out], check=True, capture_output=True)
    else:
        subprocess.run(["convert", src, "-type", "TrueColor", "BMP3:" + out], check=True)
    return out


def load_bmp(path):
    b = open(path, "rb").read()
    off = struct.unpack_from("<I", b, 10)[0]
    w, h = struct.unpack_from("<ii", b, 18)
    bpp = struct.unpack_from("<H", b, 28)[0] // 8
    row = (w * bpp + 3) & ~3
    flip = h > 0
    w, h = abs(w), abs(h)
    px = []
    for y in range(h):
        base = off + ((h - 1 - y) if flip else y) * row
        px.append([(b[base + x * bpp + 2], b[base + x * bpp + 1], b[base + x * bpp]) for x in range(w)])
    return px


def pieces(px):
    """Connected areas (4-neighbours) of pixels clearly unlike the ground."""
    x0, y0, x1, y1 = AREA
    mask = set()
    for y in range(y0, y1):
        for x in range(x0, x1):
            if max(abs(a - g) for a, g in zip(px[y][x], GROUND)) > 40:
                mask.add((x, y))
    seen, found = set(), []
    for p in mask:
        if p in seen:
            continue
        seen.add(p)
        todo, comp = deque([p]), []
        while todo:
            x, y = todo.popleft()
            comp.append((x, y))
            for n in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
                if n in mask and n not in seen:
                    seen.add(n)
                    todo.append(n)
        if len(comp) > 300:
            found.append(comp)
    # Top row first, then left to right.
    found.sort(key=lambda c: (min(p[1] for p in c) // 60, min(p[0] for p in c)))
    return found


def blur(f, w, h):
    """Two 3-tap box blurs each way: close to a small Gaussian."""
    for _ in range(2):
        g = [[(f[y][max(x - 1, 0)] + f[y][x] + f[y][min(x + 1, w - 1)]) / 3 for x in range(w)] for y in range(h)]
        f = [[(g[max(y - 1, 0)][x] + g[y][x] + g[min(y + 1, h - 1)][x]) / 3 for x in range(w)] for y in range(h)]
    return f


def outline(f, w, h):
    """The longest closed edge of f at 0.5 (marching squares)."""

    def v(x, y):
        return f[y][x] if 0 <= x < w and 0 <= y < h else 0.0

    def point(key):
        kind, x, y = key
        a, b = (v(x, y), v(x + 1, y)) if kind == "h" else (v(x, y), v(x, y + 1))
        t = (0.5 - a) / (b - a)
        return (x + t, y) if kind == "h" else (x, y + t)

    links = {}
    cases = {1: [("l", "t")], 2: [("t", "r")], 3: [("l", "r")], 4: [("r", "b")], 6: [("t", "b")],
             7: [("l", "b")], 8: [("b", "l")], 9: [("b", "t")], 11: [("b", "r")], 12: [("r", "l")],
             13: [("r", "t")], 14: [("t", "l")]}
    for y in range(-1, h):
        for x in range(-1, w):
            corners = (v(x, y), v(x + 1, y), v(x + 1, y + 1), v(x, y + 1))
            idx = sum(1 << i for i, c in enumerate(corners) if c >= 0.5)
            if idx in (0, 15):
                continue
            edge = {"t": ("h", x, y), "r": ("v", x + 1, y), "b": ("h", x, y + 1), "l": ("v", x, y)}
            if idx in (5, 10):  # saddle: decided by the cell's centre
                inside = sum(corners) / 4 >= 0.5
                if idx == 5:
                    segs = [("l", "t"), ("r", "b")] if inside else [("l", "b"), ("t", "r")]
                else:
                    segs = [("t", "r"), ("b", "l")] if inside else [("t", "l"), ("b", "r")]
            else:
                segs = cases[idx]
            for a, b in segs:
                links.setdefault(edge[a], []).append(edge[b])
                links.setdefault(edge[b], []).append(edge[a])
    loops, used = [], set()
    for start in links:
        if start in used:
            continue
        used.add(start)
        loop, prev, cur = [start], None, start
        while True:
            nxt = [k for k in links[cur] if k != prev]
            if not nxt or nxt[0] == start or nxt[0] in used:
                break
            used.add(nxt[0])
            loop.append(nxt[0])
            prev, cur = cur, nxt[0]
        loops.append([point(k) for k in loop])
    return max(loops, key=lambda l: abs(area(l)))


def area(poly):
    return sum(poly[i - 1][0] * poly[i][1] - poly[i][0] * poly[i - 1][1] for i in range(len(poly))) / 2


def simplify(pts, eps):
    """Ramer-Douglas-Peucker on an open run of points."""
    if len(pts) < 3:
        return pts
    (x0, y0), (x1, y1) = pts[0], pts[-1]
    n = math.hypot(x1 - x0, y1 - y0) or 1e-9
    far, at = max((abs((y1 - y0) * (x - x0) - (x1 - x0) * (y - y0)) / n, i) for i, (x, y) in enumerate(pts[1:-1], 1))
    if far <= eps:
        return [pts[0], pts[-1]]
    return simplify(pts[: at + 1], eps)[:-1] + simplify(pts[at:], eps)


def polygon(comp, box):
    """A piece's outline in design units, its straight sides on the box."""
    bx, by, size, height = box
    cx0, cy0 = min(p[0] for p in comp) - 3, min(p[1] for p in comp) - 3
    cw, ch = max(p[0] for p in comp) - cx0 + 4, max(p[1] for p in comp) - cy0 + 4
    f = [[0.0] * cw for _ in range(ch)]
    for x, y in comp:
        f[y - cy0][x - cx0] = 1.0
    loop = outline(blur(f, cw, ch), cw, ch)
    far = max(range(len(loop)), key=lambda i: (loop[i][0] - loop[0][0]) ** 2 + (loop[i][1] - loop[0][1]) ** 2)
    pts = simplify(loop[: far + 1], 0.7)[:-1] + simplify(loop[far:] + [loop[0]], 0.7)[:-1]
    if area(pts) < 0:
        pts.reverse()

    def unit(x, y):
        u = round((x + cx0 + 0.5 - bx) * GRID / size)
        v = round((y + cy0 + 0.5 - by) * GRID / size)
        # Snap to the box: its sides are straight in the picture.
        u = 0 if u <= 8 else GRID if u >= GRID - 8 else u
        v = 0 if v <= 8 else height if v >= height - 8 else v
        return (u, v)

    out = []
    for p in (unit(x, y) for x, y in pts):
        if not out or out[-1] != p:
            out.append(p)
    if len(out) > 1 and out[0] == out[-1]:
        out.pop()
    # Drop the middle point of three on the same side of the box.
    i = 0
    while i < len(out) and len(out) > 3:
        a, b, c = out[i - 1], out[i], out[(i + 1) % len(out)]
        if any(a[k] == b[k] == c[k] == edge for k, edge in ((0, 0), (0, GRID), (1, 0), (1, height))):
            out.pop(i)
            i = 0
        else:
            i += 1
    return out


def paint(px, comp, box):
    """Colour plane per channel (tenths) and the range seen inside."""
    bx, by, size, _ = box
    cs = set(comp)
    inside = [(x, y) for x, y in comp if all((x + dx, y + dy) in cs for dx in (-3, 0, 3) for dy in (-3, 0, 3))]
    s = [[0.0] * 3 for _ in range(3)]
    t = [[0.0] * 3 for _ in range(3)]
    for x, y in inside:
        vec = (1.0, (x + 0.5 - bx) / size, (y + 0.5 - by) / size)
        for i in range(3):
            for j in range(3):
                s[i][j] += vec[i] * vec[j]
            for k in range(3):
                t[k][i] += vec[i] * px[y][x][k]
    plane = [solve3(s, t[k]) for k in range(3)]
    ranges = []
    for k in range(3):
        vals = sorted(px[y][x][k] for x, y in inside)
        ranges.append((vals[len(vals) * 2 // 100], vals[len(vals) * 98 // 100]))
    return plane, ranges


def solve3(a, b):
    m = [a[i][:] + [b[i]] for i in range(3)]
    for i in range(3):
        p = max(range(i, 3), key=lambda r: abs(m[r][i]))
        m[i], m[p] = m[p], m[i]
        for r in range(3):
            if r != i:
                k = m[r][i] / m[i][i]
                for c in range(i, 4):
                    m[r][c] -= k * m[i][c]
    return [m[i][3] / m[i][i] for i in range(3)]


def render(polys, paints, height, size, pad):
    """The traced logo, 4 x 4 samples per pixel like gui's shapes."""
    k = size / GRID
    w, h = size + 2 * pad, math.ceil(height * k) + 2 * pad
    img = [[GROUND] * w for _ in range(h)]
    for poly, (plane, ranges) in zip(polys, paints):
        pts = [(x * k + pad, y * k + pad) for x, y in poly]
        cover = {}
        for row in range(int(min(p[1] for p in pts)), int(max(p[1] for p in pts)) + 1):
            for sy in range(4):
                yy = row + (sy + 0.5) / 4
                xs = sorted(xa + (yy - ya) * (xb - xa) / (yb - ya)
                            for (xa, ya), (xb, yb) in zip(pts, pts[1:] + pts[:1]) if (ya <= yy < yb) or (yb <= yy < ya))
                for a, b in zip(xs[::2], xs[1::2]):
                    for s in range(math.ceil(a * 4 - 0.5), math.ceil(b * 4 - 0.5)):
                        cover[(s // 4, row)] = cover.get((s // 4, row), 0) + 1
        for (x, y), n in cover.items():
            if 0 <= x < w and 0 <= y < h:
                u, v = (x + 0.5 - pad) / k / GRID, (y + 0.5 - pad) / k / GRID
                col = [min(max(round(a + b * u + c * v), lo), hi) for (a, b, c), (lo, hi) in zip(plane, ranges)]
                img[y][x] = tuple(round(o + (c - o) * min(n, 16) / 16) for o, c in zip(img[y][x], col))
    return img


def write_png(path, img):
    h, w = len(img), len(img[0])
    raw = b"".join(b"\x00" + bytes(c for p in row for c in p) for row in img)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def main():
    args = sys.argv[1:]
    preview = None
    if "--preview" in args:
        i = args.index("--preview")
        preview = args[i + 1]
        del args[i: i + 2]
    if len(args) != 1:
        sys.exit(__doc__)
    with tempfile.TemporaryDirectory() as tmp:
        px = load_bmp(to_bmp(args[0], tmp))
    found = pieces(px)
    if len(found) != len(NAMES):
        sys.exit(f"expected {len(NAMES)} pieces, found {len(found)}")
    every = [p for c in found for p in c]
    bx, by = min(p[0] for p in every), min(p[1] for p in every)
    size = max(p[0] for p in every) + 1 - bx
    height = round((max(p[1] for p in every) + 1 - by) * GRID / size)
    box = (bx, by, size, height)
    polys = [polygon(c, box) for c in found]
    paints = [paint(px, c, box) for c in found]

    print(f"// Traced by scripts/trace-logo.py from {args[0]}: {GRID} x {height} units.")
    for name, poly in zip(NAMES, polys):
        print(f"const {name}: [(i16, i16); {len(poly)}] = [" + ", ".join(f"({u}, {v})" for u, v in poly) + "];")
    for name, (plane, ranges) in zip(NAMES, paints):
        vals = [round(x * 10) for row in plane for x in row] + [x for r in ranges for x in r]
        print(f"// {name}: paint({vals})")

    if preview:
        os.makedirs(preview, exist_ok=True)
        pad = 20
        picture = [px[y][bx - pad: bx + size + pad] for y in range(by - pad, by + round(height * size / GRID) + pad)]
        traced = render(polys, paints, height, size, pad)
        write_png(os.path.join(preview, "compare.png"),
                  [a + [GROUND] * 10 + b for a, b in zip(picture, traced)])
        smalls = [render(polys, paints, height, s, 6) for s in (20, 32, 48, 96)]
        rows = max(len(i) for i in smalls)
        write_png(os.path.join(preview, "small.png"),
                  [sum(((i[y] if y < len(i) else [GROUND] * len(i[0])) + [GROUND] * 8 for i in smalls), [])
                   for y in range(rows)])


if __name__ == "__main__":
    main()
