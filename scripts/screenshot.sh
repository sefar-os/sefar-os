#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Boot the ISO headless, wait, and save the screen as PNG (default build/screen.png).
# Arguments after OUT go to QEMU.
set -euo pipefail
ISO="$1"; OUT="${2:-build/screen.png}"; WAIT="${WAIT:-8}"
SOCK="build/qemu-monitor.sock"
rm -f "$SOCK"
./scripts/run-qemu.sh "$ISO" "${@:3}" -display none -monitor "unix:$SOCK,server,nowait" > build/screenshot-serial.log 2>&1 &
PID=$!
sleep "$WAIT"
printf 'screendump build/screen.ppm\n' | nc -U "$SOCK" -w 2 > /dev/null || true
sleep 1
kill "$PID" 2>/dev/null; wait "$PID" 2>/dev/null || true
python3 -I - build/screen.ppm "$OUT" <<'PY'
import sys, zlib, struct
data = open(sys.argv[1], 'rb').read()
# Header: "P6", width, height, maxval, then exactly one whitespace byte.
# (split() would also eat pixel bytes that look like whitespace.)
import re
m = re.match(rb'P6\s+(\d+)\s+(\d+)\s+\d+\s', data)
w, h, px = int(m.group(1)), int(m.group(2)), data[m.end():]
raw = b''.join(b'\x00' + px[y*w*3:(y+1)*w*3] for y in range(h))
def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw, 6)) + chunk(b'IEND', b'')
open(sys.argv[2], 'wb').write(png)
print(f"screenshot {w}x{h} -> {sys.argv[2]}")
PY
