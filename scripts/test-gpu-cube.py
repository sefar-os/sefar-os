#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The cube on the card, as a person has it (docs/gpu-3d-plan.md, step B):
cube.sr installed from Files, started from Start, drawn through a test driver
that says for which program it drew; the card's meter in the top bar; and a
driver that stops answering: the cube and the desktop go on, drawn by the processor.

Usage: test-gpu-cube.py ISO CUBE.sr [pointer]
pointer: only that the pointer moves while the driver is in the middle of a
picture; ISO also built with SEFAR_TEST_POINTER=1.
ISO: SEFAR_TEST_PROGRAMS=1 make iso MODE=desktop BOOT_MENU_TIMEOUT=0
     CMDLINE_EXTRA="gpu=auto installed" ISO=...
Pictures and the log are left in build/app-safety (its helpers are used).
"""
import importlib.util, os, re, sys, tempfile, time

spec = importlib.util.spec_from_file_location("ui", os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                                                 "test-app-safety.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
iso, app = os.path.abspath(sys.argv[1]), open(sys.argv[2], "rb").read()
os.makedirs(ui.out, exist_ok=True)
SAFFRON = b"\xf2\xa5\x41"


def saffron_in_bar(name):
    w, px = ui.screen(name)
    return sum(px[(y * w + x) * 3:][:3] == SAFFRON for y in range(8, 32) for x in range(w // 2, w))


drew = lambda: re.findall(r"bochsdrv: drew (\d+)x(\d+) for program (\d+) with", ui.log())
with tempfile.TemporaryDirectory(prefix="sefar-cube-") as ui.work:
    ui.boot(iso, {"cube.sr": app})
    try:
        ui.check(ui.wait_log("programs may draw with the card", 5), "the driver takes programs")
        ui.check(saffron_in_bar("cube-0-bar") > 0, "the card's meter is in the top bar")
        ui.start("files")
        ui.click(871, 355, 2)
        ui.check(ui.wait_log('asked: Install the app "3D Cube"', 40), "cube.sr asks to be installed")
        time.sleep(3)
        ui.keys(ui.PASSWORD)
        ui.click(900, 535)
        ui.check(ui.wait_log("app installed: org.sefar.cube", 40), "it is installed")
        time.sleep(3)
        ui.start("3d cube")
        if "pointer" in sys.argv[3:]:
            time.sleep(5)
            before = ui.log().count("bochsdrv: pointer at")
            for way in (4, -4) * 2:
                ui.mon(*[f"mouse_move {way} 0"] * 100, pause=0.03)
            n = ui.log().count(" during a job")
            of = ui.log().count("bochsdrv: pointer at") - before
            ui.check(n >= 20, f"the pointer moves in the middle of a picture ({n} of {of} moves)")
            sys.exit(1 if ui.fails else 0)
        time.sleep(3)
        n = len(drew())
        ui.check(n > 5 and int(drew()[-1][0]) > 200, f"the installed cube is drawn by the driver ({n} pictures, {drew()[-1:]})")
        busy = saffron_in_bar("cube-1-card")
        ui.check(busy > 40, f"the meter moves ({busy} points)")
        # The driver does not answer to its 60th picture.
        ui.check(ui.wait_log("ticks: stopped", 40), "a driver that stops answering is stopped")
        ui.check(ui.wait_log("programs may draw with the card", 20, 1), "init starts it again")
        n = len(drew())
        a = ui.screen("cube-2-after")[1]
        time.sleep(3)
        ui.check(a != ui.screen("cube-3-after")[1], "the cube still turns")
        ui.check(n == 59 and len(drew()) == n, f"drawn by the processor ({n} pictures by the driver, then {len(drew()) - n})")
        # By the driver these sides are drawn in test-gpu-programs.py: this
        # test driver draws on the emulated CPU, too slowly for a desktop.
        for n, what in [(2, "a mirror in a room"), (3, "sides that are worked out"), (4, "plain sides")]:
            ui.click(425, 430)
            ui.check(ui.wait_log(f"cube: sides {n} of 4", 25), f"a click: {what}")
            time.sleep(5)
            ui.screen(f"cube-3-{n}")
        ui.check(ui.wait_log("maps the scene of generation", 5, 1), "the desktop draws through the new driver")
        ui.start("terminal")
        ui.screen("cube-4-desktop")
        ui.check("PANIC" not in ui.log(), "no failure in the log")
    finally:
        ui.halt("cube")
sys.exit(1 if ui.fails else 0)
