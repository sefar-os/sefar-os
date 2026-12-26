#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The boot splash on a desktop ISO, in QEMU.

Usage: test-splash.py ISO VERBOSE_ISO
(VERBOSE_ISO: the same, built with BOOT_DEFAULT=4, the "show boot log" entry)

Boot 1: the bar grows with the stages (QEMU is paused at a stage the
serial log names, so the picture is exact), the Sefar icon is on the
screen once the kernel says it is complete (its thread draws it, moving),
and the desktop takes the screen after it.
Boot 2: the boot menu's "show boot log" entry (`verbose`): the text log.
"""
import os, re, socket, subprocess, sys, tempfile, time

iso = sys.argv[1]
fails = 0


def check(ok, what):
    global fails
    print(("PASS" if ok else "FAIL") + ": splash: " + what, flush=True)
    if not ok:
        fails += 1


ovmf = ""
for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
          "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"]:
    if os.path.exists(p):
        ovmf = p
        break
work = os.path.relpath(tempfile.mkdtemp(dir="build"))
sock = f"{work}/m.sock"
serial = f"{work}/serial.log"


def boot(verbose=False):
    if os.path.exists(serial):
        os.remove(serial)
    return subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G",
                             "-smp", "2", "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}",
                             "-cdrom", sys.argv[2] if verbose else iso, "-display", "none", "-serial", f"file:{serial}",
                             "-monitor", f"unix:{sock},server,nowait", "-no-reboot"])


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
        time.sleep(0.02)
    return False


def mon(cmd):
    for _ in range(50):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(sock)
            break
        except OSError:
            time.sleep(0.1)
    s.sendall((cmd + "\n").encode())
    time.sleep(0.3)
    s.close()


def shot(name):
    path = f"{work}/{name}.ppm"
    mon(f"screendump {path}")
    for _ in range(30):
        if os.path.exists(path) and os.path.getsize(path) > 100:
            break
        time.sleep(0.1)
    time.sleep(0.2)
    d = open(path, "rb").read()
    parts = d.split(b"\n", 3)
    w, h = map(int, parts[1].split())
    return w, h, parts[3]


def place(w, h):
    """The icon's square and the bar's top row, as the kernel puts them
    (kernel/src/drivers/splash.rs)."""
    size = max(80, min(176, w // 10))
    x0, y0 = (w - size) // 2, h * 2 // 5 - size // 2
    return x0, y0, size, y0 + size + size // 3 + 24


def copper(r, g, b):
    return r > b + 80 and r > 150


def icon_pixels(img):
    """Pixels of the icon's light tile and of its copper figure, in its
    square (the still icon: 89% tile, 6% copper)."""
    w, h, px = img
    x0, y0, size, _ = place(w, h)
    tile = fig = 0
    for y in range(y0, y0 + size):
        for x in range(x0, x0 + size):
            r, g, b = px[(y * w + x) * 3:(y * w + x) * 3 + 3]
            tile += abs(r - 0xF6) <= 6 and abs(g - 0xF8) <= 6 and abs(b - 0xFB) <= 6
            fig += copper(r, g, b)
    return tile, fig, size * size


def bar_fill(img):
    """Filled (copper) pixels of the bar's middle row."""
    w, h, px = img
    x0, _, size, bar_y = place(w, h)
    n = 0
    for x in range(x0, x0 + size):
        n += copper(*px[((bar_y + 1) * w + x) * 3:((bar_y + 1) * w + x) * 3 + 3])
    return n, size


try:
    # Boot 1.
    q = boot()
    check(wait_log("[splash] stage 7/10"), "the kernel reports its stages")
    mon("stop")
    a = shot("stage7")
    at_a = log()
    mon("cont")
    check(wait_log("[splash] stage 9/10"), "init reports its stage")
    mon("stop")
    b = shot("stage9")
    at_b = log()
    mon("cont")
    # The kernel logs when the icon is whole on the screen (built, or still
    # after a slow frame): a picture taken after that shows it.
    done = "[splash] the icon is complete"
    c = a if done in at_a else b if done in at_b else None
    if c is None:
        wait_log(done, 60)
        mon("stop")
        c = shot("icon")
        mon("cont")
    tile, fig, area = icon_pixels(c)
    check(tile > area // 2 and fig > area // 30,
          f"the icon is on the screen ({tile} tile and {fig} copper pixels of {area})")
    w, h, pixels = c
    x, y, size, bar = place(w, h)
    text = sum(pixels[(row*w+col)*3] > 180
               for row in range(y+size+3, bar-3) for col in range(x, x+size))
    check(text > 100 and tuple(pixels[:3]) == (16, 20, 28),
          f"light wordmark below the tile on a dark background ({text} pixels)")
    fa, fb = bar_fill(a)[0], bar_fill(b)[0]
    full = bar_fill(b)[1]
    # QEMU may be a stage or two further than the line just read when it
    # stops, so: some fill at stage 7, never less later, and 9 of 10 parts
    # once stage 9 is logged.
    check(0 < fa <= fb and fb >= full * 9 // 10 - 2,
          f"the bar grows with the stages ({fa}, then {fb} of {full} pixels)")
    seen = log()
    order = [seen.find(f"[splash] stage {i}/10") for i in range(1, 10)]
    check(all(x >= 0 for x in order) and order == sorted(order), "stages 1 to 9 come in order")
    time.sleep(8)
    d = shot("desktop")
    w, h, px = d
    top = px[(10 * w + 40) * 3:(10 * w + 40) * 3 + 3]
    check(bar_fill(d)[0] < full // 2 and tuple(top) != (16, 20, 28),
          "the desktop takes the screen after it")
    told = [l for l in log().splitlines() if "[splash] loading icon:" in l]
    check(len(told) == 1, "the splash says how its animation went: "
          + (told[0].split("] ", 1)[-1].strip() if told else "(no line)"))
    # Still since 2026-12-14: the icon is drawn once, never animated.
    frames = re.search(r"loading icon: (\d+) frames", told[0]) if told else None
    check(frames is not None and int(frames[1]) <= 2,
          f"the icon is still (drawn {frames[1] if frames else '?'} times)")
    q.kill()
    q.wait()
    # Boot 2: `verbose` on the kernel command line (the boot menu's
    # "show boot log" entry): no splash, the text log as before. Esc does
    # the same during a boot, but QEMU sends no key from `sendkey` that
    # early (the keyboard answers the kernel, yet no key arrives), so Esc is
    # not tested here.
    q = boot(verbose=True)
    check(wait_log("[proc] started /bin/init"), "second boot (verbose) reaches init")
    check("[splash] stage" in log(), "the stages are still logged")
    mon("stop")
    c = shot("verbose")
    mon("cont")
    tile, _, area = icon_pixels(c)
    check(tile < area // 50, f"no icon with verbose ({tile} tile pixels)")
    w, h, px = c
    lit = sum(1 for i in range(0, w * 3 * 200, 3) if px[i] > 120)
    check(lit > 200, f"the text log is on the screen ({lit} light pixels in the top rows)")
    q.kill()
    q.wait()
finally:
    try:
        q.kill()
    except Exception:
        pass
    open("build/splash-serial.log", "w").write(log())
sys.exit(1 if fails else 0)
