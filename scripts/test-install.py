#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Install Sefar OS on a blank disk, then start from that disk alone.

Stage 1: boot the ISO in server mode (headless, driven over the serial
port) with a blank 512 MiB NVMe disk and the usual save disk; log in and
run `install --yes nvme0`. A second NVMe disk carries Intel RST (firmware
RAID) metadata and must be refused.
Stage 2: check the disk from the host (protective MBR, both GPT copies and
their CRCs, the boot files on the EFI System Partition with mtools).
Stage 3: boot QEMU with that disk only (no ISO) and check that Sefar OS
starts from it and mounts its SEFAR partition at /disk.
Usage: test-install.py ISO
"""
import re, os, struct, subprocess, sys, tempfile, threading, time, zlib

iso = sys.argv[1]
tmp = tempfile.mkdtemp()
target = os.path.join(tmp, "installed.img")
with open(target, "wb") as f:
    # Sparse file. Increase to exercise the large-volume ext2 layout.
    f.truncate(int(os.environ.get("TEST_INSTALL_MIB", "512")) * 1024 * 1024)
# A member of an Intel RST array: its metadata ("Intel Raid ISM Cfg Sig.")
# in the second sector from the end.
raid = os.path.join(tmp, "raid.img")
with open(raid, "wb") as f:
    f.truncate(512 * 1024 * 1024)
    f.seek(512 * 1024 * 1024 - 2 * 512)
    f.write(b"Intel Raid ISM Cfg Sig. 1.0.00")
save = os.path.join(tmp, "save.img")
subprocess.run(["./scripts/make-disk.sh", save], check=True, stdout=subprocess.DEVNULL)

if probe := os.environ.get("TEST_LIMITS_PROBE"):
    subprocess.run(["mmd", "-i", save, "::/apps", "::/apps/org.sefar.check"], check=True)
    for name in ("::/probe", "::/apps/org.sefar.check/program"):
        subprocess.run(["mcopy", "-i", save, probe, name], check=True)

failures = []
def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": install: " + what, flush=True)
    if not ok:
        failures.append(what)

VARS = "build/test-install-vars.fd"
if os.path.exists(VARS):
    os.remove(VARS)

def boot(iso_arg, env_extra, extra_args):
    # One firmware variable store for every run: the install adds a boot
    # entry to it, and the installed system must start through that entry.
    env = dict(os.environ, NO_SERVER_TTY="1", OVMF_VARS=VARS, **env_extra)
    # TEST_MEM=4G: as a real machine (a large disk cache), not 256 MiB.
    mem = ["-m", os.environ["TEST_MEM"]] if os.environ.get("TEST_MEM") else []
    q = subprocess.Popen(["./scripts/run-qemu.sh", iso_arg, "-display", "none", *mem, *extra_args],
                         env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT)
    out = bytearray()
    def reader():
        for chunk in iter(lambda: q.stdout.read1(4096), b""):
            out.extend(chunk)
    threading.Thread(target=reader, daemon=True).start()
    return q, out

def wait_for(out, text, timeout=90):
    end = time.time() + timeout
    while time.time() < end:
        if text.encode() in out:
            return True
        time.sleep(0.2)
    return False

def send(q, data, delay=0.05):
    for b in data:
        q.stdin.write(bytes([b])); q.stdin.flush(); time.sleep(delay)

# TEST_BUS=sata: the target is a SATA disk on the AHCI controller (as on
# the HP desktop), not an NVMe one.
SATA = os.environ.get("TEST_BUS") == "sata"
T = "sata0" if SATA else "nvme0"     # the target's name
RAID_NAME = "nvme0" if SATA else "nvme1"
nvme = ["-drive", f"file={target},format=raw,if=none,id=inst",
        "-device", "ide-hd,drive=inst,bus=ide.0" if SATA else "nvme,serial=sefarinst,drive=inst"]
raid_disk = ["-drive", f"file={raid},format=raw,if=none,id=raid",
             "-device", "nvme,serial=sefarraid,drive=raid"]
log1 = log3 = log4 = b""
try:
    # ---- stage 1: install from the ISO
    q, out = boot(iso, {"MODE": "server", "DISK": save}, nvme + raid_disk)
    try:
        check(wait_for(out, "sefar login: "), "the ISO boots to a login prompt")
        send(q, b"root\r"); wait_for(out, "Choose one now")
        send(q, b"rootpw-42\r"); wait_for(out, "Repeat it: "); send(q, b"rootpw-42\r")
        check(wait_for(out, "root@sefar:/$ "), "logged in as root")
        if probe:
            send(q, b"/disk/probe --limits\r")
            check(wait_for(out, "LIMITS PASS", timeout=10), "files, spawn, network denied/allowed/denied")
        send(q, b"install\r")
        check(wait_for(out, f"{T}") and wait_for(out, "holds /disk"),
              f"`install` lists the blank {T} disk and marks the save disk")
        check(wait_for(out, "part of a RAID array"),
              "`install` marks the Intel RST member disk")
        send(q, f"install --yes {RAID_NAME}\r".encode())
        check(wait_for(out, "installing would break the array"),
              "the RAID member disk is refused")
        send(q, b"install --yes virtio-blk0\r")
        check(wait_for(out, "cannot be used (it holds /disk)"), "the disk holding /disk is refused")
        send(q, f"install --yes {T}\r".encode())
        started = time.monotonic()
        ok = wait_for(out, f"Done. Sefar OS is installed on {T}.", timeout=300)
        check(ok, f"installed on {T} ({time.monotonic() - started:.1f} s)")
        check(b"boot menu entry Boot" in out, "a UEFI boot entry was added")
        send(q, b"shutdown\r")
        q.wait(timeout=60)
    finally:
        if q.poll() is None:
            q.kill()
        log1 = bytes(out)

    # ---- stage 2: the disk, seen from the host
    with open(target, "rb") as f:
        img = f.read(34 * 512)
        f.seek(-33 * 512, os.SEEK_END)
        tail = f.read(33 * 512)
    check(img[446 + 4] == 0xEE and img[510:512] == b"\x55\xaa", "protective MBR")
    def gpt(header, entries):
        crc = struct.unpack_from("<I", header, 16)[0]
        h = bytearray(header[:92]); h[16:20] = b"\0\0\0\0"
        ecrc = struct.unpack_from("<I", header, 88)[0]
        return header[:8] == b"EFI PART" and zlib.crc32(h) == crc and zlib.crc32(entries) == ecrc
    check(gpt(img[512:1024], img[1024:1024 + 32 * 512]), "primary GPT and its CRCs")
    check(gpt(tail[32 * 512:], tail[:32 * 512]), "backup GPT at the end and its CRCs")
    names = [img[1024 + i * 128 + 56:1024 + i * 128 + 128].decode("utf-16-le").rstrip("\0")
             for i in range(2)]
    check(names == ["EFI system partition", "SEFAR"], f"partitions named {names}")
    # Validate both tables independently of the kernel's read-back path.
    with open(target, "rb") as f:
        esp = struct.unpack_from("<Q", img, 1024 + 32)[0] * 512
        f.seek(esp)
        bpb = f.read(512)
        reserved = struct.unpack_from("<H", bpb, 14)[0]
        size = struct.unpack_from("<I", bpb, 36)[0] * 512
        f.seek(esp + reserved * 512)
        check(bpb[16] == 2 and 0 < size <= 8 * 1024 * 1024 and
              len(first := f.read(size)) == size and first == f.read(size),
              "both FAT32 tables on the boot partition match")
    ls = subprocess.run(["mdir", "-b", "-/", "-i", f"{target}@@1M", "::/"],
                        capture_output=True, text=True)
    listing = ls.stdout
    check("BOOTX64.EFI" in listing and "kernel" in listing and "initrd.tar.gz" in listing,
          "boot files on the EFI System Partition (mtools)")
    # Sefar Boot keeps two versions, in boot/a and boot/b; the first is in a.
    files = "boot/a" if "::/boot/sefar/" in listing else "boot"
    # The copies must be the ISO's files byte for byte (a damaged initrd on
    # the HP desktop's SATA disk: "initrd: bad stored block", no /bin/init).
    with tempfile.TemporaryDirectory() as tmp:
        for name in ("kernel", "initrd.tar.gz"):
            mine, orig = f"{tmp}/disk-{name}", f"{tmp}/iso-{name}"
            subprocess.run(["mcopy", "-n", "-i", f"{target}@@1M", f"::/{files}/{name}", mine],
                           capture_output=True)
            subprocess.run(["xorriso", "-osirrox", "on", "-indev", iso,
                            "-extract", f"/boot/{name}", orig], capture_output=True)
            same = os.path.exists(mine) and os.path.exists(orig) and \
                open(mine, "rb").read() == open(orig, "rb").read()
            check(same, f"{files}/{name} on the disk is the ISO's, byte for byte")

    # Ask the installed system to log which boot entry the firmware used
    # (`efi-bootlog`, off by default): edit its boot menu on the host.
    with tempfile.TemporaryDirectory() as t:
        conf = os.path.join(t, "limine.conf")
        # Sefar Boot's menu or Limine's, whichever the ISO installs.
        menu = "::/boot/sefar/boot.conf" if files == "boot/a" else "::/boot/limine/limine.conf"
        subprocess.run(["mcopy", "-i", f"{target}@@1M", menu, conf], check=True)
        text = re.sub(r"(?m)^( *cmdline: .*)$", r"\1 efi-bootlog", open(conf).read())
        open(conf, "w").write(text)
        subprocess.run(["mcopy", "-o", "-i", f"{target}@@1M", conf, menu], check=True)

    # ---- stage 3: start from the installed disk, no ISO
    q, out = boot("none", {}, nvme)
    try:
        check(wait_for(out, "Sefar OS booted", timeout=180), "boots from the disk without the ISO")
        check(f"[vfs] {T} mounted at /disk".encode() in out, "its SEFAR partition is /disk")
        check(b"[boot] mode: desktop" in out, "starts the desktop (the installed menu's default)")
        check(re.search(rb'kernel command line "mode=desktop(?: gpu=auto)? installed efi-bootlog"', out) is not None,
              "the installed menu marks it installed (no installer or welcome on the desktop)")
        check(f"[install] boot disk: {T}".encode() in out, f"knows it started from {T} (the installer would refuse it)")
        check(re.search(rb'\[efi\] started from Boot[0-9A-F]{4} "Sefar OS"', bytes(out)) is not None,
              "the firmware started it through the Sefar OS boot entry (BootCurrent)")
    finally:
        q.kill()
        log3 = bytes(out)

    # ---- stage 4: the ISO again, with only the installed disk (as after an
    # install that stopped half-way on a real laptop): its SEFAR partition
    # becomes /disk, and installing over it is allowed. A fresh variable
    # store, so the firmware starts the CD and not the installed disk.
    if os.path.exists(VARS):
        os.remove(VARS)
    q, out = boot(iso, {"MODE": "server"}, nvme)
    try:
        check(wait_for(out, "sefar login: "), "the ISO boots again with the installed disk")
        check(f"[vfs] {T} mounted at /disk".encode() in out, "the earlier install's SEFAR is /disk")
        check(b"[install] boot disk: none" in out, "started from the CD, not the disk")
        send(q, b"root\r"); wait_for(out, "Choose one now")
        send(q, b"rootpw-42\r"); wait_for(out, "Repeat it: "); send(q, b"rootpw-42\r")
        check(wait_for(out, "root@sefar:/$ "), "logged in as root (stage 4)")
        mark = len(out)
        send(q, b"install\r")
        check(wait_for(out, "an earlier Sefar OS install, holds /disk"), "listed as an earlier install")
        send(q, f"install --yes {T}\r".encode())
        ok = wait_for(out, f"Done. Sefar OS is installed on {T}.", timeout=300)
        check(ok and f"{T} unmounted from /disk".encode() in out[mark:],
              "installed over the earlier install that held /disk")
    finally:
        q.kill()
        log4 = bytes(out)
finally:
    with open("build/test-install.log", "wb") as f:
        f.write(b"==== stage 1 ====\n" + log1 + b"\n==== stage 3 ====\n" + log3
                + b"\n==== stage 4 ====\n" + log4)

if failures:
    print(f"FAIL: install: {len(failures)} check(s) failed (log: build/test-install.log)")
    sys.exit(1)
print("PASS: install: all checks passed")
