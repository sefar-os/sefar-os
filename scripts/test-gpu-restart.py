#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The drawing services of a display driver (docs/gpu-generic-plan.md), in
QEMU with its standard card: the desktop draws through the driver, a killed
desktop's successor gets the services again with clean memory, and so does a
desktop after a new mode.

Usage: test-gpu-restart.py ISO [vtd] [two] [pointer]
ISO is built with CMDLINE_EXTRA="gpu=auto".
vtd: with an IOMMU, where the driver also maps the banks for its card.
two: with another card before it, which the firmware shows no picture on.
pointer: only the pointer service; ISO also built with SEFAR_TEST_POINTER=1,
where the driver says where a card's own pointer would be.
"""
import os, re, socket, subprocess, sys, tempfile, time

iso = os.path.abspath(sys.argv[1])
vtd, two, pointer = (w in sys.argv[2:] for w in ("vtd", "two", "pointer"))
work = tempfile.mkdtemp(prefix="sefar-gpu-")
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "gpu: " + what, flush=True)
    fails += not ok
    if not ok:  # each step needs the one before
        screen("failed.ppm")
        sys.exit(1)


ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                      "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                      "-nic", "none", "-display", "none", "-no-reboot",
                      *(["-device", "intel-iommu"] if vtd else []),
                      *(["-vga", "none", "-device", "virtio-gpu-pci,addr=2", "-device", "VGA,addr=3,id=shown"] if two else []),
                      "-chardev", "socket,id=s,path=serial.sock,server=on,wait=off,logfile=serial.log",
                      "-serial", "chardev:s", "-monitor", "unix:mon.sock,server=on,wait=off"], cwd=work)


def log():
    try:
        return open(f"{work}/serial.log", "rb").read().decode("utf-8", "replace")
    except OSError:
        return ""


def wait(pattern, count=1, timeout=45):
    """The `count`-th match of `pattern` in the serial log, or None."""
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        found = list(re.finditer(pattern, log()))
        if len(found) >= count:
            return found[count - 1]
        time.sleep(0.3)
    return None


def connect(name):
    s = socket.socket(socket.AF_UNIX)
    here = os.getcwd()
    os.chdir(work)  # a socket's path is limited to about 100 bytes
    s.connect(name)
    os.chdir(here)
    return s


def screen(name):
    mon.sendall(f"screendump {name}{' shown' if two else ''}\n".encode())
    time.sleep(1.5)


def terminal(text):
    """Type into the desktop's Terminal: at the start Welcome is in front,
    then System Monitor, then the Terminal."""
    for _ in range(2):
        mon.sendall(b"sendkey alt-tab\n")
        time.sleep(1)
    keys(text)


def move(dx, dy):
    mon.sendall(f"mouse_move {dx} {dy}\n".encode())
    time.sleep(0.05)


def drawn_pointer(name, x, y):
    """Is the desktop's own arrow in the picture at x, y?"""
    screen(name)
    with open(f"{work}/{name}", "rb") as f:
        f.readline()
        width = int(f.readline().split()[0])
        f.readline()
        data = f.read()
    at = lambda dx, dy: data[((y + dy) * width + x + dx) * 3:][:3]
    # The arrow's left edge is dark all the way down, white inside.
    return all(at(0, d) == b"\x06\x0a\x10" for d in range(12)) and at(1, 4) == b"\xff\xff\xff"


def test_pointer():
    places = lambda: [(int(x), int(y)) for x, y in re.findall(r"pointer at (\d+) (\d+)", log())]
    check(wait(r"pointer at \d+ \d+") is not None, "the desktop uses the card's pointer")
    time.sleep(2)
    for _ in range(40):
        move(5, 3)
    time.sleep(0.5)
    x, y = places()[-1]
    check(x > places()[0][0] and y > places()[0][1], f"it follows the mouse to {x},{y}")
    check(not drawn_pointer("card.ppm", x, y), "the desktop draws none of its own")
    # At the corner the test driver gives up.
    for _ in range(80):
        move(-50, -50)
    time.sleep(0.5)
    check(places()[-1] == (0, 0), "to the corner")
    count = len(places())
    for _ in range(20):
        move(10, 10)
    time.sleep(1)
    check(len(places()) == count, "a pointer the card refused is not asked for again")
    # The mouse went right and down the same way: find the arrow.
    check(any(drawn_pointer("own.ppm", d, d) for d in (200, 199, 201)) or arrow("own.ppm"),
          "and the desktop draws its own")


def arrow(name):
    with open(f"{work}/{name}", "rb") as f:
        f.readline()
        width = int(f.readline().split()[0])
        f.readline()
        data = f.read()
    dark, white = b"\x06\x0a\x10", b"\xff\xff\xff"
    for y in range(0, 780):
        for x in range(0, width - 2):
            i = (y * width + x) * 3
            if data[i:i + 3] == dark and all(data[i + d * width * 3:][:3] == dark for d in range(1, 12)) \
                    and data[i + 4 * width * 3 + 3:][:3] == white:
                return (x, y)
    return None


def keys(text):
    names = {" ": "spc", "\n": "ret", "-": "minus", "/": "slash", ".": "dot"}
    for c in text:
        mon.sendall(f"sendkey {names.get(c, c)}\n".encode())
        time.sleep(0.08)


try:
    time.sleep(1)
    mon, serial = connect("mon.sock"), connect("serial.sock")
    offer = r"services 0x1f hardware 0x10" if pointer else r"services 0xf hardware 0x0"
    check(wait(offer) is not None, "the driver offers its services")
    if two:
        check(re.search(r"claimed 00:03\.0", log()) is not None, "it took the card with the screen")
    first = wait(r"pid (\d+) maps the scene of generation (\d+)")
    check(first is not None, "the desktop draws through the driver")
    if pointer:
        test_pointer()
        sys.exit(fails != 0)
    time.sleep(4)
    # This is a death, not an
    # exit: the kernel has to clean up by itself.
    terminal(f"kill {first[1]}\n")
    ended = wait(r"generation (\d+) ended: present=(\d+) layer=\d+ tint=\d+ page=\d+ failures=(\d+)")
    check(ended is not None and int(ended[2]) > 0 and ended[3] == "0",
          f"it presented pictures without a failure ({ended and ended[0]})")
    check(wait(r"services 0xf hardware 0x0", 2) is not None, "its end renews the services")
    # The first login of this throwaway machine sets root's password.
    # (A line of the kernel may follow the first prompt.)
    for prompt, line in [("login: ", "root"), ("New password: $", "test-only-1"),
                         ("Repeat it: $", "test-only-1"), (r"root@sefar:/\$ $", "desktop")]:
        check(wait(prompt) is not None, f"the console asks {prompt!r}")
        serial.sendall(line.encode() + b"\r")
    second = wait(r"pid (\d+) maps the scene of generation (\d+)", 2)
    check(second is not None and int(second[2]) > int(first[2]) and second[1] != first[1],
          "the next desktop draws through the driver again")
    time.sleep(4)
    terminal("display mode 1024 768\n")
    third = wait(r"pid (\d+) maps the scene of generation (\d+)", 3)
    check(third is not None and int(third[2]) > int(second[2]), "and again in a new mode")
    time.sleep(4)
    screen("after.ppm")
    with open(f"{work}/after.ppm", "rb") as f:
        f.readline()
        size = f.readline().split()
        f.readline()
        picture = f.read()
    check(size == [b"1024", b"768"] and len(set(picture[::997])) > 20, "the screen shows it")
    end = wait(r"generation \d+ ended: present=(\d+) .*failures=(\d+)", 2, 5)
    check(end is not None and int(end[1]) > 0 and end[2] == "0", "the second desktop presented too")
    taken = re.findall(r"(\d+) banks taken back, (\d+) KiB still given", log())
    if vtd:
        check(re.search(r"\[iommu\] VT-d unit", log()) is not None, "the card is behind the IOMMU")
        check(len(taken) >= 2 and all(t == ("3", "0") for t in taken),
              f"every picture's banks are taken back from the card {taken}")
    else:
        check(not taken, "no IOMMU: no memory for the card")
    check(not re.search(r"PANIC|did not answer in|request 0x\w+ refused", log()), "no failure in the log")
finally:
    q.kill()
    print(f"log: {work}/serial.log", flush=True)
sys.exit(fails != 0)
