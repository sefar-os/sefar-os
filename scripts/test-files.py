#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The Files window with a slow USB drive, in QEMU: several things selected at
once, and copying, moving and deleting them beside the desktop. A person who
is not root is logged in, so what they may not do is tried too.

"copy":
  1. Several are selected (Ctrl+A) and copied to the drive while the pointer
     and the windows go on: the picture of the screen changes, and no pass of
     the desktop's loop takes as long as a write to the drive.
  2. The copies are the same, byte by byte.
  3. Copying is stopped by its button: the half copied file is taken away
     again, the original is still there.
  4. The drive is pulled out while it is written: the window says so, and the
     desktop goes on.

"select":
  0. (Both) Shift and Ctrl held with the mouse select several.
  5. A frame dragged over the items selects them; the ticks add one and take
     one away. Only those are moved to the Trash.
  6. Several are cut and pasted on the drive: they are there, and no longer
     in the home.
  7. Another person's private file is refused, and nothing of it is copied.

"stall":
  8. The drive takes nothing for nine seconds in the middle of a copy, as a
     nearly full stick does: every file arrives whole, and the last thing the
     drive is told is to save what it still has in its own memory.

The password below is only this test's. Pictures of each step are left in
build/files-test. Positions are those of a 1280 x 800 screen, in English.

Usage: test-files.py ISO [copy|select|stall]
ISO: built with CMDLINE_EXTRA=installed (build/login.iso).
"""
import os, random, re, shutil, socket, struct, subprocess, sys, tempfile, time, zlib

iso, only = sys.argv[1], sys.argv[2:]
out = "build/files-test"
PASSWORD = "test1234"
HOME = "home/mimi"
DOCUMENTS, PICTURES, STICK = (134, 224), (134, 326), (134, 491)
FIRST = (373, 235)
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "files: " + what, flush=True)
    fails += not ok


class Machine:
    """A computer with mimi's account, `files` (path in the home: (bytes, uid,
    mode)) and an empty USB drive."""

    def __init__(self, name, files, *devices):
        self.name = name
        self.dir = tempfile.mkdtemp(prefix="sefar-files-")
        d = self.dir
        self.disk, self.stick, self.serial, self.sock = f"{d}/disk", f"{d}/stick", f"{d}/serial", f"{d}/mon"
        for path, label, blocks in [(self.disk, "SEFAR", 262144), (self.stick, "STICK", 524288)]:
            subprocess.run(["mkfs.fat", "-F", "32", "-n", label, "-C", path, str(blocks)], check=True,
                           stdout=subprocess.DEVNULL)
        folders = sorted({os.path.dirname(p) for p in files})
        subprocess.run(["mmd", "-i", self.disk, "::/home", f"::/{HOME}"] + [f"::/{HOME}/{f}" for f in folders],
                       check=True)
        owners = "".join(f"1000 700 /disk/{HOME}/{f}\n" for f in folders)
        for path, (data, uid, mode) in files.items():
            self.put(data, f"{HOME}/{path}")
            owners += f"{uid} {mode} /disk/{HOME}/{path}\n"
        self.put(owners.lower().encode(), "perms")
        self.put(b"lang en\nkeyboard en\ntheme dark\n", "desktop.cfg")
        ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                                "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
        self.began = time.time()
        self.q = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", os.environ.get("MEM", "1G"), "-smp", "2",
             "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
             "-drive", f"file={self.disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
             "-device", "qemu-xhci,id=xhci", "-drive", f"file={self.stick},format=raw,if=none,id=stick",
             "-device", "usb-storage,bus=xhci.0,drive=stick,id=usbstick",
             "-display", "none", "-serial", f"file:{self.serial}", "-monitor", f"unix:{self.sock},server,nowait",
             "-no-reboot", *devices])
        self.check(self.wait_log("took over the screen", 240), "the desktop starts")
        time.sleep(10)
        self.keys(f"mimi\t{PASSWORD}\t{PASSWORD}\n")
        self.check(self.wait_log("first run: account mimi created"), "an account is made")
        time.sleep(6)

    def check(self, ok, what):
        check(ok, f"{self.name}: {what}")

    def put(self, data, path):
        subprocess.run(["mcopy", "-i", self.disk, "-", f"::/{path}"], input=data, check=True)

    def read(self, path, image=None):
        r = subprocess.run(["mcopy", "-n", "-i", image or self.disk, f"::/{path}", "-"], stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL)
        return r.stdout if r.returncode == 0 else None

    def names(self, image, folder=""):
        r = subprocess.run(["mdir", "-b", "-i", image, f"::/{folder}"], stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL)
        return sorted(n.rstrip("/").rsplit("/", 1)[-1] for n in r.stdout.decode().split("\n") if n.strip())

    def log(self):
        return open(self.serial, "rb").read().decode("utf-8", "replace") if os.path.exists(self.serial) else ""

    def wait(self, ready, timeout):
        end = time.time() + timeout
        while time.time() < end and self.q.poll() is None:
            if ready():
                return True
            time.sleep(0.5)
        return bool(ready())

    def wait_log(self, text, timeout=30):
        return self.wait(lambda: text in self.log(), timeout)

    def mon(self, *cmds, pause=0.05):
        s = socket.socket(socket.AF_UNIX)
        s.connect(self.sock)
        for c in cmds:
            s.sendall((c + "\n").encode())
            time.sleep(pause)
        time.sleep(0.2)
        s.close()

    def to(self, x, y):
        # PS/2 is relative: to the top-left corner first, then in small steps.
        steps = ["mouse_move -100 -100"] * 30
        while x > 0 or y > 0:
            dx, dy = min(x, 20), min(y, 20)
            steps.append(f"mouse_move {dx} {dy}")
            x, y = x - dx, y - dy
        self.mon(*steps, pause=0.02)

    def click(self, at, button=1):
        self.to(*at)
        self.mon(f"mouse_button {button}", "mouse_button 0", pause=0.1)
        time.sleep(1)

    def drag(self, a, b):
        self.to(*a)
        dx, dy = b[0] - a[0], b[1] - a[1]
        n = max(abs(dx), abs(dy)) // 15 + 1
        at = lambda k: (dx * k // n, dy * k // n)
        moves = [f"mouse_move {at(k + 1)[0] - at(k)[0]} {at(k + 1)[1] - at(k)[1]}" for k in range(n)]
        self.mon("mouse_button 1", *moves, pause=0.05)
        time.sleep(1)
        self.screen("band")
        self.mon("mouse_button 0")
        time.sleep(1)

    def keys(self, text):
        names = {" ": "spc", ".": "dot", "-": "minus", "\n": "ret", "\t": "tab", "/": "slash", ">": "shift-dot"}
        self.mon(*[f"sendkey {names.get(c, c)}" for c in text], pause=0.15)

    def key(self, *names):
        for name in names:
            self.mon(f"sendkey {name}")
            time.sleep(1.2)

    def start(self, app):
        """Open a program by its name in Start."""
        self.key("esc", "meta_l")
        self.keys(app + "\n")
        time.sleep(3)

    def screen(self, name):
        ppm = f"{self.dir}/s.ppm"
        if os.path.exists(ppm):
            os.remove(ppm)
        self.mon(f"screendump {ppm}")
        size = -1
        while not os.path.exists(ppm) or os.path.getsize(ppm) != size or size <= 0:
            size = os.path.getsize(ppm) if os.path.exists(ppm) else -1
            time.sleep(0.2)
        d = open(ppm, "rb").read()
        m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
        w, h, px = int(m[1]), int(m[2]), d[m.end():]
        rows = b"".join(b"\0" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))
        chunk = lambda t, b: struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
        with open(f"{out}/{self.name}-{name}.png", "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                    + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))
        return px

    def slow(self, rate):
        """The drive writes so many bytes a second (0: as fast as it can)."""
        self.mon(f"block_set_io_throttle stick 0 0 {rate} 0 0 0")

    def click_with(self, held, at):
        """A click while a key of the keyboard is held."""
        self.to(*at)
        self.mon(f"sendkey {held} 1200", pause=0.4)
        self.mon("mouse_button 1", "mouse_button 0", pause=0.1)
        time.sleep(1.5)

    def longest_pass(self):
        """The longest pass of the desktop's loop since the start: how many
        ms, and how many seconds after the start."""
        self.start("terminal")
        self.keys("cat /proc/sefar-locks > /tmp/l\n")
        self.keys("cat /tmp/l > /disk/home/mimi/locks\n")
        time.sleep(3)
        text = (self.read(f"{HOME}/locks") or b"").decode()
        with open(f"{out}/{self.name}-locks.txt", "w") as f:
            f.write(text)
        m = re.search(r"longest pass of its loop: ([\d.]+) ms \(([\d.]+) s after boot", text)
        return (float(m[1]), float(m[2])) if m else (1e9, 1e9)

    def end(self):
        if self.q.poll() is None:
            time.sleep(6)
            self.q.kill()
            self.q.wait()
        images = [self.disk] if self.name == "copy" else [self.disk, self.stick]  # its drive was pulled out
        for image in images:
            r = subprocess.run(["fsck.fat", "-n", image], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            self.check(r.returncode == 0, f"fsck.fat finds nothing wrong on the {os.path.basename(image)}"
                       + (r.stdout.decode("utf-8", "replace")[-400:] if r.returncode else ""))
        shutil.copy(self.serial, f"{out}/{self.name}.log")
        shutil.rmtree(self.dir, ignore_errors=True)


def noise(n, seed):
    return random.Random(seed).randbytes(n)


def copy():
    files = {f"Pictures/p{n}.bin": (noise(150_000 + n * 1000, n), 1000, 600) for n in range(1, 5)}
    big = noise(3_000_000, 9)
    files["Documents/big.bin"] = (big, 1000, 600)
    m = Machine("copy", files)
    try:
        m.slow(150_000)
        m.start("files")
        m.click(PICTURES)
        # Ctrl on this keyboard too: the first two, and only those.
        m.click(FIRST)
        m.click_with("ctrl", item(1))
        m.screen("0-held")
        m.key("ctrl-c")
        m.click(DOCUMENTS)
        m.key("ctrl-v")
        two = lambda: [n for n in m.names(m.disk, f"{HOME}/Documents") if n.startswith("p")]
        m.check(m.wait(lambda: len(two()) >= 2, 15) and two() == ["p1.bin", "p2.bin"],
                f"Ctrl with the mouse selects two ({two()})")
        m.click(PICTURES)
        m.key("ctrl-a", "ctrl-c")
        m.screen("1-selected")
        m.click(STICK)
        m.to(300, 760)
        copying = time.time() - m.began
        m.mon("sendkey ctrl-v")
        time.sleep(2)
        before = m.screen("2-copying")
        m.mon(*["mouse_move 20 -10"] * 25, pause=0.02)
        time.sleep(1)
        m.check(m.screen("3-copying") != before, "the screen goes on while the drive is written")
        want = {p.split("/")[1]: d for p, (d, _, _) in files.items() if p.startswith("Pictures")}
        same = lambda: all(m.read(n, m.stick) == d for n, d in want.items())
        m.check(m.wait(same, 120), "four files are copied, the same byte by byte")
        time.sleep(3)
        m.screen("4-copied")

        # Stopped half way.
        m.click(DOCUMENTS)
        m.click(FIRST)
        m.key("ctrl-c")
        m.click(STICK)
        m.key("ctrl-v")
        time.sleep(3)
        m.screen("5-big")
        half = "big.bin" in m.names(m.stick)
        m.click(CANCEL)
        m.check(half and m.wait(lambda: "big.bin" not in m.names(m.stick), 60), "stopped: the half copy is gone")
        m.check(m.read(f"{HOME}/Documents/big.bin") == big, "stopped: the original is as it was")
        time.sleep(2)
        m.screen("6-stopped")
        # Making the account takes longer than anything that comes later.
        ms, at = m.longest_pass()
        m.check(ms < 500 or at < copying - 15, f"the desktop never waited for the drive (longest pass {ms:.0f} ms, "
                f"{at:.0f} s after boot; copying began {copying:.0f} s after the start)")

        # Pulled out while it is written.
        m.start("files")
        m.click(STICK)
        m.key("ctrl-v")
        time.sleep(3)
        m.mon("device_del usbstick")
        time.sleep(8)
        before = m.screen("7-pulled")
        m.start("files")
        m.check(m.screen("8-after") != before and m.q.poll() is None, "the drive is pulled out: the desktop goes on")
        m.check("panic" not in m.log().lower(), "no kernel panic")
    finally:
        m.end()


def select():
    files = {f"Pictures/p{n}.bin": (noise(5000 + n, n), 1000, 600) for n in range(1, 7)}
    files["Documents/theirs.bin"] = (noise(4000, 50), 1001, 600)
    files["Documents/mine.bin"] = (noise(4000, 51), 1000, 600)
    # Its keys come from a USB keyboard; those of "copy" from a PS/2 one.
    m = Machine("select", files, "-device", "usb-kbd,bus=xhci.0")
    try:
        there = lambda: m.names(m.disk, f"{HOME}/Pictures")
        m.start("files")
        m.click(PICTURES)
        m.screen("1-pictures")
        # Shift: from p2 to p4; Ctrl takes p3 away and adds p6.
        m.click(item(1))
        m.click_with("shift", item(3))
        m.click_with("ctrl", item(2))
        m.click_with("ctrl", item(5))
        m.screen("1b-held")
        m.key("ctrl-c")
        m.click(DOCUMENTS)
        m.key("ctrl-v")
        docs = lambda: [n for n in m.names(m.disk, f"{HOME}/Documents") if n.startswith("p")]
        m.check(m.wait(lambda: len(docs()) >= 3, 15) and docs() == ["p2.bin", "p4.bin", "p6.bin"],
                f"Shift and Ctrl with the mouse select p2, p4 and p6 ({docs()})")
        m.click(PICTURES)
        # A frame from under the second row's end up to the first item of it:
        # the items are in rows of four.
        m.drag((960, 600), (420, 390))
        m.screen("2-framed")
        # The tick of the first item adds it; p5's own takes it away again.
        m.click(TICK)
        m.click((TICK[0], TICK[1] + 166))
        m.screen("3-ticked")
        m.key("delete")
        m.check(m.wait(lambda: len(there()) == 4, 10) and there() == ["p2.bin", "p3.bin", "p4.bin", "p5.bin"],
                f"the frame and the ticks: only p1 and p6 go to the Trash ({there()})")
        m.check(m.names(m.disk, f"{HOME}/.trash/files") == ["p1.bin", "p6.bin"], "they are in the Trash")

        m.key("ctrl-a", "ctrl-x")
        m.click(STICK)
        m.key("ctrl-v")
        rest = {f"p{n}.bin": files[f"Pictures/p{n}.bin"][0] for n in range(2, 6)}
        m.check(m.wait(lambda: not there(), 30), "cut and pasted: they are gone from the home")
        m.check(all(m.read(n, m.stick) == d for n, d in rest.items()), "and are on the drive, the same")
        m.screen("4-moved")

        m.click(DOCUMENTS)
        m.key("ctrl-a", "ctrl-c")
        m.click(STICK)
        m.key("ctrl-v")
        time.sleep(5)
        m.screen("5-refused")
        now = m.names(m.stick)
        m.check("mine.bin" in now and "theirs.bin" not in now, f"another's private file is not copied ({now})")
    finally:
        m.end()


def stall():
    files = {f"Pictures/s{n}.png": (random.randbytes(size), 1000, 600)
             for n, size in enumerate([121448, 131092, 129315, 131541, 104810])}
    trace = f"{out}/stall-trace"
    m = Machine("stall", files, "-trace", "scsi_req_parsed", "-D", trace)
    try:
        m.slow(150_000)
        m.start("files")
        m.click(PICTURES)
        m.key("ctrl-a", "ctrl-c")
        m.click(STICK)
        m.key("ctrl-v")
        time.sleep(1.2)
        m.slow(4_000)
        time.sleep(9)
        m.screen("6-stalled")
        m.slow(0)
        same = lambda: [m.read(p.split("/")[1], m.stick) == d for p, (d, _, _) in files.items()]
        m.check(m.wait(lambda: all(same()), 20), f"a drive that stops for a while gets every file whole ({same()})")
        time.sleep(2)
        told = re.findall(r"command (\d+) ", open(trace).read())
        m.check(told[-1] == "53" and "42" in told, f"it is told to save its cache last ({told[-4:]})")
        m.check("no answer to command" not in m.log(), "and was not given up")
    finally:
        m.end()


def item(n):
    """Where the item `n` of a folder is: rows of four."""
    return FIRST[0] + n % 4 * 176, FIRST[1] + n // 4 * 166


# The first item's tick, and the button of the window that shows a copy.
TICK, CANCEL = (307, 192), (790, 453)
if not only:
    shutil.rmtree(out, ignore_errors=True)  # the pictures of the last run
os.makedirs(out, exist_ok=True)
for test in [copy, select, stall]:
    if not only or test.__name__ in only:
        test()
sys.exit(1 if fails else 0)
