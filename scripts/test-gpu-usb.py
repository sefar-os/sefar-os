#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Boot a private copy of a direct ISO with a new .sr on its FAT partition.
Only the scratch USB changes. Use scripts/build-gpu-fixture.sh first.
"""
from pathlib import Path
import argparse
import os
import runpy
import shutil
import subprocess
import tempfile
import time

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    fixture = Path("build/hp630/fixture.sr").resolve(strict=True)
    work = Path(tempfile.mkdtemp(prefix="gpu-usb-", dir="build")).resolve()
    print(work, flush=True)
    disk = work / "usb.img"
    shutil.copyfile(args.image, disk)
    offset = runpy.run_path("scripts/make-usb-disk.py")["sefar_offset"](disk.read_bytes())
    if not offset:
        parser.error("No SEFAR partition")
    drive = f"{disk}@@{offset}"
    subprocess.run(["mmd", "-i", drive, "::/drivers"], check=True)
    subprocess.run(["mcopy", "-i", drive, str(fixture), "::/drivers/org.sefar.test.gfx.sr"], check=True)
    fw = os.getenv("OVMF_CODE","/opt/homebrew/share/qemu/edk2-x86_64-code.fd")
    guest = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "4096M",
        "-drive", f"if=pflash,format=raw,readonly=on,file={fw}",
        "-nic","none", "-display","none","-serial","file:boot.log",
        "-device","qemu-xhci,id=xhci","-drive","file=usb.img,format=raw,if=none,id=usbdisk",
        "-device","usb-storage,bus=xhci.0,drive=usbdisk", "-no-reboot","-monitor","stdio"
    ], cwd=work, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
    try:
        markers = ["usb0 mounted at /disk", "selected /disk/drivers/", "services 0xf hardware 0x0",
                   "fixture: stale and duplicate registration rejected", "fixture: received 1"]
        log = work / "boot.log"
        deadline = time.monotonic()+240
        while guest.poll() is None and time.monotonic() < deadline:
            text = log.read_text(errors="replace") if log.exists() else ""
            if all(marker in text for marker in markers):
                time.sleep(3)
                print("screendump desktop.png -f png", file=guest.stdin, flush=True)
                time.sleep(1)
                if (work/"desktop.png").stat().st_size == 0:
                    raise RuntimeError("No screenshot")
                print("PASS: USB boot, installed .sr priority, GPU registration and presentation")
                return
            time.sleep(.5)
        raise RuntimeError(f"Missing USB driver markers, check {log}")
    finally:
        if guest.poll() is None:
            print("quit", file=guest.stdin, flush=True)
            try:
                guest.wait(10)
            except subprocess.TimeoutExpired:
                guest.kill()
                guest.wait()

if __name__ == "__main__":
    main()
