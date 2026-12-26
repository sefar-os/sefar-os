#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Where the time of drawing goes (docs/gpu-3d-plan.md, C5-1), in QEMU: with
/disk/draw-timing there, a window is moved, resized and scrolled and a program
is typed in. The report on the disk has a table for each movement, and the
parts of a picture are as long as the picture. How long they are says nothing
here: the processor is emulated.

Usage: test-draw-timing.py ISO [off]
off: without that file nothing is timed or written.
ISO: make iso MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=installed ISO=...
The report and pictures are left in build/app-safety (its helpers are used).
"""
import importlib.util, os, re, sys, tempfile, time

spec = importlib.util.spec_from_file_location("ui", os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                                                 "test-app-safety.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
os.makedirs(ui.out, exist_ok=True)
put, off = ui.put, sys.argv[2:] == ["off"]


def and_timing(data, path):
    put(data, path)
    if path == "desktop.cfg" and not off:
        put(b"", "draw-timing")


def drag(x, y, dx, dy, times):
    ui.click(x, y)
    ui.mon("mouse_button 1", pause=0.5)
    ui.mon(*[f"mouse_move {dx} {dy}"] * times, pause=0.12)
    ui.mon("mouse_button 0", pause=0.5)


ui.put = and_timing
with tempfile.TemporaryDirectory(prefix="sefar-timing-") as ui.work:
    ui.boot(os.path.abspath(sys.argv[1]), {f"file-{n:03}.txt": b"x" for n in range(120)})
    try:
        ui.start("files")
        ui.screen("timing-1")
        drag(640, 85, 6, 3, 25)
        ui.screen("timing-2-moved")
        time.sleep(4)
        if off:
            ui.check(ui.on_disk("draw-timing.txt") is None and "[desktop] draw:" not in ui.log(), "nothing is timed unasked")
            sys.exit(1 if ui.fails else 0)
        ui.check(b"moving a window: pictures" in (ui.on_disk("draw-timing.txt") or b""), "the report comes by itself")
        ui.click(700, 450)
        ui.mon(*["mouse_move 0 0 1"] * 12, pause=0.15)
        ui.mon(*["mouse_move 0 0 -1"] * 12, pause=0.15)
        ui.start("text editor")
        ui.keys("timing the editor")
        ui.screen("timing-3-editor")
        # A program's own window (only the browser's is stretched meanwhile).
        drag(1065, 704, -6, -4, 15)
        ui.screen("timing-3-editor-resized")
        ui.start("files")
        ui.screen("timing-4")
        for at in [(1276, 779), (1219, 704)]:
            drag(*at, -6, -4, 20)
        ui.screen("timing-5-resized")
        time.sleep(4)
        ui.check("PANIC" not in ui.log() and "panic" not in ui.log(), "no failure in the log")
    finally:
        ui.halt("timing")
    report = (ui.on_disk("draw-timing.txt") or b"").decode()
open(f"{ui.out}/draw-timing.txt", "w").write(report)
print(report)
for name in ["moving a window", "resizing", "scrolling"]:
    m = re.search(name + r": pictures (\d+), mean (\d+) us.*?all of these +(\d+)", report, re.S)
    ui.check(m and int(m[1]) >= 4 and int(m[2]) > 0, f"{name}: {m and m[1]} pictures")
    if m:
        ui.check(abs(int(m[2]) - int(m[3])) * 20 <= int(m[2]), f"its parts are {m[3]} of {m[2]} us")
resizing = report.partition("\nresizing")[2].partition("\nscrolling")[0]
programs = sum(map(int, re.findall(r"  programs(?: \(driver\))? +(\d+)", resizing)))
ui.check(programs >= 100, f"a program's window has its part: {programs} us")
ui.check("  shapes  " in report, "shapes have a line of their own")
ui.check(re.search(r"org\.sefar\.\w+: answers [1-9]", report), "a program's answers were timed")
ui.check("file-0" not in report, "no name of a file is in it")
sys.exit(1 if ui.fails else 0)
