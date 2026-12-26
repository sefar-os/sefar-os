#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""A computer without a PS/2 controller, as Apple's are: only USB for the
keyboard and the mouse. The desktop must come up and an account be made by
typing. Once with a serial port, whose log says how it went, and once without
one, as real computers are: then the screen and the disk must tell.

Usage: test-no-ps2.py ISO
ISO: make iso MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=installed ISO=...
"""
import concurrent.futures, importlib.util, os, subprocess, sys, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
iso = os.path.abspath(sys.argv[1])
fails = 0


def check(ok, what):
    global fails
    print(("PASS" if ok else "FAIL") + ": no ps/2: " + what, flush=True)
    fails += not ok


def start(work, serial):
    """The tools of test-app-safety.py, for a machine of its own."""
    spec = importlib.util.spec_from_file_location("ui", here + "/test-app-safety.py")
    ui = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ui)
    ui.out, ui.work, ui.disk, ui.serial, ui.sock = work, work, work + "/disk.img", work + "/log", work + "/mon"
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", ui.disk, "131072"], check=True, stdout=subprocess.DEVNULL)
    ui.put(b"lang en\nkeyboard en\ntheme dark\n", "desktop.cfg")
    ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                            "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
    ui.q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35,i8042=off", "-cpu", "max", "-m", "1G", "-smp", "2",
                             "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                             "-drive", f"file={ui.disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
                             "-device", "qemu-xhci,id=x", "-device", "usb-kbd,bus=x.0", "-device", "usb-tablet,bus=x.0",
                             "-nic", "none", "-display", "none", "-serial", f"file:{ui.serial}" if serial else "none",
                             "-monitor", f"unix:{ui.sock},server,nowait", "-no-reboot"])
    return ui


def account(ui):
    ui.keys(f"mimi\t{ui.PASSWORD}\t{ui.PASSWORD}\n")


def with_serial(work):
    ui = start(work, True)
    try:
        check(ui.wait_log("took over the screen", 150), "the desktop starts")
        check("[ps2] no controller" in ui.log(), "the log says there is none")
        time.sleep(10)
        account(ui)
        check(ui.wait_log("first run: account mimi created", 60), "an account is made with the USB keyboard")
    finally:
        ui.q.kill()
        ui.q.wait()


def without_serial(work):
    ui = start(work, False)
    try:
        while not os.path.exists(ui.sock) and ui.q.poll() is None:
            time.sleep(0.2)
        def lit():
            """How much of the screen is not the splash's one dark color."""
            px = ui.screen("now")[1]
            return sum(px[n:n + 3] != px[:3] for n in range(0, len(px), 3 * 97)) / (len(px) / (3 * 97))
        end = time.time() + 180
        while lit() < 0.5 and time.time() < end:
            time.sleep(3)
        check(lit() >= 0.5, "without a serial port too, by the picture")
        time.sleep(10)
        account(ui)
        end = time.time() + 60
        while b"mimi:" not in (ui.on_disk("passwd") or b"") and time.time() < end:
            time.sleep(3)
        check(b"mimi:" in (ui.on_disk("passwd") or b""), "and its account is on the disk")
    finally:
        ui.q.kill()
        ui.q.wait()


with tempfile.TemporaryDirectory(prefix="sefar-ps2-") as a, tempfile.TemporaryDirectory(prefix="sefar-ps2-") as b:
    with concurrent.futures.ThreadPoolExecutor() as both:
        runs = [both.submit(with_serial, a), both.submit(without_serial, b)]
    [r.result() for r in runs]  # what went wrong there ends this too
sys.exit(1 if fails else 0)
