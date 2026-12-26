# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Boot a GPU preview with default Bochs video, serial logs and fresh test media.

Usage: python3 -I scripts/test-sefar-gpu.py build/sefar-gpu-api.iso
The original ISO is read-only. Never attach any existing writable disk.
"""
import argparse
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("image", type=Path)
mode = parser.add_mutually_exclusive_group()
parser.add_argument("--vulkan", action="store_true",
                    help="verify the optional static Sefar Vulkan provider")
mode.add_argument("--install-bochs", action="store_true",
                    help="boot twice with a new test disk and a console-only driver test image")
args = parser.parse_args()
image = args.image.resolve(strict=True)
firmware = os.environ.get("OVMF_CODE", "/opt/homebrew/share/qemu/edk2-x86_64-code.fd")
out = Path(tempfile.mkdtemp(prefix="gpu-console-", dir="build")).resolve()
print(out, flush=True)
drives = []
if args.install_bochs:
    disk = out / "empty.img"
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", str(disk), "65536"],
                   check=True)
    drives = ["-drive", f"file={disk},format=raw,if=none,id=d0",
              "-device", "virtio-blk-pci,drive=d0"]


def boot():
    return subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "4096",
        "-drive", f"if=pflash,format=raw,readonly=on,file={firmware}",
        "-cdrom", str(image), *drives, "-nic", "none", "-display", "none",
        "-serial", "file:boot.log", "-monitor", "stdio", "-no-reboot",
    ], cwd=out, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)


def send(cmd, delay=.1):
    print(cmd, file=q.stdin, flush=True)
    time.sleep(delay)


def wait(marker, timeout=120):
    end = time.monotonic()+timeout
    while q.poll() is None and time.monotonic()<end:
        log = out / "boot.log"
        if log.exists() and marker in log.read_text(errors="replace"):
            return
        time.sleep(.2)
    raise RuntimeError(f"Missing {marker!r} in {out}/boot.log")


def line(s):
    for c in s:
        key = {" ": "spc", "-": "minus", "/": "slash", ".": "dot"}.get(c, c)
        send(f"sendkey {key} 40")
    send("sendkey ret 50", .4)


def login(first, password):
    if not args.install_bochs:
        wait("BdsDxe: starting")
        time.sleep(2)
        send("sendkey down", .3)
        send("sendkey ret")
    wait("login: ")
    line("root")
    if first:
        wait("New password: ")
        line(password)
        wait("Repeat it: ")
    else:
        wait("Password: ")
    line(password)
    wait("root@sefar:/$ ")


def check_copy():
    line("display accel")
    wait("Sefar GPU API v1: rectangle copy CPU reference")
    line("display test")
    wait("GPU v1 copy PASS")
    name = "after-reboot" if args.install_bochs else "copy"
    send(f"screendump {name}.png -f png", .5)


def check_install():
    line("display accel")
    wait("no active scanout provider")
    line("app install /share/drivers/bochs.sr")
    wait("Answer y to go on")
    line("y")
    wait("Installed the display driver")
    send("screendump installed.png -f png", 1)


def check_intel():
    line("app check /share/drivers/intel-gen7-gpu.sr")
    wait("signature: ok")
    line("app install /share/drivers/intel-gen7-gpu.sr")
    wait("is not for card 1234:1111")
    send("screendump package.png -f png", .5)


password = secrets.token_hex(8)
for first in ((True, False) if args.install_bochs else (True,)):
    q = boot()
    try:
        login(first, password)
        if args.install_bochs and first:
            check_install()
        else:
            check_copy()
            if args.vulkan:
                line("vktest")
                wait("Sefar Vulkan PASS: 1024 RGBA pixels and fence verified")
                send("screendump vulkan.png -f png", .5)
            if not args.install_bochs:
                check_intel()
    finally:
        if q.poll() is None:
            send("quit")
            try:
                q.wait(timeout=8)
            except subprocess.TimeoutExpired:
                q.kill()
                q.wait()
        if args.install_bochs and (out / "boot.log").exists():
            (out / "boot.log").rename(out / ("first.log" if first else "second.log"))

if args.install_bochs:
    print("PASS: signed Bochs driver installation, discovery after reboot and framebuffer copy")
else:
    print("PASS: GPU v1 copy, Intel signature and wrong-device refusal")
