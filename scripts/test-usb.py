#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Boot (console mode) with an xHCI controller, a USB keyboard, a USB
mouse and a USB drive (the ISO plus a FAT32 partition, as on a real SSD);
type through QEMU and check the text arrived over USB, the drive is /disk
and the root password set at first boot was written to it.
Usage: test-usb.py ISO
"""
import os, socket, subprocess, sys, tempfile, time

iso = sys.argv[1]
usb_img = "build/usb-disk.img"
subprocess.run([sys.executable, "-I", "scripts/make-usb-disk.py", iso, usb_img], check=True)
# As written to a larger drive: 1 GiB more than the image, so the backup GPT
# is not at the drive's end.
os.truncate(usb_img, os.path.getsize(usb_img) + (1 << 30))
# Another disk with a FAT32 file system inside the computer: the drive the
# system started from must still be /disk.
other = "build/usb-other-disk.img"
subprocess.run(["./scripts/make-disk.sh", other], check=True, stdout=subprocess.DEVNULL)
sock = os.path.join(tempfile.mkdtemp(), "mon.sock")
# 256 MiB: with xHCI and three USB devices, the UEFI firmware leaves too
# little room at 128 MiB for the boot loader to load the initrd. (The
# kernel itself still runs at 128 MiB: see the kernel tests.)
# No CD: the firmware starts the system from the USB drive itself.
q = subprocess.Popen(["./scripts/run-qemu.sh", "none", "-display", "none", "-monitor", f"unix:{sock},server,nowait", "-m", "256M",
                      "-device", "qemu-xhci,id=xhci", "-device", "usb-kbd,bus=xhci.0", "-device", "usb-mouse,bus=xhci.0",
                      "-drive", f"file={usb_img},format=raw,if=none,id=usbdisk",
                      "-device", "usb-storage,bus=xhci.0,drive=usbdisk"],
                     env=dict(os.environ, MODE="console", DISK=other), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
os.set_blocking(q.stdout.fileno(), False)
def pump():
    try:
        d = q.stdout.read()
        if d:
            out.extend(d)
    except (BlockingIOError, TypeError):
        pass
def wait_for(t, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        pump()
        if t.encode() in out:
            return True
        time.sleep(0.2)
    return False

fails = []
def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": usb: " + what)
    if not ok: fails.append(what)
try:
    check(wait_for("[usb] port") and wait_for("Keyboard (boot protocol)"), "keyboard enumerated")
    check(wait_for("Mouse (boot protocol)"), "mouse enumerated")
    check(wait_for("mass storage (bulk-only)"), "USB drive enumerated")
    check(wait_for("[vfs] usb0 mounted at /disk"), "FAT32 partition of the USB drive mounted at /disk")
    check(wait_for("[install] boot disk: usb0"), "the USB drive is known as the boot disk")
    m = socket.socket(socket.AF_UNIX); m.connect(sock)
    def type_line(text):
        for c in text:
            key = {" ": "spc", "-": "minus", "/": "slash", ".": "dot"}.get(c, c)
            m.sendall(f"sendkey {key}\n".encode()); time.sleep(0.05)
        m.sendall(b"sendkey ret\n")
    # First boot: log in as root and choose a password, all typed on the
    # USB keyboard; it is saved on the USB drive.
    check(wait_for("login: "), "login prompt")
    type_line("root")
    check(wait_for("Choose one now"), "first boot asks for a root password")
    type_line("usbpass1"); wait_for("Repeat it: "); type_line("usbpass1")
    check(wait_for("root@sefar:/$ "), "shell ready after login")
    type_line("echo usb-ok")
    check(wait_for("first key from the USB keyboard"), "keys delivered by the USB keyboard")
    check(wait_for("\nusb-ok"), "typed command ran")
    type_line("cat /disk/usb.txt")
    check(wait_for("hello from the USB drive"), "file written by the host read from the USB drive")
finally:
    q.kill(); q.wait()
# Where the SEFAR partition starts (read from the drive's GPT).
sys.path.insert(0, "scripts")
from importlib import import_module
offset = import_module("make-usb-disk").sefar_offset(open(usb_img, "rb").read())
listing = subprocess.run(["mdir", "-i", f"{usb_img}@@{offset}", "::/"], capture_output=True, text=True).stdout
check("SHADOW" in listing.upper(), "root password hash saved on the USB drive")
if fails:
    sys.stdout.write(out.decode(errors="replace")[-3000:])
sys.exit(1 if fails else 0)
