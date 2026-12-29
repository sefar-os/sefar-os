#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The power goes while a file is being saved: is the old one or the new one
there, whole?

A table is changed in the spreadsheet and saved over its file, on a FAT32
volume and on an ext2 one (as an installed system has). QEMU writes down
every write the machine makes to the two disks, in order, and every flush.
From that the disks are put together again as they would be found if the
power had gone at any moment of the saving:

- after every 4 KiB written, in the order they were written;
- with any of the writes since the last flush missing, since a drive may
  keep them back and write them in its own order (many at random).

In each of them the file is read, here on the host. Last, the machine starts
from a disk on which the names were caught halfway: the desktop must give the
file its name again.

Usage: test-save-power.py ISO SHEET.sr
"""
import atexit, os, random, re, shutil, socket, struct, subprocess, sys, tempfile, time, zipfile, zlib

iso, package = [a for a in sys.argv[1:] if a[0] != "-"][:2]
out = "build/sheet/power"
shutil.rmtree(out, ignore_errors=True)
os.makedirs(out)
work = tempfile.mkdtemp(prefix="sefar-power-")
sock, serial = f"{work}/mon", f"{work}/serial.log"
fails, q, pointer = 0, None, None
ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "power: " + what, flush=True)
    fails += not ok
    return ok


q = None  # the machine


@atexit.register
def stopped():
    """A trial that breaks off leaves no machine running."""
    if q and q.poll() is None:
        q.kill()


# ---- the machine

def log():
    return open(serial, "rb").read().decode("utf-8", "replace") if os.path.exists(serial) else ""


def wait_log(text, timeout, times=1):
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        if log().count(text) >= times:
            return True
        time.sleep(0.3)
    return False


def boot(disks, writes=True):
    global q, pointer
    pointer = None
    if os.path.exists(serial):
        os.remove(serial)
    args = []
    for n, d in enumerate(disks):
        if writes:
            open(d + ".log", "wb").close()
            args += ["-blockdev", f"driver=file,node-name=f{n},filename={d}",
                     "-blockdev", f"driver=file,node-name=l{n},filename={d}.log",
                     "-blockdev", f"driver=blklogwrites,node-name=d{n},file=f{n},log=l{n}"]
        else:
            args += ["-blockdev", f"driver=file,node-name=d{n},filename={d}"]
        args += ["-device", f"virtio-blk-pci,drive=d{n}"]
    q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                          "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso, *args,
                          "-display", "none", "-serial", f"file:{serial}", "-monitor", f"unix:{sock},server,nowait",
                          "-no-reboot"])
    if not check(wait_log("took over the screen", 240), "the desktop starts"):
        done()
    time.sleep(12)
    click(385, 533)  # the welcome window goes


def off():
    q.kill()
    q.wait()


def done():
    if q.poll() is None:
        off()
    shutil.rmtree(work, ignore_errors=True)
    print(f"power: {fails} failed; pictures in {out}")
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
    global pointer
    steps = []
    if pointer is None:
        steps, pointer = ["mouse_move -100 -100"] * 30, (0, 0)
    dx, dy = x - pointer[0], y - pointer[1]
    while dx or dy:
        a, b = max(-20, min(20, dx)), max(-20, min(20, dy))
        steps.append(f"mouse_move {a} {b}")
        dx, dy = dx - a, dy - b
    mon(*steps, pause=0.02)
    pointer = (x, y)


def click(x, y):
    move(x, y)
    mon("mouse_button 1", "mouse_button 0", pause=0.15)
    time.sleep(0.7)


def double(x, y):
    move(x, y)
    mon("mouse_button 1", "mouse_button 0", "mouse_button 1", "mouse_button 0", pause=0.06)
    time.sleep(1.5)


def keys(text):
    names = {"\n": "ret", " ": "spc"}
    mon(*[f"sendkey {names.get(c, c)}" for c in text], pause=0.12)
    time.sleep(0.5)


def shot(name):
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


# ---- the disks, as they were at any moment

def writes(path):
    """What QEMU wrote down: (sector, data), or None for a flush."""
    found = []
    with open(path, "rb") as f:
        size, at = os.path.getsize(path), 512
        while at + 32 <= size:
            f.seek(at)
            sector, n, flags, _ = struct.unpack("<4Q", f.read(32))
            if not (n or flags):
                break
            at += 512
            if flags & 1:
                found.append(None)
            if n and not flags & 4:
                f.seek(at)
                found.append((sector, f.read(n * 512)))
                at += n * 512
    return found


class Disk:
    """An image, and what was written over it."""

    def __init__(self, image):
        self.image, self.over = image, {}

    def put(self, sector, data):
        for i in range(0, len(data), 512):
            self.over[sector + i // 512] = data[i:i + 512]

    def read(self, at, n):
        first, last = at // 512, (at + n - 1) // 512
        parts = [self.over.get(s) or self.image[s * 512:s * 512 + 512] for s in range(first, last + 1)]
        return b"".join(parts)[at % 512:at % 512 + n]


def u16(b, o): return struct.unpack_from("<H", b, o)[0]
def u32(b, o): return struct.unpack_from("<I", b, o)[0]


def fat_folder(d, path):
    """The files of a folder of a FAT32 volume: name -> its content."""
    b = d.read(0, 512)
    per, start, fats, size = b[13], u16(b, 14), b[16], u32(b, 36)
    data = start + fats * size
    entry = lambda c: u32(d.read(start * 512 + c * 4, 4), 0) & 0xfffffff

    def chain(c, most=1 << 20):
        got = []
        while 2 <= c < 0xffffff8 and len(got) * per * 512 < most:
            got.append(d.read((data + (c - 2) * per) * 512, per * 512))
            c = entry(c)
        return b"".join(got)

    def entries(c):
        long, raw = {}, chain(c)
        for o in range(0, len(raw), 32):
            e = raw[o:o + 32]
            if e[0] == 0:
                break
            if e[0] == 0xe5:
                long = {}
            elif e[11] == 15:
                long[e[0] & 31] = e[1:11] + e[14:26] + e[28:32]
            elif not e[11] & 8:
                name = b"".join(long[k] for k in sorted(long)).decode("utf-16le", "replace").split("\0")[0]
                if not name:
                    a, z = e[:8].decode("latin1").rstrip(), e[8:11].decode("latin1").rstrip()
                    name = (a + "." + z if z else a).lower()
                yield name, u16(e, 20) << 16 | u16(e, 26), u32(e, 28)
                long = {}

    c = u32(b, 44)
    for part in path.split("/"):
        c = next(first for name, first, _ in entries(c) if name == part.lower() or name == part)
    return {name: chain(first, size + 1)[:size] for name, first, size in entries(c) if name.strip(".")}


def ext2_folder(d, path, places=False):
    """The same of an ext2 volume; `places`: where each one's inode is."""
    s = d.read(1024, 1024)
    bs, ipg, isz = 1024 << u32(s, 24), u32(s, 40), u16(s, 88)
    block = lambda b: d.read(b * bs, bs)
    groups = (u32(s, 20) + 1) * bs

    def place(n):
        g, i = divmod(n - 1, ipg)
        return u32(d.read(groups + g * 32 + 8, 4), 0) * bs + i * isz

    def content(n):
        node = d.read(place(n), 128)
        size, got = u32(node, 4), []

        def walk(b, deep):
            if len(got) * bs >= size:
                return
            if deep == 0:
                got.append(block(b) if b else bytes(bs))
            else:
                for x in struct.unpack(f"<{bs // 4}I", block(b) if b else bytes(bs)):
                    walk(x, deep - 1)

        for k, b in enumerate(struct.unpack_from("<15I", node, 40)):
            walk(b, max(0, k - 11))
        return b"".join(got)[:size]

    def entries(n):
        raw, o = content(n), 0
        while o + 8 <= len(raw):
            child, long, name = u32(raw, o), u16(raw, o + 4), raw[o + 6]
            if child:
                yield raw[o + 8:o + 8 + name].decode("utf-8", "replace"), child
            o += max(long, 8)

    n = 2
    for part in path.split("/"):
        n = next(c for name, c in entries(n) if name == part)
    return {name: place(c) if places else content(c) for name, c in entries(n) if places or name.strip(".")}


def states(image, all_writes, start, rnd):
    """Every state the disk may be found in from write `start` on, with a
    name for it."""
    d = Disk(image)
    for w in all_writes[:start]:
        if w:
            d.put(*w)
    turns, turn = [], []
    for w in all_writes[start:] + [None]:
        if w:
            turn += [(w[0] + i // 512, w[1][i:i + 4096]) for i in range(0, len(w[1]), 4096)]
        elif turn:
            turns.append(turn)
            turn = []
    for t, turn in enumerate(turns):
        done_before = dict(d.over)
        for k, w in enumerate(turn):
            d.put(*w)
            yield f"turn {t + 1} of {len(turns)}, {k + 1} of {len(turn)} written", d
        whole = d.over
        few = len(turn) <= 6
        for r in range(2 ** len(turn) if few else 64):
            d.over = dict(done_before)
            for k, w in enumerate(turn):
                if r >> k & 1 if few else rnd.random() < 0.5:
                    d.put(*w)
            yield f"turn {t + 1} of {len(turns)}, some of {len(turn)} written", d
        d.over = whole


# ---- the trial

def table(rows):
    """An .xlsx file with many numbers."""
    rnd = random.Random(7)
    cells = "".join(f'<row r="{r}">' + "".join(f'<c r="{c}{r}"><v>{rnd.randrange(10 ** 9)}</v></c>' for c in "ABCDEFGH")
                    + "</row>" for r in range(1, rows + 1))
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    kind = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    with zipfile.ZipFile(f"{work}/big.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                   f'<Override PartName="/xl/workbook.xml" ContentType="{kind}.sheet.main+xml"/>'
                   f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{kind}.worksheet+xml"/></Types>')
        z.writestr("_rels/.rels", '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   f'<Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
        z.writestr("xl/workbook.xml", f'<workbook xmlns="{main}" xmlns:r="{rel}"><sheets>'
                   '<sheet name="Numbers" sheetId="1" r:id="rId1"/></sheets></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   f'<Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
        z.writestr("xl/worksheets/sheet1.xml", f'<worksheet xmlns="{main}"><sheetData>{cells}</sheetData></worksheet>')
    return open(f"{work}/big.xlsx", "rb").read()


old = table(4000)
fat, ext = f"{work}/fat.img", f"{work}/ext2.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", fat, "65536"], check=True, stdout=subprocess.DEVNULL)
with open(f"{work}/desktop.cfg", "w") as f:
    f.write("lang en\nkeyboard en\ntheme light\n")
subprocess.run(["mcopy", "-i", fat, f"{work}/desktop.cfg", "::/desktop.cfg"], check=True)
subprocess.run(["mmd", "-i", fat, "::/Documents"], check=True)
for a, b in ((package, "sheet.sr"), (f"{work}/big.xlsx", "big.xlsx")):
    subprocess.run(["mcopy", "-i", fat, a, "::/Documents/" + b], check=True)
os.makedirs(f"{work}/tree/papers")
shutil.copy(f"{work}/big.xlsx", f"{work}/tree/papers/big.xlsx")


def ext2_volume():
    subprocess.run(["mke2fs", "-q", "-F", "-t", "ext2", "-b", "4096", "-I", "128", "-m", "0", "-O",
                    "^resize_inode,^dir_index,^ext_attr", "-L", "SEFAR-DATA", "-d", f"{work}/tree",
                    "-E", "root_owner=0:0", ext, "64m"], check=True, stderr=subprocess.DEVNULL)
    with open(ext, "r+b") as f:
        # They are the person's own in there, not the host's: another person's
        # file is written in its place.
        for at in ext2_folder(Disk(f.read()), "papers", places=True).values():
            f.seek(at + 2)
            f.write(bytes(2))
            f.seek(at + 24)
            f.write(bytes(2))


ext2_volume()
images = {p: open(p, "rb").read() for p in (fat, ext)}

boot([fat, ext])
click(490, 756)  # Files
time.sleep(1)
click(150, 224)
double(546, 240)  # the package
time.sleep(3)
click(899, 534)
time.sleep(4)
check("app installed: org.sefar.sheet" in log(), "the spreadsheet is installed")
key = lambda k: (mon(f"sendkey {k}"), time.sleep(1))
shot("1-installed")
if "--look" in sys.argv:
    click(507, 547)
    for x, y in [tuple(map(int, a.split(","))) for a in os.environ.get("CLICKS", "").split()]:
        (double if x < 0 else click)(abs(x), y)
        shot(f"look-{abs(x)}-{y}")
    done()

click(507, 547)  # Close
since = {}
VOLUMES = [("ext2", ext, "papers", ext2_folder), ("FAT32", fat, "Documents", fat_folder)]
for n, (kind, image, _, _) in enumerate(VOLUMES):
    if kind == "ext2":
        click(265, 20)  # Places, System
        click(278, 464)
        double(546, 240)  # data
        shot("2-data")
        double(546, 240)  # papers
    else:
        click(150, 224)  # Documents
    shot(f"3-{kind}")
    double(370, 240)
    time.sleep(6)
    keys("5\n")
    shot(f"4-{kind}")
    time.sleep(8)  # the machine's own passes are over
    since[image] = len(writes(image + ".log"))
    mon("sendkey ctrl-s")
    check(wait_log("a file was saved for org.sefar.sheet", 30, n + 1), f"{kind}: the table is saved")
    time.sleep(4)
    click(195, 110)
    time.sleep(1)
check("panicked" not in log() and "crashed" not in log(), "nothing fell over")
off()

for kind, image, folder, read in VOLUMES:
    base, all_writes = images[image], writes(image + ".log")
    d = Disk(base)
    for w in all_writes:
        if w:
            d.put(*w)
    new = read(d, folder)["big.xlsx"]
    whole = zipfile.is_zipfile(__import__("io").BytesIO(new))
    if not check(new != old and whole, f"{kind}: what is on the disk afterwards is the new file ({len(old)} -> {len(new)} bytes)"):
        continue
    count, seen, wrong = 0, {"old": 0, "new": 0}, {}
    for what, d in states(base, all_writes, since[image], random.Random(1)):
        count += 1
        try:
            files = read(d, folder)
        except Exception as e:  # noqa: a folder that cannot be read
            files = {"?": repr(e).encode()}
        there = files.get("big.xlsx")
        if there in (old, new):
            seen["old" if there == old else "new"] += 1
            continue
        beside = [k for k, v in files.items() if v in (old, new)]
        how = ("not there" if there is None else f"{len(there)} bytes of neither") + (
            ", whole under another name" if beside else ", LOST")
        if "?" in files:
            how = files["?"].decode()
        wrong.setdefault(how, []).append(what)
    for how, at in wrong.items():
        print(f"  {how}: {len(at)} times, first: {at[0]}")
    check(not wrong, f"{kind}: the old file or the new one, whole, in each of {count} states ({seen['old']} old, {seen['new']} new)")

# The old one aside, the new one not named yet: both are whole.
tree = f"{work}/tree/papers"
shutil.move(f"{tree}/big.xlsx", f"{tree}/.big.xlsx.1a2b.old")
with open(f"{tree}/.big.xlsx.1a2b.new", "wb") as f:
    f.write(new)
shutil.copy(f"{tree}/.big.xlsx.1a2b.old", f"{tree}/.other.xlsx.1a2b.old")
shutil.copy(f"{tree}/.big.xlsx.1a2b.old", f"{tree}/.third.xlsx.1a2b.new")
ext2_volume()
boot([fat, ext], writes=False)
click(490, 756)
time.sleep(1)
click(265, 20)
click(278, 464)
double(546, 240)
double(546, 240)
shot("5-mended")
time.sleep(8)
off()
files = ext2_folder(Disk(open(ext, "rb").read()), "papers")
check(files.get("big.xlsx") == new, "names caught halfway: the file has its name again, and is the new one")
check(files.get("other.xlsx") == old, "without a new one it is the old one")
check("third.xlsx" not in files and len(files) == 4, "a new one alone may be cut short: it gets no name")
done()
