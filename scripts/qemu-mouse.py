#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Drive the QEMU PS/2 mouse through the monitor socket.

Usage: qemu-mouse.py SOCKET ACTION...
  move:DX,DY    relative move (split into small steps)
  down / up     press / release the left button
  click         down + up
  dblclick      two quick clicks
  wait:SECONDS
"""
import socket, sys, time

s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
buttons = 0

def send(cmd):
    s.sendall((cmd + "\n").encode())
    time.sleep(0.03)

for a in sys.argv[2:]:
    if a.startswith("move:"):
        dx, dy = map(int, a[5:].split(","))
        steps = max(1, max(abs(dx), abs(dy)) // 40)
        for i in range(steps):
            send(f"mouse_move {dx // steps} {dy // steps}")
        rx, ry = dx - dx // steps * steps, dy - dy // steps * steps
        if rx or ry:
            send(f"mouse_move {rx} {ry}")
    elif a == "down":
        buttons = 1; send("mouse_button 1")
    elif a == "up":
        buttons = 0; send("mouse_button 0")
    elif a == "click":
        send("mouse_button 1"); time.sleep(0.15); send("mouse_button 0")
    elif a == "dblclick":
        for _ in range(2):
            send("mouse_button 1"); time.sleep(0.04); send("mouse_button 0"); time.sleep(0.04)
    elif a.startswith("wait:"):
        time.sleep(float(a[5:]))
    time.sleep(0.2)
s.close()
