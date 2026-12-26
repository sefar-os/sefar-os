#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The 3D cube (examples/cube) on Sefar OS in QEMU: the picture it draws
there, with the processor's vector instructions, must be the same number
that the tests of crates/sefar-3d get on this computer; and so must every
part of the reference (crates/sefar-3d/src/check.rs).

Usage: test-cube.py ISO SSDK   (ISO: server mode; SSDK: make sdk)
"""
import os, re, shutil, subprocess, sys, tempfile, threading, time

iso, ssdk = sys.argv[1], os.path.abspath(sys.argv[2])
fails = 0


def check(ok, what):
    global fails
    print(("PASS" if ok else "FAIL") + ": cube: " + what, flush=True)
    fails += not ok


def run(*args, **kw):
    r = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **kw)
    return r.returncode, r.stdout


code, text = run("cargo", "test", "--offline", "--release", "the_", "--", "--nocapture", "--test-threads=1",
                 cwd="crates/sefar-3d")
want = re.findall(r"cube: check ([0-9a-f]{8})", text)
check(code == 0 and want, "drawn on this computer: " + " ".join(want))
PART = r"cube: part (\S+) ([0-9a-f]{8})"
parts = dict(re.findall(PART, text))
check(len(parts) > 25, f"{len(parts)} parts of the reference worked out on this computer")
code, text = run(ssdk, "build", "--offline", "examples/cube")
check(code == 0, "ssdk builds it")

work = tempfile.mkdtemp(prefix="sefar-cube-")
disk = f"{work}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True,
               stdout=subprocess.DEVNULL)
subprocess.run(["mcopy", "-i", disk, "examples/cube/out/cube", "::/cube"], check=True)
q = subprocess.Popen(["./scripts/run-qemu.sh", iso, "-display", "none"],
                     env=dict(os.environ, NO_SERVER_TTY="1", DISK=disk),
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
threading.Thread(target=lambda: [out.extend(c) for c in iter(lambda: q.stdout.read1(4096), b"")],
                 daemon=True).start()


def wait(text, timeout):
    end = time.time() + timeout
    while time.time() < end and text.encode() not in out:
        time.sleep(.2)
    return text.encode() in out


def line(text):
    for b in text.encode() + b"\r":
        q.stdin.write(bytes([b]))
        q.stdin.flush()
        time.sleep(.03)


try:
    check(wait("sefar login: ", 120), "the system starts")
    line("root")
    wait("Choose one now", 30)
    line("cube-test-pw")
    wait("Repeat it: ", 30)
    line("cube-test-pw")
    wait("root@sefar:/$ ", 30)
    line("wltest app /disk/cube " + "pixel:210,200 " * 3)
    wait("gone true", 90)
    line("/disk/cube check")
    wait("cube: parts done", 60)
    text = out.decode("utf-8", "replace")
    there = dict(re.findall(PART, text))
    wrong = [n for n in parts if there.get(n) != parts[n]]
    check(parts and not wrong, "all parts the same on Sefar OS" + (": not " + " ".join(wrong) if wrong else ""))
    got = re.findall(r"cube: check ([0-9a-f]{8})", text)
    check(got and want and got[0] == want[0], f"the same picture on Sefar OS: {' '.join(got)}")
    check('"3D Cube"' in text, "its window opens")
    check("exit Some(0), gone true" in text, "it ends when its window is closed")
    print("\n".join(l for l in text.splitlines() if "cube:" in l or "wltest:" in l))
finally:
    q.kill()
    q.wait()
    shutil.rmtree(work, ignore_errors=True)
sys.exit(1 if fails else 0)
