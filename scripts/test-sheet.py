#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The spreadsheet on the desktop, as a person uses it, in QEMU
(docs/sheet-plan.md). What it saves is read from the disk afterwards:

  1. Its package is opened in Files, allowed, installed and started.
  2. A small budget is typed; its sums are made with the names of functions,
     with the mouse on the cells and with the little square; it is given the
     dinar format and saved through the desktop's window.
  3. Closed, and opened again from Files by a double click: saved once more
     without a change, the file is the same byte for byte.
  4. Changed and not saved, and the power goes. After the start the safety
     copy is offered, taken and saved.
  5. A CSV file opens in it, and is saved as text.
  6. Closing with changes asks first.
  7. A file of LibreOffice (made by sheet-foreign.py), with charts, notes and
     rules this program does not show: a text is found in it, cells are made
     one, a number is typed. Saved, all the rest is the same byte for byte.
  8. The window at its four sizes.

Pictures of each step are left in build/sheet/THEME-LANG to be looked at:
that the window looks right is for a person to say.

Usage: test-sheet.py ISO SHEET.sr [dark|light] [en|ar]
"""
import atexit, os, re, shutil, socket, struct, subprocess, sys, tempfile, time, zipfile, zlib
from io import BytesIO

iso, package = sys.argv[1:3]
theme, lang = (sys.argv[3:5] + ["light", "ar"][len(sys.argv[3:5]):])
arabic = lang == "ar"
out = f"build/sheet/{theme}-{lang}"
shutil.rmtree(out, ignore_errors=True)  # the pictures of the last run
os.makedirs(out)
work = tempfile.mkdtemp(prefix="sefar-sheet-")
foreign = "build/sheet/foreign/budget.xlsx"
if not os.path.isfile(foreign):
    subprocess.run([sys.executable, "-I", "scripts/sheet-foreign.py"])
# Read once: sheet-foreign.py may make it again meanwhile. None: no LibreOffice.
foreign = open(foreign, "rb").read() if os.path.isfile(foreign) else None
sock, disk, serial = f"{work}/mon", f"{work}/disk.img", f"{work}/serial.log"
fails, q = 0, None


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "sheet: " + what, flush=True)
    fails += not ok
    return ok


subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True, stdout=subprocess.DEVNULL)
with open(f"{work}/desktop.cfg", "w") as f:
    f.write(f"lang {lang}\nkeyboard en\ntheme {theme}\n")
with open(f"{work}/list.csv", "w") as f:
    f.write("name;amount\nrent;1500,5\npaper;20\n")
subprocess.run(["mcopy", "-i", disk, f"{work}/desktop.cfg", "::/desktop.cfg"], check=True)
subprocess.run(["mmd", "-i", disk, "::/Documents"], check=True)
subprocess.run(["mcopy", "-i", disk, f"{work}/list.csv", "::/Documents/"], check=True)
subprocess.run(["mcopy", "-i", disk, package, "::/Documents/sheet.sr"], check=True)
if foreign:
    subprocess.run(["mcopy", "-i", disk, "-", "::/Documents/theirs.xlsx"], input=foreign, check=True)
ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))


q = None  # the machine


@atexit.register
def stopped():
    """A trial that breaks off leaves no machine running."""
    if q and q.poll() is None:
        q.kill()


def log():
    return open(serial, "rb").read().decode("utf-8", "replace") if os.path.exists(serial) else ""


def wait_log(text, timeout=30, since=0):
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        if text in log()[since:]:
            return True
        time.sleep(0.5)
    return False


def boot():
    global q, pointer
    pointer = None
    if os.path.exists(serial):
        os.remove(serial)
    q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                          "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                          "-drive", f"file={disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
                          "-display", "none", "-serial", f"file:{serial}", "-monitor", f"unix:{sock},server,nowait",
                          "-no-reboot"])
    if not check(wait_log("took over the screen", 240), "the desktop starts"):
        done()
    time.sleep(12)
    # The welcome window goes, and Files shows the documents.
    click(669 if arabic else 385, 533)
    click(490, 756)
    time.sleep(1)
    click(files(150), 224)


def off():
    q.kill()
    q.wait()


def done():
    off()
    shutil.rmtree(work, ignore_errors=True)
    print(f"sheet: {fails} failed; pictures in {out}")
    sys.exit(fails > 0)


def mon(*cmds, pause=0.05):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    for c in cmds:
        s.sendall((c + "\n").encode())
        time.sleep(pause)
    time.sleep(0.2)
    s.close()


def move(x, y):
    """From where the pointer was left; the first time from the corner."""
    global pointer
    steps = []
    if pointer is None:
        steps, pointer = ["mouse_move -100 -100"] * 30, (0, 0)
    mon(*steps, *way(pointer, (x, y)), pause=0.02)
    pointer = (x, y)


def way(a, b):
    dx, dy, steps = b[0] - a[0], b[1] - a[1], []
    while dx or dy:
        x, y = max(-20, min(20, dx)), max(-20, min(20, dy))
        steps.append(f"mouse_move {x} {y}")
        dx, dy = dx - x, dy - y
    return steps


def click(x, y):
    move(x, y)
    mon("mouse_button 1", "mouse_button 0", pause=0.15)
    time.sleep(0.7)


def double(x, y):
    move(x, y)
    mon("mouse_button 1", "mouse_button 0", "mouse_button 1", "mouse_button 0", pause=0.06)
    time.sleep(1)


def drag(a, b):
    global pointer
    move(*a)
    mon("mouse_button 1", pause=0.2)
    mon(*way(a, b), pause=0.03)
    mon("mouse_button 0", pause=0.2)
    pointer = b
    time.sleep(0.7)


# Where the letters are on an Arabic keyboard, and the signs on both.
KEYS = dict(zip("ضصثقفغعهخحجدشسيبلاتنمكطئءؤرىةوزظ",
                "q w e r t y u i o p bracket_left bracket_right a s d f g h j k l semicolon apostrophe "
                "z x c v n m comma dot slash".split()))
KEYS.update({"أ": "shift-h", " ": "spc", ".": "dot", "-": "minus", "\n": "ret", "\t": "tab", "+": "shift-equal",
             "*": "shift-8", "=": "equal", "(": "shift-9", ")": "shift-0", ";": "semicolon", ",": "comma", ":": "shift-semicolon"})


def keys(text):
    """Letters of the two languages, turning the keyboard for them."""
    global now_arabic
    for part in re.findall(r"[\u0600-\u06ff]+|[^\u0600-\u06ff]+", text):
        if ("\u0600" <= part[0] <= "\u06ff") != now_arabic:
            now_arabic = not now_arabic
            mon("sendkey alt-shift", pause=0.4)
        mon(*[f"sendkey {KEYS.get(c, c)}" for c in part], pause=0.12)
    time.sleep(0.5)


def key(name):
    mon(f"sendkey {name}")
    time.sleep(1)


def shot(name):
    """What is on the screen, kept as a PNG file."""
    ppm, size = f"{work}/s.ppm", -1
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    while not os.path.exists(ppm) or os.path.getsize(ppm) != size or size <= 0:
        size = os.path.getsize(ppm) if os.path.exists(ppm) else -1
        time.sleep(0.2)
    d = open(ppm, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    w, h, px = int(m[1]), int(m[2]), d[m.end():]
    part = lambda k, b: struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b))
    rows = b"".join(b"\0" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))
    with open(f"{out}/{name}.png", "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                + part(b"IDAT", zlib.compress(rows, 1)) + part(b"IEND", b""))


def on_disk(path):
    r = subprocess.run(["mcopy", "-n", "-i", disk, "::/" + path, "-"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return r.stdout if r.returncode == 0 else None


def saved(times):
    """Wait until the desktop has said so many times that a file was saved."""
    end = time.time() + 20
    while log().count("a file was saved for org.sefar.sheet") < times and time.time() < end:
        time.sleep(0.5)
    time.sleep(2)


def cells(data):
    """The cells of the first sheet of an .xlsx file: value and formula."""
    z = zipfile.ZipFile(BytesIO(data))
    texts = [re.sub(r"<[^>]*>", "", t) for t in re.findall(r"<si>(.*?)</si>", z.read("xl/sharedStrings.xml").decode(), re.S)]
    found = {}
    for name, attrs, inside in re.findall(r'<c r="([A-Z]+\d+)"([^>]*?)(?:/>|>(.*?)</c>)', z.read("xl/worksheets/sheet1.xml").decode(), re.S):
        v = re.search(r"<v>(.*?)</v>", inside or "")
        f = re.search(r"<f[^>]*>(.*?)</f>", inside or "")
        kind = re.search(r' t="(\w+)"', attrs)
        kind = kind[1] if kind else "n"
        v = v and (texts[int(v[1])] if kind == "s" else float(v[1]) if kind == "n" else v[1])
        if v is not None or f:
            found[name] = (v, f and f[1])
    return found


# Places. In Arabic every window is the mirror of the English one.
files = lambda x: 1279 - x if arabic else x
inside = lambda x: 1315 - x if arabic else x  # in the app's own window
item = lambda i: (files([370, 546, 722, 898][i]), 240)  # in Files
WIDTHS = [96] * 9


def cell(name, part=0.5):
    """The middle of a cell; `part` 1: its end."""
    c, r = ord(name[0]) - 65, int(name[1:])
    x = 169 + 44 + sum(WIDTHS[:c]) + int(WIDTHS[c] * part)
    return inside(x), 132 + 92 + 22 + 26 * (r - 1) + 13


def corner(name):
    x, y = cell(name, 1)
    return x + (2 if arabic else -2), y + 11


now_arabic, pointer = False, None
boot()
# 1. Installed and started.
double(*item(1))
time.sleep(3)
click(380 if arabic else 899, 534)
time.sleep(4)
shot("1-installed")
check("app installed: org.sefar.sheet" in log(), "its package is installed")
click(356 if arabic else 669, 547)
time.sleep(3)
shot("2-started")

# 2. A budget, typed and pointed at.
rows = ([("البيان", "المعتمد", "المستهلك"), ("أجور", 4850000, "4123050,5"), ("لوازم", 320000, 218745), ("صيانة", 245000, 261230)]
        if arabic else
        [("item", "approved", "spent"), ("salaries", 4850000, "4123050,5"), ("supplies", 320000, 218745), ("repairs", 245000, 261230)])
for r in rows:
    keys("\t".join(map(str, r)) + "\n")
keys("المجموع\t" if arabic else "total\t")
keys("=su\t")
drag(cell("B2"), cell("B4"))
key("ret")
click(*cell("B5"))
drag(corner("B5"), cell("C5"))
click(*cell("D2"))
keys("=")
click(*cell("B2"))
keys("-")
click(*cell("C2"))
key("ret")
click(*cell("D2"))
drag(corner("D2"), cell("D5"))
shot("3-typed")
drag(cell("B2"), cell("D5"))
click(inside(407), 157)  # the formats, and the dinar in the list
time.sleep(0.5)
shot("4-formats")
click(inside(407), 276)
shot("5-dinars")
key("ctrl-s")
time.sleep(1)
keys("budget\n")
saved(1)
shot("6-saved")
first = on_disk("Documents/budget.xlsx")
want = {"B5": (5415000.0, "SUM(B2:B4)"), "C5": (4603025.5, "SUM(C2:C4)"), "D2": (726949.5, "B2-C2"),
        "D4": (-16230.0, "B4-C4"), "D5": (811974.5, "B5-C5"), "A2": (rows[1][0], None), "C2": (4123050.5, None)}
got = cells(first) if first else {}
if check(got and all(got.get(k) == v for k, v in want.items()), "what was typed and pointed at is in the file"):
    pass
else:
    print({k: got.get(k) for k in want})
check(first and ("د.ج" if arabic else "DA").encode() in zipfile.ZipFile(BytesIO(first)).read("xl/styles.xml"), "and the dinars")

# 3. Closed, opened from Files, and saved again as it is.
click(195, 110)
time.sleep(1)
double(*item(0))
time.sleep(4)
shot("7-again")
key("ctrl-s")
saved(2)
check(first and on_disk("Documents/budget.xlsx") == first, "opened and saved again it is the same, byte for byte")

# 4. The power goes with a change that is not saved.
click(*cell("A7"))
keys("77\n")
t = time.time()
drafts = lambda: subprocess.run(["mdir", "-b", "-i", disk, "::/.sefar-drafts"], capture_output=True, text=True).stdout
while ".data" not in drafts() and time.time() < t + 60:
    time.sleep(2)
check(".data" in drafts(), f"a safety copy is kept ({time.time() - t:.0f} s)")
time.sleep(2)
off()
boot()
double(*item(0))
time.sleep(4)
shot("8-found")
key("ret")
time.sleep(1)
shot("9-taken")
check(on_disk("Documents/budget.xlsx") == first, "the file is as it was saved")
key("ctrl-s")
saved(1)
got = cells(on_disk("Documents/budget.xlsx"))
check(got.get("A7") == (77.0, None) and got.get("B5") == want["B5"], "the safety copy is taken, and saved")
check(".data" not in drafts(), "and is not kept any more")

# 5. A text file.
click(195, 110)
time.sleep(1)
double(*item(1))
time.sleep(4)
# Its texts are Latin: this sheet is from left to right in Arabic too.
x, y = cell("B4")
click(1315 - x if arabic else x, y)
keys("7\n")
shot("10-text")
key("ctrl-s")
saved(2)
check(on_disk("Documents/list.csv").decode("utf-8-sig").replace("\r", "") == "name;amount\nrent;1500,5\npaper;20\n;7\n", "a CSV file stays text")

# 6. Not closed without asking.
keys("8\n")
click(195, 110)
time.sleep(1)
shot("11-asks")
key("ret")  # Save
saved(3)
time.sleep(1)
shot("12-closed")
check(on_disk("Documents/list.csv").endswith(b"8\n") or on_disk("Documents/list.csv").endswith(b"8\r\n"), "closing asks first, and saves")

# 7. Another program's file.
if not foreign:
    print("left out: a file of LibreOffice, which is not on this computer")
else:
    double(*item(3))
    time.sleep(5)
    shot("13-theirs")
    key("ctrl-f")
    keys("eau")
    shot("14-found")
    key("esc")
    key("ctrl-g")
    keys("a40:c40\n")
    click(inside(938), 157)  # merge
    key("ctrl-g")
    keys("a40\n")
    keys("5\n")
    shot("15-merged")
    key("ctrl-s")
    saved(4)
    was, now = (zipfile.ZipFile(BytesIO(d)) for d in (foreign, on_disk("Documents/theirs.xlsx")))
    same = [n for n in was.namelist() if n in now.namelist() and was.read(n) == now.read(n)]
    kept = [n for n in was.namelist() if re.search("chart|drawing|comment|table|theme|media", n)]
    sheet = now.read("xl/worksheets/sheet1.xml").decode()
    check('<mergeCell ref="A40:C40"/>' in sheet and cells(on_disk("Documents/theirs.xlsx")).get("A40") == (5.0, None),
          "another program's file is changed and saved")
    check(len(kept) > 5 and set(kept) <= set(same), f"what is not shown of it is the same, byte for byte ({len(kept)} parts)")
    click(195, 110)
    time.sleep(1)

# 8. The four sizes of the window, for the pictures: the smallest, half the
# screen, the whole screen.
double(*item(0))
time.sleep(4)
drag((168 + 980 - 6, 87 + 621 - 6), (142, 2))
shot("16-small")
drag((168 + 130, 87 + 23), (0, 110))
shot("17-half")
click(87, 71)
time.sleep(2)
shot("18-full")
check("panicked" not in log() and "crashed" not in log(), "nothing fell over")
done()
