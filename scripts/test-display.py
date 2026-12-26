#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Settings > Display on the desktop, in QEMU (docs/mkgi-plan.md, step A):
the bochs driver lists its modes, a click changes the resolution, the
desktop takes the new picture and draws all of it, and "Keep this
resolution?" goes back by itself after 15 s; Keep keeps the mode and writes
it to /disk/desktop.cfg.

The mouse is the PS/2 mouse moved through QEMU's monitor; the screen is
read with screendump. Positions are those of the default layout on a
1280 x 800 screen (Settings opened from the Dock).

Usage: test-display.py ISO
"""
import os, re, shutil, socket, subprocess, sys, tempfile, time

iso = sys.argv[1]
work = tempfile.mkdtemp(prefix="sefar-display-")
sock = os.path.join("build", "display.sock")
if os.path.exists(sock):
    os.remove(sock)
fails = taken = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "display: " + what, flush=True)
    fails += not ok


disk = f"{work}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True,
               stdout=subprocess.DEVNULL)
serial = f"{work}/serial.log"
ovmf = ""
for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
          "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"]:
    if os.path.isfile(p):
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


def mon(cmd):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    s.sendall((cmd + "\n").encode())
    time.sleep(0.3)
    s.close()


def move(x, y):
    # PS/2 is relative: to the top-left corner first, then in small steps,
    # all on one connection (a few seconds: the 15 s of a trial must not
    # run out on the way to Keep).
    cmds = ["mouse_move -100 -100"] * 30
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        cmds.append(f"mouse_move {dx} {dy}")
        x, y = x - dx, y - dy
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    for c in cmds:
        s.sendall((c + "\n").encode())
        time.sleep(0.03)
    time.sleep(0.5)
    s.close()


def click_at(x, y):
    move(x, y)
    mon("mouse_button 1")
    time.sleep(0.15)
    mon("mouse_button 0")


def screen():
    """(width, height, pixel(x, y)) of the screen now."""
    ppm = os.path.abspath(f"{work}/screen.ppm")
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    for _ in range(20):
        time.sleep(0.5)
        if os.path.exists(ppm) and os.path.getsize(ppm) > 1000000:
            break
    d = open(ppm, "rb").read()
    global taken
    taken += 1
    shutil.copy(ppm, f"build/display-{taken}.ppm")
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    w, h, px = int(m[1]), int(m[2]), d[m.end():]

    def pixel(x, y):
        i = (y * w + x) * 3
        return px[i], px[i + 1], px[i + 2]
    return w, h, pixel


try:
    check(wait_log("took over the screen", 240), "the desktop starts")
    check(wait_log("display driver org.sefar.driver.bochs 1.0.0 started for the card 1234:1111", 60),
          "init finds the signed bochs package for the card; the kernel checks and starts it")
    check(wait_log("display driver claimed", 60), "the bochs driver takes the card")
    for _ in range(60):
        if os.path.exists(sock):
            break
        time.sleep(1)
    time.sleep(20)
    click_at(385, 538)  # Welcome: "Try Sefar OS"
    time.sleep(3)
    w, h, _ = screen()
    check((w, h) == (1280, 800), f"the computer starts at 1280 x 800 ({w} x {h})")
    click_at(790, 756)  # the Dock: Settings
    time.sleep(4)
    click_at(265, 241)  # Settings: Display
    time.sleep(2)
    click_at(1003, 471)  # Resolution: its menu drops from the button
    time.sleep(2)
    _, _, px = screen()
    # The tick before 1280 x 800, the mode now, and none before 1024 x 768.
    dark = [sum(max(px(x, y)) < 110 for x in range(934, 952) for y in range(mid - 10, mid + 10)) for mid in (626, 554)]
    check(dark[0] > 10 and not dark[1], f"a menu lists the modes, the one now with a tick ({dark})")

    # A smaller mode, not answered: it goes back by itself.
    click_at(998, 554)  # 1024 x 768
    ok = wait_log("desktop: screen now 1024x768", 30)
    check(ok, "a click on 1024 x 768 changes the mode; the desktop takes the new picture")
    time.sleep(2)
    w, h, px = screen()
    check((w, h) == (1024, 768), f"the screen is 1024 x 768 ({w} x {h})")
    r, g, b = px(362, 734)  # the Dock's Files tile, centred on the new screen
    check(b > 200 and r < 140, f"all of the smaller screen is drawn: the Dock at its bottom ({r},{g},{b})")
    check(wait_log("desktop: display: back to 1280x800", 25),
          "with no answer it goes back to 1280 x 800 after 15 s")
    time.sleep(3)
    w, h, _ = screen()
    check((w, h) == (1280, 800), f"the screen is 1280 x 800 again ({w} x {h})")

    # A larger mode (more than the firmware's picture), kept.
    # Settings moved left to fit the smaller screen, and its menu closed.
    click_at(925, 471)
    time.sleep(2)
    click_at(920, 734)  # 1920 x 1080
    check(wait_log("desktop: screen now 1920x1080", 30), "a click on 1920 x 1080 changes the mode")
    time.sleep(2)
    w, h, px = screen()
    check((w, h) == (1920, 1080), f"the screen is 1920 x 1080 ({w} x {h})")
    r, g, b = px(1110, 1022)  # the Dock's Settings tile, at the new bottom
    check(max(r, g, b) > 100, f"all of the larger screen is drawn: the Dock at its bottom ({r},{g},{b})")
    click_at(956, 441)  # Keep
    check(wait_log("desktop: display: 1920x1080 kept", 15), "Keep keeps it (a click lands on the new screen)")
    time.sleep(18)
    w, h, _ = screen()
    check((w, h) == (1920, 1080) and "back to 1280x800" not in log().split("1920x1080 kept")[-1],
          f"a kept mode does not go back ({w} x {h})")
finally:
    q.kill()
    q.wait()
    shutil.copy(serial, "build/display-serial.log") if os.path.exists(serial) else None
cfg = subprocess.run(["mtype", "-i", disk, "::/desktop.cfg"], capture_output=True, text=True).stdout
check("display 1920x1080" in cfg, "the kept mode is in /disk/desktop.cfg")
shutil.rmtree(work, ignore_errors=True)
sys.exit(1 if fails else 0)
