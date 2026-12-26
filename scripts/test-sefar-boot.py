#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Sefar Boot, the UEFI loader (boot/sefar-boot), from every kind of disk.

The ISO is started as a CD and as a USB drive. Its kernel and initrd are also
put on FAT disks as the installer lays them out, to test the menu and the
error messages. Where build/limine is there (a build with LOADER=limine
fetches it), the memory map each loader gives the kernel is compared too.
Usage: test-sefar-boot.py ISO
"""
import concurrent.futures, os, re, shutil, socket, subprocess, sys, tempfile, time

iso = sys.argv[1]
tmp = tempfile.mkdtemp()
OVMF = os.environ.get("OVMF_CODE") or next(
    p for p in ("/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/local/share/qemu/edk2-x86_64-code.fd",
                "/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/OVMF/OVMF_CODE.fd") if os.path.exists(p))
BOOTED = "Sefar OS booted"
failures = []

def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": sefar-boot: " + what, flush=True)
    if not ok:
        failures.append(what)

def run(*cmd, **kw):
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **kw)

run("xorriso", "-osirrox", "on", "-indev", iso, "-extract", "/boot", f"{tmp}/boot")
run("chmod", "-R", "u+w", f"{tmp}/boot")
kernel = open(f"{tmp}/boot/kernel", "rb").read()
SEFAR = os.path.exists(f"{tmp}/boot/sefar/boot.conf")

def menu(extra="", timeout=0, default=2):
    text = open("boot/limine.conf").read().replace("@TIMEOUT@", str(timeout)).replace("@DEFAULT@", str(default))
    return re.sub(r"(?m)^( *cmdline: .*)$", rf"\1 {extra}".rstrip(), text)

def fat_disk(name, conf, loader="sefar", kernel_file=None, conf_name="boot/sefar/boot.conf"):
    """A disk with one FAT partition's contents (no partition table)."""
    d = f"{tmp}/{name}.img"
    size = sum(os.path.getsize(f"{tmp}/boot/{f}") for f in ("kernel", "initrd.tar.gz"))
    with open(d, "wb") as f:
        f.truncate((size // (1 << 20) + 48) << 20)
    efi = "build/sefar-boot.efi" if loader == "sefar" else "build/limine/BOOTX64.EFI"
    with open(f"{tmp}/{name}.conf", "w") as f:
        f.write(conf)
    run("mformat", "-i", d, "-F", "::")
    run("mmd", "-i", d, "::/EFI", "::/EFI/BOOT", "::/boot", "::/" + os.path.dirname(conf_name))
    run("mcopy", "-i", d, efi, "::/EFI/BOOT/BOOTX64.EFI")
    run("mcopy", "-i", d, f"{tmp}/{name}.conf", "::/" + conf_name)
    if kernel_file != "":
        run("mcopy", "-i", d, kernel_file or f"{tmp}/boot/kernel", "::/boot/kernel")
    run("mcopy", "-i", d, f"{tmp}/boot/initrd.tar.gz", "::/boot/initrd.tar.gz")
    return ["-drive", f"file={d},format=raw,if=none,id=d", "-device", "nvme,serial=sefar,drive=d"]

def boot(name, disk, until=BOOTED, mem="1G", cpus=2, keys=(), timeout=110):
    """Start QEMU until `until` is in the serial log; the log. `keys` are
    pressed on the keyboard, a second apart, once the loader runs."""
    log, mon = f"{tmp}/{name}.log", f"{tmp}/{name}.sock"
    q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", mem, "-smp", str(cpus),
                          "-drive", f"if=pflash,format=raw,readonly=on,file={OVMF}", "-nic", "none",
                          "-display", "none", "-no-reboot", "-serial", f"file:{log}",
                          "-monitor", f"unix:{mon},server,nowait", *disk],
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    text, keys = "", list(keys)
    try:
        end = time.time() + timeout
        while time.time() < end and q.poll() is None:
            time.sleep(0.3)
            if os.path.exists(log):
                text = open(log, "rb").read().decode("utf-8", "replace")
            if until in text or "[panic]" in text:
                break
            if keys and "[sefar-boot] screen" in text:
                time.sleep(1)
                with socket.socket(socket.AF_UNIX) as s:
                    s.connect(mon)
                    s.sendall(f"sendkey {keys.pop(0)}\n".encode())
                    time.sleep(0.2)
    finally:
        q.kill(); q.wait()
    return text

def pages(text):
    """The memory map in a log: {page: kind}, RAM only."""
    out = {}
    for base, length, kind in re.findall(r"\[map\] (0x[0-9a-f]+) (0x[0-9a-f]+) (\d)", text):
        base, length = int(base, 16), int(length, 16)
        if base < 1 << 32:
            for p in range(base >> 12, (base + length) >> 12):
                out[p] = int(kind)
    return out

def test_cd():
    t = boot("cd", ["-cdrom", iso], mem="256M")
    check("[boot] bootloader: Sefar Boot" in t and BOOTED in t, "starts from the CD with 256 MiB")
    check("[install] boot disk: none" in t, "a CD is no boot disk")
    check("framebuffer console 160x50" in t, "the screen is 1280x800")
    check("[smp] 2 CPU(s) online" in t, "2 CPUs")

def test_usb():
    usb = f"{tmp}/usb.img"
    shutil.copyfile(iso, usb)
    t = boot("usb", ["-device", "qemu-xhci,id=x", "-drive", f"file={usb},format=raw,if=none,id=u",
                     "-device", "usb-storage,bus=x.0,drive=u"], mem="4G", cpus=4)
    check("[boot] bootloader: Sefar Boot" in t and BOOTED in t, "starts from a USB drive with 4 GiB")
    check("[install] boot disk: usb0" in t, "knows the USB drive it started from")
    check("[smp] 4 CPU(s) online" in t, "4 CPUs")

def test_menu():
    # Four entries, the second is the default: Up, Up wraps to the last.
    disk = fat_disk("menu", menu(timeout=5))
    t = boot("menu", disk, keys=["up", "up", "ret"])
    check('starting "Sefar OS Desktop (boot log)"' in t and 'command line "mode=desktop gpu=auto verbose"' in
          boot_mode(t, disk), "arrow keys and Enter choose an entry")

def boot_mode(t, disk):
    # "[boot] mode:" comes just after "booted": wait for it if it was cut.
    return t if "[boot] mode:" in t else boot("menu2", disk, until="[boot] mode:", keys=["up", "up", "ret"])

def test_countdown():
    t = boot("count", fat_disk("count", menu(timeout=2, default=3)), until="[boot] mode:")
    check("[boot] mode: server" in t, "the default entry starts by itself after the wait")

def test_errors():
    with open(f"{tmp}/short", "wb") as f:
        f.write(kernel[:1 << 20])  # inside the code (debug information ends the file)
    for name, conf, k, want in (
            ("nokernel", menu(), "", "/boot/kernel: not found on the boot disk"),
            ("short", menu(), f"{tmp}/short", "the kernel file ends early"),
            ("noconf", "timeout: 0\n", None, "the boot menu has no entries")):
        t = boot(name, fat_disk(name, conf, kernel_file=k), until="cannot start:", timeout=60)
        check(f"cannot start: {want}" in t, f"says what is wrong: {want}")

def test_map():
    ours = boot("ours", fat_disk("ours", menu("boot-map")), mem="512M")
    lim = boot("limine", fat_disk("limine", menu("boot-map"), "limine", conf_name="boot/limine/limine.conf"), mem="512M")
    a, b = pages(ours), pages(lim)
    check(len(a) > 100000 and len(b) > 100000, "both loaders give a memory map")
    # Free memory, the loader's and the files' may differ; what belongs to
    # the firmware, and the screen, may not.
    free = {0, 5, 6}
    bad = [p for p in a.keys() | b.keys()
           if a.get(p) != b.get(p) and not (a.get(p) in free and b.get(p) in free)]
    check(not bad, f"firmware memory is as Limine says ({len(bad)} pages differ {[hex(p) for p in sorted(bad)[:4]]})")
    usable = [sum(k == 0 for k in m.values()) for m in (a, b)]
    check(usable[0] >= usable[1] * 0.98, f"usable memory: {usable[0] // 256} MiB, Limine {usable[1] // 256} MiB")

LIMINE = os.path.exists("build/limine/BOOTX64.EFI")
tests = ([test_menu, test_countdown, test_errors] + ([test_map] if LIMINE else [])
         + ([test_cd, test_usb] if SEFAR else []))
try:
    with concurrent.futures.ThreadPoolExecutor(int(os.environ.get("TEST_JOBS", "2"))) as pool:
        for f in [pool.submit(t) for t in tests]:
            f.result()
finally:
    os.makedirs("build", exist_ok=True)
    with open("build/test-sefar-boot.log", "w") as out:
        for f in sorted(os.listdir(tmp)):
            if f.endswith(".log"):
                out.write(f"==== {f} ====\n" + open(f"{tmp}/{f}", errors="replace").read() + "\n")
    shutil.rmtree(tmp, ignore_errors=True)
if failures:
    print(f"FAIL: sefar-boot: {len(failures)} check(s) failed (log: build/test-sefar-boot.log)")
    sys.exit(1)
print("PASS: sefar-boot: all checks passed" + ("" if SEFAR else " (CD and USB need an ISO made with LOADER=sefar)")
      + ("" if LIMINE else " (memory maps not compared: no build/limine)"))
