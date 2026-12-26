#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Install, start and remove a .sr app on the desktop, as a person does,
in QEMU (docs/sdk-plan.md step 4). The mouse is the PS/2 mouse moved through
QEMU's monitor; the screen is read with screendump.

  1. Files shows /disk; a double click on calculator.sr starts the
     installer, and the kernel's consent sheet asks (checked by its pixels).
  2. "Allow once": the app is installed and the install window shows it
     (Open, Close); Start lists it; a click starts it;
     the Dock shows its tile while it runs.
  3. Right-click in Start, "Remove app…", allow: it is gone. Its folder is no
     longer on the disk, and Start, searched for it, finds the calculator that
     comes with the system, which had stepped aside for the installed one.

The audit log on the serial port says what happened at each step.
Positions are those of a 1280 x 800 screen with the desktop's default
layout: if the design moves Files, Start or the consent sheet, move them here.

Usage: test-app-desktop.py ISO APP.sr
"""
import os, re, shutil, socket, struct, subprocess, sys, tempfile, time

iso, pkg = sys.argv[1], sys.argv[2]
work = tempfile.mkdtemp(prefix="sefar-appdesk-")
sock = os.path.join("build", "appdesk.sock")
if os.path.exists(sock):
    os.remove(sock)
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "app-desktop: " + what, flush=True)
    fails += not ok


disk = f"{work}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True,
               stdout=subprocess.DEVNULL)
subprocess.run(["mcopy", "-i", disk, pkg, "::/calculator.sr"], check=True)
serial = f"{work}/serial.log"
ovmf = ""
for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
          "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"]:
    if p and os.path.isfile(p):
        ovmf = p
        break
q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                      "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                      "-drive", f"file={disk},format=raw,if=none,id=d0",
                      "-device", "virtio-blk-pci,drive=d0", "-display", "none",
                      "-serial", f"file:{serial}", "-monitor", f"unix:{sock},server,nowait",
                      "-no-reboot"])


def log():
    try:
        return open(serial, "rb").read().decode("utf-8", "replace")
    except OSError:
        return ""


def wait_log(text, timeout=120):
    end = time.time() + timeout
    while time.time() < end:
        if text in log():
            return True
        time.sleep(1)
    return False


def mon(cmd, pause=0.3):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    s.sendall((cmd + "\n").encode())
    time.sleep(pause)
    s.close()


def move(x, y):
    # PS/2 is relative: to the top-left corner first, then in small steps.
    for _ in range(30):
        mon("mouse_move -100 -100", 0.03)
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        mon(f"mouse_move {dx} {dy}", 0.03)
        x, y = x - dx, y - dy


def click(button=1):
    mon(f"mouse_button {button}")
    time.sleep(0.15)
    mon("mouse_button 0")


def double():
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    for b in ["1", "0", "1", "0"]:
        s.sendall(f"mouse_button {b}\n".encode())
        time.sleep(0.06)
    time.sleep(0.3)
    s.close()


def picture(keep=None):
    ppm = os.path.abspath(f"{work}/screen.ppm")
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    for _ in range(20):
        time.sleep(0.5)
        if os.path.exists(ppm) and os.path.getsize(ppm) >= 1280 * 800 * 3:
            break
    d = open(ppm, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    if keep:
        shutil.copy(ppm, keep)
    return int(m[1]), d[m.end():]


def pixel(x, y):
    w, px = picture(f"build/app-desktop-{x}-{y}.ppm")
    i = (y * w + x) * 3
    return px[i], px[i + 1], px[i + 2]


def search(text, keep=None):
    """Types in the open Start; whether its first result has an icon: there
    the colours differ by 200 or so, and without a result not at all."""
    for c in text:
        mon("sendkey " + {" ": "spc"}.get(c, c), 0.15)
    time.sleep(1)
    w, px = picture(keep)
    rows = [px[(y * w + 534) * 3:(y * w + 558) * 3] for y in range(266, 292)]
    return max(max(v) - min(v) for v in (b"".join(r[c::3] for r in rows) for c in range(3))) > 60


def on_disk():
    """Whether the app's folder is on the system's disk."""
    return subprocess.run(["mdir", "-i", disk, "::/apps/org.sefar.calculator"], stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL).returncode == 0


try:
    check(wait_log("took over the screen", 240), "the desktop starts")
    for _ in range(60):
        if os.path.exists(sock):
            break
        time.sleep(1)
    time.sleep(20)
    move(385, 538)  # Welcome: "Try Sefar OS"
    click()
    time.sleep(2)
    move(490, 756)  # the Dock: Files
    click()
    time.sleep(5)
    move(374, 570)  # calculator.sr, the 9th item of /disk
    double()
    ok = wait_log("consent #1 asked: Install the app \"Calculator\" 1.0.0?", 60)
    check(ok, "a double click on calculator.sr asks through the consent sheet")
    time.sleep(3)
    r, g, b = pixel(500, 180)  # the sheet's amber top edge
    check(r > 210 and 140 < g < 200 and b < 130, f"the consent sheet is on the screen (its amber edge {r},{g},{b})")
    move(899, 534)  # "Allow once"
    click()
    check(wait_log("app installed: org.sefar.calculator 1.0.0", 30), "allowing installs it")
    time.sleep(2)
    # The install window (pkginstall.rs) says so, with Open (blue) and Close.
    time.sleep(1)
    check(on_disk(), "its folder is on the disk")
    r, g, b = pixel(638, 547)  # Open, left of its label
    check(b > 150 and r < 120, f"the install window shows Open ({r},{g},{b})")
    move(507, 547)  # its Close
    click()
    time.sleep(2)
    move(429, 756)  # the Dock: Start
    click()
    time.sleep(3)
    move(571, 512)  # Start: the 9th app, the installed one
    click()
    check(wait_log("app started: org.sefar.calculator", 20), "Start lists the app, and a click starts it")
    time.sleep(8)
    r, g, b = pixel(880, 745)  # the Dock's new tile: the white screen of the calculator's icon
    check(min(r, g, b) > 190, f"the Dock shows the running app's tile ({r},{g},{b})")
    move(195, 172)  # the calculator's close button
    click()
    time.sleep(3)
    move(429, 756)
    click()
    time.sleep(3)
    move(571, 512)
    click(2)  # right-click: Open, Add to desktop, Remove app…
    time.sleep(2)
    move(640, 608)
    click()
    ok = wait_log("asked: Remove the app \"Calculator\" (org.sefar.calculator)?", 30)
    check(ok, "Remove app… asks through the consent sheet, naming the app")
    time.sleep(3)
    move(899, 534)  # "Allow once"
    click()
    check(wait_log("app removed: org.sefar.calculator", 30), "allowing removes it")
    time.sleep(2)
    check(not on_disk(), "its folder is no longer on the disk")
    move(429, 756)
    click()
    time.sleep(3)
    started = log().count("app started: org.sefar.calculator")
    listed = search("calc", "build/app-desktop-removed.ppm")
    mon("sendkey ret")  # opens what is found
    time.sleep(4)
    again = log().count("app started: org.sefar.calculator") - started
    for k in ["2", "shift-equal", "3", "ret"]:
        mon("sendkey " + k, 0.15)
    check(listed and wait_log("calculator: 2 + 3 = 5", 20) and not again,
          f"the system's own calculator is back (the removed one started {again} times)")
finally:
    q.kill()
    q.wait()
    shutil.copy(serial, "build/app-desktop-serial.log") if os.path.exists(serial) else None
    shutil.rmtree(work, ignore_errors=True)
sys.exit(1 if fails else 0)
