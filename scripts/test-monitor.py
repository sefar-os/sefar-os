#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""System Monitor (docs/design/monitor) in QEMU: its three pages, the program
that uses the processor most, the search, ending a program the person started,
and that a program of the system cannot be ended there.

Pictures of each step are left in build/monitor/LANG-THEME-SIZE[-CARD], to be
compared with docs/design/monitor/pictures.

Usage: test-monitor.py ISO [en|ar] [dark|light] [WIDTHxHEIGHT] [std|virtio]
ISO: built with MODE=desktop CMDLINE_EXTRA=installed. virtio: a card without a
driver. Several can run at once.
"""
import importlib.util, os, shutil, subprocess, sys, tempfile, time

iso, lang, theme, size, card = (sys.argv[1:] + ["en", "dark", "1280x800", "std"][len(sys.argv) - 2:])[:5]
spec = importlib.util.spec_from_file_location("safety", "scripts/test-app-safety.py")
t = importlib.util.module_from_spec(spec)
spec.loader.exec_module(t)
t.out = f"build/monitor/{lang}-{theme}-{size}" + ("" if card == "std" else f"-{card}")
shutil.rmtree(t.out, ignore_errors=True)
os.makedirs(t.out)
t.work = tempfile.mkdtemp(prefix="sefar-monitor-")
WIDTH, HEIGHT = map(int, size.split("x"))


def check(ok, what):
    print(("PASS: " if ok else "FAIL: ") + f"monitor {lang} {size} {card}: {what}", flush=True)
    t.fails += not ok


t.check = check
put, popen = t.put, subprocess.Popen
look = f"lang {lang}\nkeyboard en\ntheme {theme}\n".encode()
t.put = lambda data, path: put(look if path == "desktop.cfg" else data, path)
vga = {"std": "VGA", "virtio": "virtio-vga"}[card]


class Qemu:
    """subprocess, with the card and its screen's size added to QEMU."""

    run, DEVNULL, PIPE = subprocess.run, subprocess.DEVNULL, subprocess.PIPE

    @staticmethod
    def Popen(args):
        return popen(args + ["-vga", "none", "-device", f"{vga},edid=on,xres={WIDTH},yres={HEIGHT}"])


t.subprocess = Qemu


def move(x, y, *then):
    steps = ["mouse_move -100 -100"] * 30
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        steps.append(f"mouse_move {dx} {dy}")
        x, y = x - dx, y - dy
    t.mon(*steps, *then, pause=0.03)
    time.sleep(0.7)


def tour():
    # Not every card takes the size asked for.
    wide, px = t.screen("0-login")
    HEIGHT = len(px) // 3 // wide
    off = (wide - 1080) // 2
    # From the start of the line, in the window: the right in Arabic.
    at = lambda x: wide - off - x if lang == "ar" else off + x
    # main.rs: work_area, A_MONITOR, place
    area = HEIGHT - 132
    high = min(597, max(400, area - 71)) + 47
    top = 40 + max((area - high) // 2, min(22, area - high))
    ended = "program ended in System Monitor: "
    t.keys("busybox yes > /dev/null\n")
    t.start("calculator")
    t.start("monitor")
    time.sleep(5)
    move(900, top + 280)
    t.screen("1-now")
    t.click(at(145), top + 70)
    t.screen("2-programs")
    # The system's own programs have no button there.
    t.keys("desktop")
    t.click(at(925), top + high - 34)
    t.screen("3-system")
    t.key("esc")
    t.keys("calc")
    time.sleep(1)
    t.screen("4-search")
    t.click(at(925), top + high - 34)
    t.screen("5-ask")
    middle = top + 88 + (high - 88) // 2
    x = 12 + 1080 // 2
    check(ended not in t.log(), "a program of the system is not ended")
    t.click(at(x + 105), middle + 34)  # one line of text, or two
    check(t.wait_log(ended + "org.sefar.calculator (1 processes)", 10), "the program chosen is ended")
    time.sleep(1)
    t.screen("6-ended")
    check(t.log().count(ended) == 1, "and no other")
    t.key("esc")
    t.click(at(247), top + 70)
    places = [67, 171, 289, 393, 479] if lang == "en" else [67, 158, 262, 360, 432]
    for x, name in zip(places, ["processor", "memory", "card", "disk", "network"]):
        t.click(at(x), top + 115)
        t.screen("7-" + name)
    # A narrow window, by its corner; then a small one.
    x, y = off + 1078, top + high - 1
    for name, w, h in [("half", 640, high), ("small", 400, 560)]:
        move(x, y, "mouse_button 1", *["mouse_move -20 0"] * ((x - off - w) // 20),
             *["mouse_move 0 -20"] * max(0, (y - top - h) // 20), "mouse_button 0")
        x -= (x - off - w) // 20 * 20
        y -= max(0, (y - top - h) // 20) * 20
        t.screen(f"8-{name}-details")
        ar = lambda a: off + (x - off) - a if lang == "ar" else off + a
        t.click(ar(45), top + 70)
        t.screen(f"8-{name}-now")
        t.click(ar(130), top + 70)
        t.screen(f"8-{name}-programs")
        # Too narrow for a program beside the list: a click shows it alone.
        t.keys("term")
        time.sleep(1)
        # The small one has its search on a line of its own.
        first = top + (158 if name == "half" else 203)
        t.click(ar(120), first)
        t.screen(f"8-{name}-program")
        t.key("esc")
        t.screen(f"8-{name}-back")
        t.click(ar(120), first)
        # Beside the pages where there is room, else under them: in the small
        # window a few points decide. There is nothing to press at the other.
        if name == "small":
            t.click(ar(60), top + 112)
        t.click(ar(572 if name == "half" else 355), top + 70)
        t.screen(f"8-{name}-back-button")
        t.key("esc")
    # And ends it from there: the window's last place is x, y (its corner).
    t.keys("term")
    time.sleep(1)
    t.click(ar(120), first)
    t.click((off + x) // 2, y - 34)
    t.screen("9-ask")
    body = top + 46 + 42
    wide = min(400, x - off - 24)
    middle_x = (off + x) // 2
    side = wide // 2 - 82
    t.click(middle_x + (side if lang == "en" else -side), body + (y - body) // 2 + 28)
    check(t.wait_log(ended + "terminal", 10), "a program is ended in a small window too")
    t.screen("9-ended")


if __name__ == "__main__":
    try:
        t.boot(iso, {})
        tour()
    finally:
        t.q.kill()
        t.q.wait()
        open(f"{t.out}/serial.log", "w").write(t.log())
        shutil.rmtree(t.work, ignore_errors=True)
    sys.exit(1 if t.fails else 0)
