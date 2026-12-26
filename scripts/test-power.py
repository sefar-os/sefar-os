#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The power button (ACPI fixed feature), pressed by QEMU's monitor
(`system_powerdown`), in server mode: no desktop, so the system shuts down
by itself; the audit line about it must be on the disk afterwards, and the
SCI interrupt must not have stormed.
Usage: test-power.py ISO   (an ISO built with MODE=server)
"""
import os, re, socket, subprocess, sys, tempfile, threading, time

iso = sys.argv[1]
tmp = tempfile.mkdtemp()
disk = os.path.join(tmp, "power-disk.img")
subprocess.run(["./scripts/make-disk.sh", disk], check=True, stdout=subprocess.DEVNULL)
sock = os.path.join(tmp, "mon.sock")
env = dict(os.environ, MODE="server", DISK=disk, NO_SERVER_TTY="1")
q = subprocess.Popen(["./scripts/run-qemu.sh", iso, "-display", "none",
                      "-monitor", f"unix:{sock},server,nowait"], env=env,
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
def reader():
    for chunk in iter(lambda: q.stdout.read1(4096), b""):
        out.extend(chunk)
threading.Thread(target=reader, daemon=True).start()
def wait_for(text, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        if text.encode() in out:
            return True
        time.sleep(0.2)
    return False

fails = []
def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": power: " + what)
    if not ok: fails.append(what)
try:
    check(wait_for("[acpi] power button ready"), "power button found in the FADT")
    check(wait_for("login: ", 90), "system up")
    time.sleep(1)
    m = socket.socket(socket.AF_UNIX); m.connect(sock)
    m.sendall(b"system_powerdown\n")
    check(wait_for("power button pressed: shutting down", 20), "press seen with no desktop")
    try:
        q.wait(timeout=30)
        exited = True
    except subprocess.TimeoutExpired:
        exited = False
    check(exited, "the machine switched itself off")
    sci = re.search(rb"SCI (\d+) times", out)
    check(sci is not None and int(sci.group(1)) < 10, "no interrupt storm (%s SCI)" % (sci.group(1).decode() if sci else "?"))
finally:
    if q.poll() is None:
        q.kill(); q.wait()
log = subprocess.run(["mtype", "-i", disk, "::/audit.log"], capture_output=True, text=True).stdout
check("power button pressed: shutting down" in log, "audit line saved on the disk")
if fails:
    sys.stdout.write(out.decode(errors="replace")[-3000:])
sys.exit(1 if fails else 0)
