#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The network cable: pulled out and plugged back in (QEMU's `set_link`)
on an Intel 82574 (e1000e), whose driver reads the link from the chip.
The kernel must notice both, and `ifconfig`-level state (netinfo) follows.
Usage: test-link.py ISO
"""
import os, socket, subprocess, sys, tempfile, time

iso = sys.argv[1]
sock = os.path.join(tempfile.mkdtemp(), "mon.sock")
env = dict(os.environ, NET="1", NIC_DEVICE="e1000e")
q = subprocess.Popen(["./scripts/run-qemu.sh", iso, "-display", "none",
                      "-monitor", f"unix:{sock},server,nowait"], env=env,
                     stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
os.set_blocking(q.stdout.fileno(), False)


def wait_for(text, timeout=60, after=0):
    end = time.time() + timeout
    while time.time() < end:
        try:
            chunk = q.stdout.read()
            if chunk:
                out.extend(chunk)
        except BlockingIOError:
            pass
        if text.encode() in out[after:]:
            return True
        time.sleep(0.2)
    return False


fails = []


def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": link: " + what)
    if not ok:
        fails.append(what)


def monitor(cmd):
    m = socket.socket(socket.AF_UNIX)
    m.connect(sock)
    m.sendall((cmd + "\n").encode())
    time.sleep(0.5)
    m.close()


try:
    check(wait_for("[net] DHCP: "), "address from DHCP with the cable in")
    mark = len(out)
    monitor("set_link net0 off")
    check(wait_for("[net] link down", 15, mark), "cable pulled out: link down")
    mark = len(out)
    monitor("set_link net0 on")
    check(wait_for("[net] link up", 15, mark), "cable plugged in: link up")
finally:
    q.kill()
sys.exit(1 if fails else 0)
