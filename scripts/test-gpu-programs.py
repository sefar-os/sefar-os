#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Programs that draw with the card (docs/gpu-3d-plan.md, step B), in QEMU
with a test driver that draws on the CPU: what `p3test gpu` tries, against
the kernel. What a real card does with it is tested by its driver.

Usage: test-gpu-programs.py ISO [vtd]
ISO: SEFAR_TEST_PROGRAMS=1 make iso MODE=server BOOT_MENU_TIMEOUT=0 ISO=...
vtd: with an IOMMU, where the programs' memory is also given to the card.
"""
import os, re, subprocess, sys, threading, time

iso, vtd = os.path.abspath(sys.argv[1]), "vtd" in sys.argv[2:]
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "gpu programs: " + what, flush=True)
    fails += not ok


ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                      "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                      "-nic", "none", "-display", "none", "-no-reboot", "-serial", "stdio", "-monitor", "none",
                      *(["-device", "intel-iommu"] if vtd else [])],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
threading.Thread(target=lambda: [out.extend(c) for c in iter(lambda: q.stdout.read1(4096), b"")],
                 daemon=True).start()


def wait(pattern, timeout):
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        if re.search(pattern, out.decode("utf-8", "replace")):
            return True
        time.sleep(.2)
    return False


def line(text):
    for b in text.encode() + b"\r":
        q.stdin.write(bytes([b]))
        q.stdin.flush()
        time.sleep(.03)


try:
    check(wait("login: ", 120), "the system starts")
    for prompt, text in [("", "root"), ("New password: $|Choose one now", "test-only-1"), ("Repeat it: ", "test-only-1")]:
        wait(prompt, 30)
        time.sleep(.5)
        line(text)
    check(wait(r"root@sefar:/\$ ", 30), "root logs in")
    line("p3test gpu && echo ALL-RIGHT || echo NOT-RIGHT")
    wait(r"\n(ALL|NOT)-RIGHT", 180)
    text = out.decode("utf-8", "replace")
    for what in re.findall(r"^ok gpu: (.*?)\r?$", text, re.M):
        check(True, what)
    # An image older than this part would pass without it.
    check("ok gpu: levels, cube textures, mixing and parts" in text, "the room was tried")
    check("ok gpu: several draws in one order" in text, "several draws in one order were tried")
    check(re.search(r"\nALL-RIGHT", text) is not None, "p3test gpu, all of it")
    check(len(re.findall(r"did not answer in 100 ticks: stopped", text)) <= 1 and "PANIC" not in text, "no panic")
    print("\n".join(l for l in text.splitlines()[-400:] if re.search(r"^\[(audit|gfx|iommu)\]|PANIC|fault", l))[-3000:])
finally:
    q.kill()
    open("build/gpu-programs%s.log" % ("-vtd" if vtd else ""), "wb").write(out)
sys.exit(1 if fails else 0)
