#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The basic apps on the desktop, as a person uses them, in QEMU
(docs/basic-apps-plan.md). The most uncertain first:

  1. Start opens the text editor, isolated; what is typed is saved through
     the desktop's own window. The file is read from the disk afterwards.
  2. The clipboard: the text is selected, copied and pasted by the keys.
  3. A picture of an area of the screen, compared point by point with the
     same area as QEMU sees it.
  4. Its card opens it in the picture viewer, isolated. It is copied by
     the card's button in English, by the viewer (Ctrl+C) in Arabic.
  5. The picture is pasted in Files: the file is the one captured.
  6. The Print Screen key opens the tool too, and not on a held key.

  7. In English also: a picture of a window (over a program's own window),
     of the whole screen and after 3 seconds; several lines pasted in the
     Terminal ask first; the text pasted in Start; and no picture is taken
     on the lock screen.

Before them, each app at its four sizes (as it opens, the smallest, half the
screen, maximised), for the pictures; and two icons are put on the desktop,
by the right button and by dragging from Start.

Pictures of each step are left in build/basic-apps/THEME-LANG to be looked
at: that the windows look right is for a person to say.

Usage: test-basic-apps.py ISO [dark|light] [en|ar]
MEM=4G for an ISO with Sefar Browser in it.
"""
import os, re, shutil, socket, struct, subprocess, sys, tempfile, time, zlib

iso = sys.argv[1]
theme, lang = (sys.argv[2:4] + ["dark", "en"][len(sys.argv[2:4]):])
out = f"build/basic-apps/{theme}-{lang}"
shutil.rmtree(out, ignore_errors=True)  # the pictures of the last run
os.makedirs(out)
work = tempfile.mkdtemp(prefix="sefar-basic-")
sock = f"{work}/mon"
fails = 0
TEXT = "sefar text 123"


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "basic-apps: " + what, flush=True)
    fails += not ok


disk = f"{work}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True, stdout=subprocess.DEVNULL)
with open(f"{work}/desktop.cfg", "w") as f:
    f.write(f"lang {lang}\nkeyboard en\ntheme {theme}\n")
subprocess.run(["mcopy", "-i", disk, f"{work}/desktop.cfg", "::/desktop.cfg"], check=True)
subprocess.run(["mmd", "-i", disk, "::/Documents", "::/Pictures"], check=True)
with open(f"{work}/demo.txt", "w") as f:
    f.write("Sefar OS text editor\nمحرر النصوص في Sefar OS\n\n" + "A longer line that wraps when the window is narrow. " * 4
            + "\nسطر عربي طويل يلتف حين تضيق النافذة. " * 3 + "\n")
subprocess.run(["mcopy", "-i", disk, f"{work}/demo.txt", "::/Documents/"], check=True)
for f in ["photo.jpg", "wall-dark.jpg", "wall-light.jpg"]:
    subprocess.run(["mcopy", "-i", disk, f"docs/design/basic-apps/{f}", "::/Pictures/"], check=True)
serial = f"{work}/serial.log"
ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", os.environ.get("MEM", "1G"), "-smp", "2",
                      "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                      "-drive", f"file={disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
                      "-display", "none", "-serial", f"file:{serial}", "-monitor", f"unix:{sock},server,nowait",
                      "-no-reboot"])


def log():
    return open(serial, "rb").read().decode("utf-8", "replace") if os.path.exists(serial) else ""


def wait_log(text, timeout=30, since=0):
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        if text in log()[since:]:
            return True
        time.sleep(0.5)
    return False


def mon(*cmds, pause=0.05):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    for c in cmds:
        s.sendall((c + "\n").encode())
        time.sleep(pause)
    time.sleep(0.2)
    s.close()


def move(x, y):
    steps = ["mouse_move -100 -100"] * 30
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        steps.append(f"mouse_move {dx} {dy}")
        x, y = x - dx, y - dy
    mon(*steps, pause=0.03)


def click(x, y, button=1):
    move(x, y)
    mon(f"mouse_button {button}", "mouse_button 0", pause=0.15)
    time.sleep(1)


KEYS = {" ": "spc", ".": "dot", "-": "minus", "\n": "ret", "+": "shift-equal", "*": "shift-8"}


def keys(text):
    mon(*[f"sendkey {KEYS.get(c, c)}" for c in text], pause=0.15)


def key(name):
    mon(f"sendkey {name}")
    time.sleep(1.5)


def drag(x, y, dx, dy):
    """Press at (x, y), move by that much, let go."""
    move(x, y)
    mon("mouse_button 1", pause=0.2)
    steps = []
    while dx or dy:
        a, b = max(-20, min(20, dx)), max(-20, min(20, dy))
        steps.append(f"mouse_move {a} {b}")
        dx, dy = dx - a, dy - b
    mon(*steps, pause=0.03)
    mon("mouse_button 0", pause=0.2)
    time.sleep(2)


def screen(name):
    """What is on the screen: (width, height, RGB); kept as a PNG file."""
    ppm = f"{work}/s.ppm"
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    size = -1
    while not os.path.exists(ppm) or os.path.getsize(ppm) != size or size <= 0:
        size = os.path.getsize(ppm) if os.path.exists(ppm) else -1
        time.sleep(0.3)
    d = open(ppm, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    w, h, px = int(m[1]), int(m[2]), d[m.end():]
    part = lambda k, b: struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b))
    rows = b"".join(b"\0" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))
    with open(f"{out}/{name}.png", "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                + part(b"IDAT", zlib.compress(rows, 1)) + part(b"IEND", b""))
    return w, h, px


def read_png(d):
    """The PNG files Sefar OS writes: RGB, 8 bits, filters 1 and 2 only."""
    w, h = struct.unpack(">II", d[16:24])
    at, z = 8, b""
    while at < len(d):
        n, kind = struct.unpack(">I4s", d[at:at + 8])
        z += d[at + 8:at + 8 + n] if kind == b"IDAT" else b""
        at += n + 12
    raw, rows, above = zlib.decompress(z), bytearray(), bytes(w * 3)
    for y in range(h):
        r = bytearray(raw[y * (w * 3 + 1):(y + 1) * (w * 3 + 1)])
        how, r = r[0], r[1:]
        for i in range(w * 3):
            r[i] = (r[i] + (above[i] if how == 2 else r[i - 3] if i >= 3 else 0)) & 255
        above = bytes(r)
        rows += r
    return w, h, bytes(rows)


def on_disk(path):
    r = subprocess.run(["mcopy", "-n", "-i", disk, "::/" + path, "-"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return r.stdout if r.returncode == 0 else None


def start(name):
    """Open an app from Start by its name. The Super key opens Start: its
    button moves when a program adds its tile to the Dock."""
    key("meta_l")
    keys(name + "\n")
    time.sleep(4)


def sizes(name, inside):
    """The app in front, just opened as the fourth window, at each size."""
    w, h = inside[0] + 2, inside[1] + 47
    # Where the desktop puts it (main.rs, Change::New), over its Dock.
    x, y = min(168, 1280 - w), min(150, 708 - h)
    screen(f"{name}-1-normal")
    drag(x + w - 6, y + h - 6, -1000, -700)
    screen(f"{name}-2-small")
    drag(x + 130, y + 23, -400, 0)
    screen(f"{name}-3-half")
    click(87, 71)
    time.sleep(2)
    screen(f"{name}-4-full")
    click(134, 20)  # its close button, in the top bar
    time.sleep(1)


def shots():
    return log().count("a picture of the screen was taken and saved")


def more():
    """What the arrangement of the buttons in English is enough for."""
    start("text ed")
    keys(f"{TEXT}\n{TEXT}")
    for k in ["ctrl-a", "ctrl-c"]:
        key(k)
    # The bar's buttons (shot_view.rs, bar): 618 is its middle under the area
    # and for the whole screen, 750 over a window as high as this one.
    n = shots()
    key("print")
    click(468, 618)
    screen("11-shot-window")
    key("ret")
    time.sleep(3)
    key("print")
    click(314, 750)
    screen("12-shot-whole")
    key("ret")
    time.sleep(3)
    check(shots() == n + 2, "a window and the whole screen are taken")
    key("print")
    click(684, 618)
    screen("13-shot-wait")
    mon("sendkey ret")
    time.sleep(1)
    early = shots()
    screen("14-counting")
    time.sleep(6)
    check(early == n + 2 and shots() == n + 3, "one is taken after 3 seconds, not before")

    start("terminal")
    key("ctrl-shift-v")
    screen("15-paste-question")
    key("esc")
    screen("16-paste-refused")
    key("ctrl-shift-v")
    key("ret")
    screen("17-paste-allowed")
    key("meta_l")
    key("ctrl-v")
    screen("18-start-pasted")
    key("esc")

    n = shots()
    key("meta_l")
    click(919, 157)  # Start: Lock
    time.sleep(2)
    screen("19-locked")
    key("print")
    screen("20-locked-print")
    key("ret")
    time.sleep(3)
    check("screen unlocked" in log() and shots() == n, "no picture is taken on the lock screen")


def choose_first():
    """The first file of the window that Ctrl+O opens."""
    key("ctrl-o")
    time.sleep(1)
    move(640, 258)
    mon(*["mouse_button 1", "mouse_button 0"] * 2, pause=0.03)
    time.sleep(5)


try:
    check(wait_log("took over the screen", 240), "the desktop starts")
    time.sleep(15)
    screen("0-desktop")

    start("calc")
    keys("12.5*4\n7+30\n")
    check(wait_log("calculator: 7 + 30 = 37", 20), "the system's own calculator counts")
    sizes("calculator", (352, 463))
    start("text ed")
    choose_first()
    sizes("editor", (898, 593))
    start("images")
    choose_first()
    sizes("images", (978, 603))
    given = log().count("was given a file the person opened")
    check(given == 2, f"each app was given the file chosen ({given})")

    # The first row found in Start; then the menu's second line.
    key("meta_l")
    keys("calc")
    click(700, 280, 2)
    screen("icon-1-menu")
    click(740, 340)
    screen("icon-2-added")
    key("meta_l")  # Start is still open: closed, and opened again
    key("meta_l")
    keys("text ed")
    screen("icon-3-found")
    drag(700, 280, 166 - 700, 106 - 280)
    screen("icon-4-dragged")

    # 1. The isolated editor.
    start("text ed")
    screen("1-editor")
    keys(TEXT)
    # 2. Copy all of it, and paste it on the next line.
    for k in ["ctrl-a", "ctrl-c", "end", "ret", "ctrl-v"]:
        key(k)
    screen("2-typed")
    key("ctrl-s")
    screen("3-save-as")
    keys("note\n")  # over the name offered, before ".txt"
    saved = wait_log("a file was saved for the text editor")
    check(saved, "the editor's text is saved by the desktop")
    time.sleep(2)
    screen("4-saved")

    # 3. The default area (shot_view.rs, View::new): 704 x 440 at 288, 120.
    move(5, 795)
    w, h, before = screen("5-before-shot")
    start("screenshot")
    screen("6-shot")
    key("ret")
    check(wait_log("a picture of the screen was taken and saved"), "the picture is taken and saved")
    screen("7-card")

    # 4. The card's "Copy" and "Open" (shot_view.rs, draw_card): the first
    # is at the other end in Arabic, the second in the middle.
    # It goes 2 s after the pointer leaves it, so the pointer stays on it.
    if lang == "en":
        click(1034, 681)
        mon(*["mouse_move 29 0"] * 3)
    else:
        move(1121, 681)
    screen("7b-card")
    since = len(log())
    mon("mouse_button 1", "mouse_button 0", pause=0.15)
    check(wait_log("org.sefar.images was given a file the person opened", since=since), "the viewer is given the picture")
    time.sleep(6)
    if lang == "ar":
        key("ctrl-c")
    screen("8-viewer")

    # 5. Files opens at the home, which without an account is the disk.
    start("files")
    key("ctrl-v")
    time.sleep(2)
    screen("9-pasted")

    # 6. Print Screen.
    key("print")
    key("print")
    screen("10-print-screen")
    key("ret")
    time.sleep(3)
    taken = log().count("a picture of the screen was taken and saved")
    check(taken == 2, f"Print Screen opens the tool ({taken} pictures)")
    time.sleep(3)
    if lang == "en":
        more()
        time.sleep(3)
finally:
    q.kill()
    q.wait()
    shutil.copy(serial, f"{out}/serial.log") if os.path.exists(serial) else None

icons = (on_disk("desktop-icons.cfg") or b"").decode()
check("org.sefar.calculator 14 386\n" in icons and "org.sefar.editor 118 56\n" in icons,
      f"both icons are on the desktop, and stay ({icons!r})")
note = on_disk("Documents/note.txt")
check(note == f"{TEXT}\n{TEXT}".encode(), f"the file holds what was typed and pasted ({note!r})")
names = subprocess.run(["mdir", "-b", "-i", disk, "::/Pictures"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True).stdout
taken = [n.split("/")[-1] for n in sorted(names.splitlines()) if "Screenshot" in n]
name = taken[0] if taken else None
if lang == "en":
    found = [read_png(on_disk(f"Pictures/{n}"))[:2] for n in taken[2:]]
    check(found == [(900, 640), (1280, 800), (1280, 800)], f"they have the sizes of what was taken ({found})")
png = on_disk(f"Pictures/{name}") if name else None
if png:
    pw, ph, px = read_png(png)
    check((pw, ph) == (704, 440), f"the picture is the area shown ({pw} x {ph})")
    want = b"".join(before[(y * w + 288) * 3:(y * w + 288 + 704) * 3] for y in range(120, 560))
    same = sum(a == b for a, b in zip(px, want)) / len(want)
    check(same > 0.995, f"it is what was on the screen ({same:.2%} the same)")
else:
    check(False, "a picture is in Pictures")
# Its name is Arabic in Arabic, which mtools may not write: copy them all.
os.makedirs(f"{out}/pasted", exist_ok=True)
subprocess.run(["mcopy", "-n", "-i", disk, "::/*.png", f"{out}/pasted/"], stderr=subprocess.DEVNULL)
pasted = [open(f"{out}/pasted/{f}", "rb").read() for f in os.listdir(f"{out}/pasted")]
check(png is not None and pasted == [png], f"the picture pasted in Files is the one captured ({len(pasted)} there)")
shutil.rmtree(work, ignore_errors=True)
sys.exit(1 if fails else 0)
