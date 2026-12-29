#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Turn the line icons of the approved design (the <symbol>s of
docs/design/basic-apps/index.html, and those of the glass desktop in
docs/design/liquid-glass/src/icons.js, and those of the Settings pages in
docs/design/settings-pages-2/src/signs.js, and those of the spreadsheet's
drawing in docs/design/sheet/src/page.js) into userspace/gui/src/signs_data.rs:
each a list of strokes through points, in tenths of the 24 x 24 grid.

Usage: make-signs.py [--check]   (--check: is the file up to date?)
"""
import math
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "userspace/gui/src/signs_data.rs")
html = open(os.path.join(ROOT, "docs/design/basic-apps/index.html"), encoding="utf-8").read()


def arc(x0, y0, rx, ry, large, sweep, x1, y1):
    """The points of an SVG arc (its formulas: SVG 2, appendix B.2.4)."""
    dx, dy = (x0 - x1) / 2, (y0 - y1) / 2
    k = max(1.0, math.sqrt(dx * dx / rx / rx + dy * dy / ry / ry))
    rx, ry = rx * k, ry * k
    n = rx * rx * ry * ry - rx * rx * dy * dy - ry * ry * dx * dx
    f = math.sqrt(max(0, n / (rx * rx * dy * dy + ry * ry * dx * dx))) * (1 if large != sweep else -1)
    cx, cy = f * rx * dy / ry, -f * ry * dx / rx
    a = math.atan2((dy - cy) / ry, (dx - cx) / rx)
    b = math.atan2((-dy - cy) / ry, (-dx - cx) / rx)
    if sweep and b < a:
        b += 2 * math.pi
    if not sweep and b > a:
        b -= 2 * math.pi
    mx, my = cx + (x0 + x1) / 2, cy + (y0 + y1) / 2
    steps = max(2, math.ceil(abs(b - a) / (math.pi / 10)))
    return [(mx + rx * math.cos(a + (b - a) * i / steps), my + ry * math.sin(a + (b - a) * i / steps))
            for i in range(1, steps + 1)]


def cubic(a, b, c, d):
    steps = 8
    at = lambda i, t: (1 - t) ** 3 * a[i] + 3 * t * (1 - t) ** 2 * b[i] + 3 * t * t * (1 - t) * c[i] + t ** 3 * d[i]
    return [(at(0, i / steps), at(1, i / steps)) for i in range(1, steps + 1)]


def path(d):
    bend = None  # the last curve's second handle, for S
    words = re.findall(r"[a-zA-Z]|-?(?:\d+\.\d+|\d+|\.\d+)", d)
    lines, i, cmd, x, y = [], 0, "", 0.0, 0.0
    while i < len(words):
        if words[i].isalpha():
            cmd = words[i]
            i += 1
        k, rel = cmd.upper(), cmd.islower()
        if k == "Z":
            lines[-1].append(lines[-1][0])
            x, y = lines[-1][0]
            continue
        n = {"M": 2, "L": 2, "H": 1, "V": 1, "A": 7, "S": 4}[k]
        v = [float(w) for w in words[i:i + n]]
        i += n
        ox, oy = (x, y) if rel else (0, 0)
        if k == "M":
            x, y = ox + v[0], oy + v[1]
            lines.append([(x, y)])
            cmd = "l" if rel else "L"
        elif k == "S":
            one = (2 * x - bend[0], 2 * y - bend[1]) if bend else (x, y)
            two, end = (ox + v[0], oy + v[1]), (ox + v[2], oy + v[3])
            lines[-1] += cubic((x, y), one, two, end)
            x, y = end
            bend = two
            continue
        elif k == "A":
            nx, ny = ox + v[5], oy + v[6]
            lines[-1] += arc(x, y, v[0], v[1], v[3] != 0, v[4] != 0, nx, ny)
            x, y = nx, ny
        else:
            if k == "H":
                x = ox + v[0]
            elif k == "V":
                y = oy + v[0]
            else:
                x, y = ox + v[0], oy + v[1]
            lines[-1].append((x, y))
        bend = None
    return lines


def written(lines):
    return ", ".join("&[" + ", ".join(f"({round(x * 10)}, {round(y * 10)})" for x, y in l) + "]" for l in lines)


out = ["// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.",
       "// SPDX-License-Identifier: MIT OR Apache-2.0", "",
       "// Made by scripts/make-signs.py from docs/design/basic-apps/index.html",
       "// and docs/design/liquid-glass/src/icons.js.",
       "// Do not edit.", "use super::Sign;", "",
       "/// A line's width, then its strokes, in tenths of a 24 x 24 grid.",
       "pub(super) type Strokes = (i32, &'static [&'static [(i16, i16)]]);", "",
       "#[rustfmt::skip]", "pub(super) fn strokes(s: Sign) -> Strokes {", "    match s {"]
names = []
for name, body in re.findall(r'<symbol id="i-(\w+)" viewBox="0 0 24 24">(.*?)</symbol>', html):
    lines, width = [], 17
    for tag, attrs in re.findall(r"<(\w+) ([^>]*?)/?>", body):
        a = dict(re.findall(r'([\w-]+)="([^"]*)"', attrs))
        width = round(float(a.get("stroke-width", width / 10)) * 10)
        if tag == "path":
            lines += path(a["d"])
        elif tag == "circle":
            cx, cy, r = (float(a[k]) for k in ("cx", "cy", "r"))
            lines += path(f"M{cx - r} {cy}A{r} {r} 0 0 1 {cx + r} {cy}A{r} {r} 0 0 1 {cx - r} {cy}")
        else:
            x, y, w, h, r = (float(a[k]) for k in ("x", "y", "width", "height", "rx"))
            lines += path(f"M{x + r} {y}H{x + w - r}A{r} {r} 0 0 1 {x + w} {y + r}V{y + h - r}"
                          f"A{r} {r} 0 0 1 {x + w - r} {y + h}H{x + r}A{r} {r} 0 0 1 {x} {y + h - r}"
                          f"V{y + r}A{r} {r} 0 0 1 {x + r} {y}")
    names.append(name)
    out.append(f"        Sign::{name.capitalize()} => ({width}, &[{written(lines)}]),")
# The glass desktop's own, under the names the code gives them.
GLASS = dict(close="Close", min="Min", unmax="Unmax", out="LogOut", cons="Console", warn="Warn", chev="Chevron", max="Max", back="Left", fwd="Right",
             re="Restart", home="Home", desk="Desk", doc="Doc", down="Down", music="Music", pic="Picture",
             film="Film", drive="Drive", usb="Usb", sort="Sort", grid="Grid", list="List", power="Power",
             lock="Lock", bell="Bell", box="Box", seal="Seal", eject="Eject", globe="Globe", eye="Eye", go="Go", sun="Sun", wifi="Wifi", vol="Volume", net="Net", folder="Folder")
glass = open(os.path.join(ROOT, "docs/design/liquid-glass/src/icons.js"), encoding="utf-8").read()
# The Settings pages': only the names above.
glass += open(os.path.join(ROOT, "docs/design/settings-pages-2/src/signs.js"), encoding="utf-8").read()
for name, d in re.findall(r"(\w+):'(M[^']*)'", glass):
    if name in GLASS:
        names.append(GLASS[name])
        out.append(f"        Sign::{GLASS[name]} => (18, &[{written(path(d))}]),")
# The spreadsheet's.
SHEET = dict(start="Start", mid="Middle", end="End", merge="Merge", wrap="Wrap", edge="Borders", fill="Fill",
             sum="Sum", chart="Chart", filter="Filter", dn="ToDown", up="ToUp")
sheet = open(os.path.join(ROOT, "docs/design/sheet/src/page.js"), encoding="utf-8").read()
for name, d in re.findall(r"(\w+):'(M[^']*)'", sheet):
    if name in SHEET:
        names.append(SHEET[name])
        out.append(f"        Sign::{SHEET[name]} => (18, &[{written(path(d))}]),")
out += ["    }", "}", ""]
text = "\n".join(out)
if "--check" in sys.argv:
    sys.exit(0 if open(OUT, encoding="utf-8").read() == text else "signs_data.rs is not up to date")
open(OUT, "w", encoding="utf-8").write(text)
print(" ".join(names))
