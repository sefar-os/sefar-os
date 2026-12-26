#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""A display driver that ends by itself while the cube turns, again after init
has started it anew, and then for good: the desktop, the pointer and the cube
go on, drawn by the processor.

Usage: test-gpu-ends.py ISO CUBE.sr
ISO: SEFAR_TEST_ENDS=1 SEFAR_TEST_PROGRAMS=1 SEFAR_TEST_POINTER=1 make iso
     MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA="gpu=auto installed" ISO=...
"""
import importlib.util, os, sys, tempfile, time

spec = importlib.util.spec_from_file_location("ui", os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                                                 "test-app-safety.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
iso, app = os.path.abspath(sys.argv[1]), open(sys.argv[2], "rb").read()
os.makedirs(ui.out, exist_ok=True)
ENDED = "ended; the last picture stays"


def moves(name, seconds=2):
    a = ui.screen(name + "-a")[1]
    time.sleep(seconds)
    return a != ui.screen(name + "-b")[1]


with tempfile.TemporaryDirectory(prefix="sefar-ends-") as ui.work:
    ui.boot(iso, {"cube.sr": app})
    try:
        ui.start("files")
        ui.click(871, 355, 2)
        ui.check(ui.wait_log('asked: Install the app "3D Cube"', 40), "cube.sr asks to be installed")
        time.sleep(3)
        ui.keys(ui.PASSWORD)
        ui.click(900, 535)
        ui.check(ui.wait_log("app installed: org.sefar.cube", 40), "it is installed")
        time.sleep(3)
        ui.start("3d cube")
        for n in (1, 2):
            end = time.time() + 120
            while ui.log().count(ENDED) < n and time.time() < end:
                ui.mon(*["mouse_move 7 3", "mouse_move -7 -3"] * 5)
            ui.check(ui.log().count(ENDED) >= n, f"the driver ended ({n})")
            if ui.fails:
                sys.exit(1)
            time.sleep(4)
            ui.check(moves(f"ends-{n}"), f"the screen goes on after end {n}")
        ui.check(ui.wait_log("keeps failing; giving up", 20), "init leaves it off")
        ui.check(moves("ends-off"), "the cube still turns without a driver")
        ui.click(300, 300)
        ui.screen("ends-pointer-1")
        ui.start("terminal")
        ui.keys("echo alive-$((40+2))\n")
        time.sleep(3)
        ui.screen("ends-terminal")
        ui.check("SEFAR STOPPED" not in ui.log() and "PANIC" not in ui.log(), "no failure in the log")
    finally:
        ui.halt("ends")
sys.exit(1 if ui.fails else 0)
