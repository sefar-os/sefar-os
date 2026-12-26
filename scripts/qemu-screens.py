#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Save QEMU's screen as PNG every few seconds while it runs, through its
monitor socket (QEMU started with -monitor unix:SOCK,server,nowait).
A picture is kept only when the screen changed. Stops when QEMU is gone.
Usage: qemu-screens.py SOCK OUTDIR [INTERVAL_SECONDS]
"""
import hashlib
import os
import re
import socket
import struct
import sys
import time
import zlib

sock_path, out_dir = sys.argv[1], sys.argv[2]
interval = float(sys.argv[3]) if len(sys.argv) > 3 else 20
os.makedirs(out_dir, exist_ok=True)
ppm = os.path.abspath(os.path.join(out_dir, "screen.ppm"))


def to_png(data, path):
    # Header: "P6", width, height, maxval, then one whitespace byte.
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", data)
    w, h, px = int(m.group(1)), int(m.group(2)), data[m.end():]
    raw = b"".join(b"\x00" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))
    with open(path, "wb") as f:
        f.write(png)


def dump():
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(10)
    s.connect(sock_path)
    s.sendall(f"screendump {ppm}\n".encode())
    time.sleep(2)
    s.close()


start = time.time()
seen = False
last = None
n = 0
while True:
    try:
        if os.path.exists(ppm):
            os.remove(ppm)
        dump()
        seen = True
    except OSError:
        if seen or time.time() - start > 300:
            break  # QEMU has exited (or never started)
        time.sleep(2)
        continue
    if os.path.exists(ppm):
        data = open(ppm, "rb").read()
        digest = hashlib.sha256(data).digest()
        if digest != last:
            last = digest
            n += 1
            name = os.path.join(out_dir, f"screen-{n:03d}-{int(time.time() - start):05d}s.png")
            to_png(data, name)
            print(f"qemu-screens: {name}", flush=True)
    time.sleep(interval)
if os.path.exists(ppm):
    os.remove(ppm)
print(f"qemu-screens: {n} pictures in {out_dir}")
