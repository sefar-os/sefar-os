#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Boot the multi-entry or direct GPU Manager test ISO with Bochs and no network.
Verify automatic selection and browser launch, then capture WebGL and
display diagnostics for visual inspection. Does not exercise Intel hardware.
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
    parser.add_argument("--direct", action="store_true", help="Single-entry Desktop Native image")
    parser.add_argument("--service", action="store_true", help="Expect the --lab software package and failure injection")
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
        "-cdrom", str(image), "-nic", "none",
        "-audiodev", "wav,id=snd0,path=out.wav,out.frequency=48000",
        "-device", "ich9-intel-hda", "-device", "hda-output,audiodev=snd0", "-display", "none",
        "-serial", "file:boot.log", "-monitor", "stdio", "-no-reboot",
    ], cwd=out, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
    x, y = 640, 400

    def send(command, pause=.2):
        print(command, file=guest.stdin, flush=True)
        time.sleep(pause)

    def wait(marker):
        deadline = time.monotonic() + 200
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
            key = {".":"dot", ":":"shift-semicolon", " ": "spc", "/": "slash", "-": "minus"}.get(char, char)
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
        wait("BdsDxe: starting")
        if not args.direct:
            time.sleep(2)
            for _ in range(6):  # four normal entries, two for sound
                send("sendkey down", .28)
            send("sendkey ret")
        wait("took over the screen")
        log = (out / "boot.log").read_text(errors="replace")
        if "mode=desktop gpu=auto" not in log or "gpu-manager: 1234:1111 selected /lib/drivers/bochs.sr" not in log:
            raise RuntimeError("Expected automatic selection of the Bochs driver")
        time.sleep(8)
        # The current desktop opens Welcome, Terminal and System Monitor.
        # Close these before using the desktop launcher. Its position stays
        # fixed as the Dock grows when a new application starts.
        for x0, y0 in ((239, 145), (203, 116), (167, 89)):
            click(x0, y0)
        click(553,756)
        time.sleep(3)
        def mem(name):
            type_keys("cat /proc/sefar-mem")
            send("sendkey ret",2)
            screenshot(name)
        mem("before")
        click(54,188,double=True)
        wait("Sefar UI first paint")
        time.sleep(8)
        screenshot("browser")
        send("sendkey alt-tab",2)
        mem("opened")
        send("sendkey alt-tab",2)
        click(175,63)
        time.sleep(7)
        send("sendkey ctrl-l",1)
        type_keys("sefar://gpu")
        send("sendkey ret")
        wait("Sefar page first nonempty paint")
        # The first paint may contain only the heading. SwiftShader still
        # has to compile and read back both triangles on slow TCG hosts.
        time.sleep(40)
        screenshot("webgl")
        click(191,20)
        time.sleep(5)
        screenshot("restored")
        click(119,63)
        time.sleep(8)
        mem("closed")
        time.sleep(3)
        type_keys("display accel")
        send("sendkey ret",8)
        screenshot("accel")
        log = (out / "boot.log").read_text(errors="replace")
        if args.service:
            for marker in ["skipped /lib/drivers/00-untrusted.sr", "services 0xf hardware 0x0",
                           "retired nine generations", "stale and duplicate registration rejected", "fixture: received 1",
                           "fixture: received 2", "fixture: received 4", "fixture: received 8",
                           "fixture: invalid last pixel", "fixture: presentation survived bad page"]:
                if marker not in log:
                    raise RuntimeError(f"Missing {marker!r} in {out}/boot.log")
        elif "fixture:" in log:
            raise RuntimeError("Unexpected lab package")
        if any(m in log for m in ("fixture: ERROR", "did not answer in", "KERNEL PANIC")):
            raise RuntimeError(f"Service failure, see {out}/boot.log")
        print("PASS: boot, driver selection and browser paint. Inspect webgl.png and accel.png.")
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
