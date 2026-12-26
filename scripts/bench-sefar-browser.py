#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Offline browser smoke test and RAM snapshots on Sefar's 1280x800 desktop.

Run from the repository root with python3 scripts/bench-sefar-browser.py IMAGE.
Each run uses a fresh QEMU guest. Only the ISO is attached, as a read-only
CD. Compare MemFree before, with a blank tab and after closing the browser.
Inspect the PNGs to confirm the expected desktop and terminal were visible.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--webgl", action="store_true",
                        help="capture window, tab and sefar://gpu screenshots instead of RAM")
    parser.add_argument("--firmware", default=os.getenv(
        "OVMF_CODE", "/opt/homebrew/share/qemu/edk2-x86_64-code.fd"))
    args = parser.parse_args()
    image = args.image.resolve(strict=True)
    if not image.is_file():
        parser.error("Expected an ISO file")
    Path("build").mkdir(exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="sefar-metrics-", dir="build")).resolve()
    print(out, flush=True)
    guest = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "6144M",
        "-drive", f"if=pflash,format=raw,readonly=on,file={args.firmware}",
        "-cdrom", str(image), "-nic", "none", "-display", "none",
        "-serial", "file:boot.log", "-monitor", "stdio", "-no-reboot",
    ], cwd=out, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
    x, y = 640, 400

    def send(command, pause=.2):
        print(command, file=guest.stdin, flush=True)
        time.sleep(pause)

    def wait(marker):
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline and guest.poll() is None:
            log = out / "boot.log"
            if log.exists() and marker in log.read_text(errors="replace"):
                return
            time.sleep(.2)
        raise RuntimeError(f"Missing {marker!r}, check {out}/boot.log")

    def click(a, b, *, double=False):
        nonlocal x, y
        send(f"mouse_move {a-x} {b-y}", .4)
        if double:
            send("mouse_button 1", .08)
            send("mouse_button 0", .12)
        send("mouse_button 1", .15)
        send("mouse_button 0", .5)
        x, y = a, b

    def type_keys(text):
        for char in text:
            key = {" ": "spc", "/": "slash", "-": "minus"}.get(char, char)
            send(f"sendkey {key} 45", .12)

    def screenshot(name):
        send(f"screendump {name}.png -f png", .5)

    def sample(name):
        for file in ("meminfo", "sefar-sched"):
            type_keys(f"cat /proc/{file}")
            send("sendkey ret", 1.4)
        screenshot(name)
        print(name, flush=True)

    try:
        wait("[desktop] pid 6 took")
        time.sleep(3)
        # The current desktop opens Welcome, Terminal and System Monitor.
        # Close these before using the desktop launcher. Its position stays
        # fixed as the Dock grows when a new application starts.
        for x0, y0 in ((239, 145), (203, 116), (167, 89)):
            click(x0, y0)
        if not args.webgl:
            click(553, 756)
            sample("before")
        started = time.monotonic()
        click(54, 188, double=True)
        wait("Sefar UI first paint")
        print("First paint (s)", round(time.monotonic() - started, 2), flush=True)
        if args.webgl:
            # Without the terminal, the first window starts at (60, 40).
            time.sleep(19)
            screenshot("browser")
            click(139, 63)
            time.sleep(12)
            screenshot("maximized")
            send("sendkey ctrl-t", 10)
            screenshot("tabs")
            send("sendkey ctrl-w", 7)
            send("sendkey ctrl-l", 1)
            type_keys("sefar")
            send("sendkey shift-semicolon 80", .3)
            type_keys("//gpu")
            send("sendkey ret", 30)
            wait("Sefar page first nonempty paint")
            time.sleep(12)
            screenshot("webgl")
            click(191, 20)
            time.sleep(6)
            screenshot("restored")
            log = (out / "boot.log").read_text(errors="replace")
            if "[crash]" in log or "frame submission failed" in log:
                raise RuntimeError(f"Rendering failure in {out}/boot.log")
            print("Inspect webgl.png for both draw and readback results and renderer name.")
            return
        time.sleep(3)
        screenshot("browser")
        send("sendkey alt-tab 80", 1)
        sample("open")
        # The window controls move into the top menu when maximized.
        send("sendkey alt-tab 80", 1)
        click(175, 63)
        time.sleep(2)
        screenshot("maximized")
        click(190, 20)
        time.sleep(2)
        screenshot("restored")
        click(119, 63)
        time.sleep(6)
        sample("closed")
        type_keys("cat /proc/sefar-perf")
        send("sendkey ret", 1.5)
        screenshot("counters")
    finally:
        if guest.poll() is None:
            send("quit")
            try:
                guest.wait(timeout=10)
            except subprocess.TimeoutExpired:
                guest.kill()
                guest.wait()


if __name__ == "__main__":
    main()
