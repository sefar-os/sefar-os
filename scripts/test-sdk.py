#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Apps built with the SDK, outside the system's sources (docs/sdk-plan.md):
on this computer, ssdk builds the calculator (examples/calculator) and a
new, untouched app (`ssdk new hello`); they go onto a FAT32 disk, which the
system mounts at /disk; there `wltest app` runs each, clicks and types into
its window and closes it, and this script checks what they did. The system
image is a server-mode ISO (its shell on the serial port).

Usage: test-sdk.py ISO SSDK   (SSDK: bin/ssdk of the SDK folder, make sdk)
"""
import os
import shutil
import subprocess
import sys
import threading
import time

iso, ssdk = sys.argv[1], os.path.abspath(sys.argv[2])
WORK = "build/sdk-test"
fails = []


def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": sdk: " + what)
    if not ok:
        fails.append(what)


def run(args, cwd=None):
    r = subprocess.run(args, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return r.returncode, r.stdout


# ---- on this computer: build the apps with ssdk alone
if os.path.isdir(WORK):
    shutil.rmtree(WORK)
os.makedirs(WORK)
code, out = run([ssdk, "build", "--offline", "examples/calculator"])
check(code == 0 and "Built out/calculator: Calculator 1.0.0 (org.sefar.calculator)" in out,
      "ssdk builds the calculator: " + out.strip().splitlines()[-1] if out.strip() else "no output")
code, out = run([ssdk, "new", "hello"], cwd=WORK)
check(code == 0 and os.path.isfile(f"{WORK}/hello/sefar.toml"), "ssdk new makes an app")
code, out = run([ssdk, "build", "--offline"], cwd=f"{WORK}/hello")
check(code == 0 and "Built out/hello: Hello 0.1.0 (org.example.hello)" in out,
      "the new app builds untouched")
for app in ["examples/calculator/out/calculator", f"{WORK}/hello/out/hello"]:
    data = open(app, "rb").read() if os.path.isfile(app) else b""
    home = os.path.expanduser("~").encode()
    check(data and home not in data and os.path.abspath(".").encode() not in data,
          f"{os.path.basename(app)} holds no path of this computer")
# A misspelt key in sefar.toml is refused, with its line.
shutil.copy(f"{WORK}/hello/sefar.toml", f"{WORK}/sefar.toml.good")
with open(f"{WORK}/hello/sefar.toml", "a") as f:
    f.write('nmae = "typo"\n')
code, out = run([ssdk, "build", "--offline"], cwd=f"{WORK}/hello")
check(code != 0 and 'unknown key "nmae"' in out, "ssdk refuses a misspelt key in sefar.toml")
shutil.copy(f"{WORK}/sefar.toml.good", f"{WORK}/hello/sefar.toml")

# ssdk package: one signed file (a key made for this test, not the user's).
code, out = run([ssdk, "package", "--offline", "--key", f"{WORK}/dev.key", "examples/calculator"])
pkg = "examples/calculator/out/calculator.sr"
check(code == 0 and "Packed out/calculator.sr" in out and os.path.isfile(pkg),
      "ssdk package makes calculator.sr, signed")
check(os.path.isfile(f"{WORK}/dev.key") and os.stat(f"{WORK}/dev.key").st_mode & 0o077 == 0,
      "the developer key is made readable by its owner only")
fp = out.split("signed by the key ")[-1].split(".")[0] if "signed by the key " in out else "?"
code, out2 = run([ssdk, "package", "--offline", "--key", f"{WORK}/dev.key", "examples/calculator"])
check(code == 0 and f"signed by the key {fp}." in out2, "the key is kept: a second package has the same key")
# The same app signed by another developer's key: an update must be refused.
shutil.copy(pkg, f"{WORK}/good.sr") if os.path.isfile(pkg) else None
code, _ = run([ssdk, "package", "--offline", "--key", f"{WORK}/other.key", "examples/calculator"])
if os.path.isfile(pkg):
    shutil.copy(pkg, f"{WORK}/other.sr")
    shutil.copy(f"{WORK}/good.sr", pkg)
# One byte changed in the middle (inside the program): must be refused.
data = bytearray(open(pkg, "rb").read()) if os.path.isfile(pkg) else bytearray(200)
data[len(data) // 2] ^= 1
open(f"{WORK}/tampered.sr", "wb").write(data)

disk = f"{WORK}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True, stdout=subprocess.DEVNULL)
for app in ["examples/calculator/out/calculator", f"{WORK}/hello/out/hello", pkg,
            f"{WORK}/tampered.sr", f"{WORK}/other.sr"]:
    if os.path.isfile(app):
        subprocess.run(["mcopy", "-i", disk, app, "::/" + os.path.basename(app)], check=True)
# The same app file under its name before Sefar OS (.miux): still opened.
if os.path.isfile(pkg):
    subprocess.run(["mcopy", "-i", disk, pkg, "::/calculator-old.miux"], check=True)

# ---- on Sefar OS (QEMU)
env = dict(os.environ, NO_SERVER_TTY="1", DISK=disk)
q = subprocess.Popen(["./scripts/run-qemu.sh", iso, "-display", "none"], env=env,
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()


def reader():
    for chunk in iter(lambda: q.stdout.read1(4096), b""):
        out.extend(chunk)


threading.Thread(target=reader, daemon=True).start()


def wait_for(text, timeout=90, since=0):
    end = time.time() + timeout
    while time.time() < end:
        if text.encode() in out[since:]:
            return True
        time.sleep(0.2)
    return False


def send(data, delay=0.03):
    for b in data:
        q.stdin.write(bytes([b]))
        q.stdin.flush()
        time.sleep(delay)


def command(line, until, timeout=60):
    """Type `line`; wait for `until` in what follows; return that output."""
    start = len(out)
    send(line.encode() + b"\r")
    ok = wait_for(until, timeout, since=start)
    wait_for("root@sefar:", 10, since=start + len(line))
    return ok, bytes(out[start:]).decode("utf-8", "replace")


# The middles of the calculator's buttons in the window as it opens
# (examples/calculator/src/layout.rs, whose tests hold the same places).
def key(row, col):
    return f"click:{(51, 134, 217, 300)[col]},{(159, 223, 287, 352, 416)[row]}"


SEVEN, TIMES, SIX, EQUALS = key(1, 0), key(1, 3), key(2, 2), key(4, 3)
try:
    check(wait_for("sefar login: ", 120), "the system boots to a login prompt")
    send(b"root\r")
    wait_for("Choose one now")
    send(b"sdk-test-pw\r")
    wait_for("Repeat it: ")
    send(b"sdk-test-pw\r")
    check(wait_for("root@sefar:/$ "), "logged in as root")

    ok, text = command("wltest app /disk/hello click:90,92", "wltest: app window")
    check(ok and 'wltest: app window 360x134 "Hello"' in text and "exit Some(0), gone true" in text,
          "the new app opens its window, titled from sefar.toml, takes a click and ends when closed")

    ok, text = command(f"wltest app /disk/calculator {SEVEN} {TIMES} {SIX} {EQUALS}", "wltest: app window")
    check('wltest: app window 352x463 "Calculator"' in text, "the calculator's window (352 x 463, its name)")
    check("calculator: 7 × 6 = 42" in text, "clicking 7 × 6 = gives 42")
    check("exit Some(0), gone true" in text, "the calculator ends when its window is closed")

    # Eight clicks sent at once: each needs a picture of its own and a window
    # has two, so a window that drops clicks while it waits for one fails
    # here (any click lost changes the sum, or loses the line).
    burst = [(3, 0), (3, 3), (3, 1), (3, 3), (3, 2), (3, 3), (2, 0), (4, 3)]
    ok, text = command("wltest app /disk/calculator " + " ".join(key(*k) for k in burst),
                       "wltest: app window")
    check("calculator: 6 + 4 = 10" in text, "eight clicks sent at once all count: 1 + 2 + 3 + 4 = 10")

    # The accent colour chosen in Settings > Appearance reaches SDK programs:
    # the face of "=" (left of its sign, in the first picture, before the
    # pointer is over anything) is blue by default, green once the desktop's
    # settings file says so (gui/src/look.rs).
    face = "pixel:275,416"
    ok, text = command(f"wltest app /disk/calculator {face}", "wltest: app window")
    check("wltest: pixel 275,416 = 3084EF" in text, "the = key has the default accent (blue #3084EF)")
    command("echo accent green > /disk/desktop.cfg", "root@sefar:")
    ok, text = command(f"wltest app /disk/calculator {face}", "wltest: app window")
    check("wltest: pixel 275,416 = 35B56D" in text,
          "with accent green in /disk/desktop.cfg the = key is green (#35B56D)")
    command("rm /disk/desktop.cfg", "root@sefar:")

    ok, text = command("wltest app /disk/calculator type:0.1+0.2= type:1/0 enter type:1/3= type:2*3-1=",
                       "wltest: app window")
    check("calculator: 0.1 + 0.2 = 0.3" in text, "typed 0.1 + 0.2 gives 0.3 (decimal, not binary)")
    check("calculator: 1 ÷ 0 = error: division by zero" in text, "dividing by zero is an error, not a crash")
    check("calculator: 1 ÷ 3 = 0.333333333333" in text, "after the error a new sum works (1 ÷ 3)")
    check("calculator: 6 - 1 = 5" in text, "sums go left to right: 2 × 3 - 1 = 5")
    check("exit Some(0), gone true" in text, "the calculator still ends cleanly")
    ok, text = command("app check /disk/calculator.sr", "signature: ")
    check("Calculator 1.0.0 (org.sefar.calculator)" in text and f"signed by key: {fp}" in text
          and "signature: ok" in text, "Sefar OS opens calculator.sr and its signature checks")
    ok, text = command("app check /disk/calculator-old.miux", "signature: ")
    check("signature: ok" in text, "an app file under the old name (.miux) still opens")
    ok, text = command("app check /disk/tampered.sr; echo done-$?", "\ndone-")
    check("REFUSED" in text and "done-1" in text, "a .sr changed by one byte is refused")
    # Install (no desktop here: the question is asked on the terminal).
    ok, text = command("app install /disk/calculator.sr", "[y/N]")
    check('Install the app "Calculator" 1.0.0?' in text and f"Key: {fp}" in text,
          "installing asks first, naming the app and its key")
    send(b"y\r")
    ok, text = command("app list; echo listed", "\nlisted")
    check("Installed Calculator 1.0.0" in bytes(out).decode("utf-8", "replace"), "the app is installed")
    check("org.sefar.calculator  Calculator 1.0.0" in text, "the installed app is listed")
    ok, text = command(f"wltest app /disk/apps/org.sefar.calculator/program {SEVEN} {TIMES} {SIX} {EQUALS}",
                       "wltest: app window")
    check("calculator: 7 × 6 = 42" in text or "42" in text, "the installed calculator runs from /disk/apps")
    ok, text = command("app install /disk/other.sr; echo done-$?", "\ndone-")
    check("REFUSED" in text and "another developer key" in text and "done-1" in text,
          "an update signed by another developer's key is refused")
    ok, text = command("app install /disk/tampered.sr; echo done-$?", "\ndone-")
    check("REFUSED" in text and "done-1" in text, "installing a changed file is refused")
    ok, text = command("app remove org.sefar.calculator", "[y/N]")
    send(b"y\r")
    ok, text = command("app list; ls /disk/apps/org.sefar.calculator; echo listed", "\nlisted")
    check("org.sefar.calculator  Calculator" not in text and "program" not in text,
          "removing the app takes its files away")
    send(b"shutdown\r")
    q.wait(timeout=60)
finally:
    if q.poll() is None:
        q.kill()
    open(f"{WORK}/serial.log", "wb").write(bytes(out))

if fails:
    print(f"sdk: {len(fails)} check(s) failed; serial log: {WORK}/serial.log")
    sys.exit(1)
print("sdk: all passed")
