#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The USB SSD layout: the ISO written to a drive (as `dd` does), plus the
ISO's own SEFAR save partition. Booted from that
drive alone (no CD), Sefar OS must mount SEFAR at /disk (not the ISO's boot
partition), know it started from that drive, and the installer must refuse
it.
Usage: test-ssd-layout.py ISO   (a server-mode ISO)
"""
import os, re, shutil, subprocess, sys, tempfile, threading, time

iso = sys.argv[1]
tmp = tempfile.mkdtemp()
drive = os.path.join(tmp, "ssd.img")
shutil.copyfile(iso, drive)
with open(drive, "r+b") as f:
    f.truncate(1024 * 1024 * 1024)
# Since 0.26.0 the ISO carries its own SEFAR partition: the old tool must
# leave such a drive alone, and the system uses the partition as it is.
r = subprocess.run([sys.executable, "-I", "scripts/add-save-partition.py", "--file", drive],
                   capture_output=True, text=True)
refused = r.returncode != 0 and "SEFAR" in (r.stdout + r.stderr)
sys.path.insert(0, "scripts")
from importlib import import_module
offset = import_module("make-usb-disk").sefar_offset(open(drive, "rb").read())
part = f"{drive}@@{offset}"
hello = os.path.join(tmp, "hello.txt")
with open(hello, "w") as f:
    f.write("written on the host\n")
subprocess.run(["mcopy", "-i", part, hello, "::/hello.txt"], check=True)

failures = []
def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": ssd layout: " + what, flush=True)
    if not ok:
        failures.append(what)

env = dict(os.environ, MODE="server", NO_SERVER_TTY="1")
q = subprocess.Popen(["./scripts/run-qemu.sh", "none", "-display", "none",
                      "-drive", f"file={drive},format=raw,if=none,id=ssd",
                      "-device", "qemu-xhci,id=xhci",
                      "-device", "usb-storage,bus=xhci.0,drive=ssd,bootindex=0"],
                     env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
def reader():
    for chunk in iter(lambda: q.stdout.read1(4096), b""):
        out.extend(chunk)
threading.Thread(target=reader, daemon=True).start()
def wait_for(text, timeout=120):
    end = time.time() + timeout
    while time.time() < end:
        if text.encode() in out:
            return True
        time.sleep(0.2)
    return False
def send(data):
    for b in data:
        q.stdin.write(bytes([b])); q.stdin.flush(); time.sleep(0.05)

check(refused, "add-save-partition.py refuses a drive that already has SEFAR")
check(offset is not None, "the ISO carries an SEFAR partition")
try:
    check(wait_for("Sefar OS booted", 180), "boots from the drive without a CD")
    check(re.search(rb"\[vfs\] usb\d mounted at /disk", out) is not None, "SEFAR is /disk")
    check(re.search(rb"\[install\] boot disk: usb\d", out) is not None, "knows it started from the drive")
    check(wait_for("sefar login: "), "login prompt")
    send(b"root\r"); wait_for("Choose one now")
    send(b"rootpw-42\r"); wait_for("Repeat it: "); send(b"rootpw-42\r")
    check(wait_for("root@sefar:/$ "), "logged in")
    send(b"cat /disk/hello.txt\r")
    check(wait_for("written on the host"), "the host's file on SEFAR is readable")
    send(b"install\r")
    check(wait_for("the system started from it, cannot be used"), "`install` marks the drive as unusable")
    send(b"shutdown\r")
    q.wait(timeout=60)
finally:
    if q.poll() is None:
        q.kill()
    with open("build/test-ssd-layout.log", "wb") as f:
        f.write(bytes(out))

if failures:
    print(f"FAIL: ssd layout: {len(failures)} check(s) failed (log: build/test-ssd-layout.log)")
    sys.exit(1)
print("PASS: ssd layout: all checks passed")
