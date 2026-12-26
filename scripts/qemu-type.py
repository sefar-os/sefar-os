#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Type text into a running QEMU through its monitor socket (sendkey).

Usage: qemu-type.py SOCKET "text\\n" ...   (each argument is typed in order)
"""
import socket, sys, time

KEYS = {' ': 'spc', '\n': 'ret', '-': 'minus', '=': 'equal', '/': 'slash', '.': 'dot',
        ',': 'comma', ';': 'semicolon', "'": 'apostrophe', '\\': 'backslash', '[': 'bracket_left',
        ']': 'bracket_right', '`': 'grave_accent', '\t': 'tab'}
SHIFTED = {'>': 'dot', '<': 'comma', '|': 'backslash', '"': 'apostrophe', '_': 'minus', '+': 'equal',
           ':': 'semicolon', '?': 'slash', '!': '1', '@': '2', '#': '3', '$': '4', '%': '5',
           '^': '6', '&': '7', '*': '8', '(': '9', ')': '0', '{': 'bracket_left', '}': 'bracket_right',
           '~': 'grave_accent'}

def key(c):
    if c in KEYS: return KEYS[c]
    if c in SHIFTED: return 'shift-' + SHIFTED[c]
    if c.isupper(): return 'shift-' + c.lower()
    return c

s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
for text in sys.argv[2:]:
    for c in text:
        s.sendall(f"sendkey {key(c)}\n".encode())
        time.sleep(0.04)
    time.sleep(1.0)
s.close()
