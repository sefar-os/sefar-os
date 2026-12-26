#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""USB hubs, devices plugged in and out while running, and HID devices in
report protocol (ADR 0030), in QEMU.

At boot: a hub on root port 1 with a keyboard behind it (port 1.2), and a
tablet (absolute pointer, report protocol) on port 2. While running, a
keyboard is plugged into root port 3 and into the hub (port 1.3), and a USB
drive into port 4, then all are pulled out again.

QEMU's xHCI numbers its USB 3 ports first (1-4) and its USB 2 ports after
them (5-8): QEMU's USB 2 port 1 is the controller's port 5, and the kernel
names ports as the controller numbers them.

Usage: test-usb-hotplug.py ISO  (console mode)
"""
import os
import re
import socket
import subprocess
import sys
import tempfile
import time

iso = sys.argv[1]
spare = "build/usb-hotplug-disk.img"
# An ordinary FAT32 USB drive (not an Sefar OS save volume), with two files.
if os.path.exists(spare):
    os.remove(spare)
subprocess.run(["mkfs.fat", "-F", "32", "-n", "PHOTOS", "-C", spare, "65536"], check=True,
               stdout=subprocess.DEVNULL)
note = os.path.join(tempfile.mkdtemp(), "HELLO.TXT")
open(note, "w").write("hello from a USB drive\n")
subprocess.run(["mcopy", "-i", spare, note, "::HELLO.TXT"], check=True)
subprocess.run(["mmd", "-i", spare, "::TRIP"], check=True)
sock = os.path.join(tempfile.mkdtemp(), "mon.sock")
q = subprocess.Popen(
    ["./scripts/run-qemu.sh", iso, "-display", "none", "-monitor", f"unix:{sock},server,nowait", "-m", "256M",
     "-device", "qemu-xhci,id=xhci",
     "-device", "usb-hub,bus=xhci.0,port=1",
     "-device", "usb-kbd,bus=xhci.0,port=1.2",
     "-device", "usb-tablet,bus=xhci.0,port=2",
     "-drive", f"file={spare},format=raw,if=none,id=spare"],
    env=dict(os.environ, MODE="console"), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
os.set_blocking(q.stdout.fileno(), False)


def pump():
    try:
        d = q.stdout.read()
        if d:
            out.extend(d)
    except (BlockingIOError, TypeError):
        pass


def wait_for(t, timeout=60, after=0):
    end = time.time() + timeout
    while time.time() < end:
        pump()
        if t.encode() in out[after:]:
            return True
        time.sleep(0.2)
    return False


fails = []


def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": usb hotplug: " + what)
    if not ok:
        fails.append(what)


m = None


def monitor(cmd):
    m.sendall((cmd + "\n").encode())
    time.sleep(0.3)
    try:
        return m.recv(65536).decode(errors="replace")
    except BlockingIOError:
        return ""


def type_line(text):
    for c in text:
        key = {" ": "spc", "-": "minus", "/": "slash", ".": "dot"}.get(c, c)
        monitor(f"sendkey {key}")
    monitor("sendkey ret")


try:
    check(wait_for("[usb] port 5: hub,"), "hub on root port 5")
    check(wait_for("[usb] port 5.2: Keyboard (boot protocol)"), "keyboard behind the hub")
    check(wait_for("[usb] port 6: absolute pointer (report protocol)"), "tablet in report protocol")
    m = socket.socket(socket.AF_UNIX)
    m.connect(sock)
    m.setblocking(False)
    check(wait_for("login: "), "login prompt")
    type_line("root")
    check(wait_for("first key from the USB keyboard"), "keys typed on the keyboard behind the hub")
    check(wait_for("Choose one now"), "typed text arrived")
    # QEMU sends pointer moves to one mouse: make it the tablet.
    mice = monitor("info mice")
    tablet = re.search(r"Mouse #(\d+): QEMU HID Tablet", mice)
    if tablet:
        monitor("mouse_set " + tablet.group(1))
    mark = len(out)
    # mouse_move is relative movement, which a tablet does not take (QEMU
    # sends it to the PS/2 mouse); buttons it does take.
    monitor("mouse_button 1")
    monitor("mouse_button 0")
    check(wait_for("[usb] first report from port 6", after=mark), "tablet reports read")

    for port, name, what in (("3", "7", "root port"), ("1.3", "5.3", "hub port")):
        mark = len(out)
        monitor(f"device_add usb-kbd,bus=xhci.0,port={port},id=hk")
        check(wait_for(f"[usb] port {name}: Keyboard (boot protocol)", after=mark), f"keyboard plugged into a {what}")
        mark = len(out)
        monitor("device_del hk")
        check(wait_for(f"[usb] port {name}: disconnected", after=mark), f"keyboard pulled from a {what}")
        time.sleep(1)

    mark = len(out)
    monitor("device_add usb-storage,bus=xhci.0,port=4,drive=spare,id=hs")
    check(wait_for("[usb] port 4: mass storage (bulk-only)", after=mark), "USB drive plugged in")
    check(wait_for("[block] usb0", after=mark), "USB drive registered as a disk")
    check(wait_for("[vfs] usb0 mounted at /media/PHOTOS: 2 entries", after=mark),
          "its FAT32 volume mounted at /media/PHOTOS and read")
    mark = len(out)
    monitor("device_del hs")
    check(wait_for("[usb] port 4: disconnected", after=mark), "USB drive pulled out")
    check(wait_for("[vfs] /media/PHOTOS unmounted (drive removed)", after=mark), "and unmounted")
    # Still working after all that: answer the password prompts (too short).
    mark = len(out)
    type_line("x")
    wait_for("Repeat it", after=mark, timeout=10)
    type_line("x")
    check(wait_for("Too short", after=mark, timeout=10), "keyboard behind the hub still works")
    # A root password of this test, the drive again, and `report`: it goes to
    # the drive, whole.
    for prompt in ("", "Repeat it"):
        if prompt:
            wait_for(prompt, after=mark, timeout=10)
        mark = len(out)
        type_line("test1234")
    check(wait_for("Welcome, root", after=mark, timeout=30), "root is logged in")
    mark = len(out)
    # QEMU forgot the drive with its device.
    monitor(f"drive_add 0 file={spare},format=raw,if=none,id=again")
    monitor("device_add usb-storage,bus=xhci.0,port=4,drive=again,id=hs2")
    check(wait_for("mounted at /media/PHOTOS", after=mark), "the drive plugged in again")
    mark = len(out)
    type_line("report")
    check(wait_for("Saved /media/PHOTOS/report-1.txt", after=mark, timeout=30), "`report` saves on the drive")
    time.sleep(6)  # what is in the drive's cache is written out when idle
    back = subprocess.run(["mtype", "-i", spare, "::report-1.txt"], capture_output=True).stdout.decode(errors="replace")
    check("==== version" in back and "/media/PHOTOS" in back.split("==== kernel log")[-1],
          f"the report on the drive is whole ({len(back)} characters)")
finally:
    if m:
        m.close()
    q.kill()
    q.wait()
    if fails:
        sys.stdout.write(out.decode(errors="replace")[-4000:])
sys.exit(1 if fails else 0)
