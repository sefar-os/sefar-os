#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Drive my own QEMU through its monitor socket.

usage: drive.py SOCKET ACTION...
actions: at:X,Y  click  dbl  key:NAME  type:TEXT  shot:PATH  wait:S
type: sends each character with QEMU sendkey (US layout).
"""
import socket
import sys
import time

KEYS = {".": "dot", "/": "slash", ":": "shift-semicolon", "-": "minus",
        "_": "shift-minus", "?": "shift-slash", "=": "equal", "&": "shift-7",
        " ": "spc", ",": "comma", ";": "semicolon", ">": "shift-dot",
        "<": "shift-comma", "|": "shift-backslash"}

s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])


def send(cmd, pause=0.03):
    s.sendall((cmd + "\n").encode())
    time.sleep(pause)


def key_name(ch):
    if ch in KEYS:
        return KEYS[ch]
    if ch.isdigit() or ("a" <= ch <= "z"):
        return ch
    if "A" <= ch <= "Z":
        return "shift-" + ch.lower()
    raise SystemExit(f"no key for {ch!r}")


for a in sys.argv[2:]:
    if a.startswith("at:"):
        x, y = map(int, a[3:].split(","))
        for _ in range(30):
            send("mouse_move -100 -100")
        while x > 0 or y > 0:
            dx, dy = min(x, 20), min(y, 20)
            send(f"mouse_move {dx} {dy}")
            x, y = x - dx, y - dy
    elif a == "click":
        send("mouse_button 1", 0.15)
        send("mouse_button 0")
    elif a == "dbl":
        for _ in range(2):
            send("mouse_button 1", 0.05)
            send("mouse_button 0", 0.05)
    elif a.startswith("key:"):
        send(f"sendkey {a[4:]}", 0.15)
    elif a.startswith("type:"):
        for ch in a[5:]:
            send(f"sendkey {key_name(ch)}", 0.2)
    elif a.startswith("shot:"):
        send(f"screendump {a[5:]} -f png", 1.0)
    elif a.startswith("wait:"):
        time.sleep(float(a[5:]))
    time.sleep(0.2)
s.close()
