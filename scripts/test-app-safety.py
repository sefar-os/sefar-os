#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The safety rules of the clipboard, of pictures of the screen and of the
picture viewer, in QEMU (docs/basic-apps-plan.md). Each rule is tried where it
protects, and the same keys where they may work: a dead key passes nothing.

"session": an account is made on a fresh disk, and logged in.
  1. Nothing is copied or cut from a password field: the consent sheet's,
     Settings > Users' and the lock screen's. The password typed there still
     opens each of them afterwards (nothing was cut), and the Terminal then
     pastes what was copied before.
  2. The lock screen takes no paste: the clipboard holds the right password
     (the Terminal pasted it), and Enter after pasting does not unlock.
  3. No picture is taken by Print Screen over the consent sheet, with a
     password typed in Settings > Users, on the lock screen, or by a wait
     that ends on the lock screen. One is taken once each of the last three
     is over.
  4. A text of 1 MiB is copied, one byte more is refused with the message and
     leaves the first one in the clipboard: it is pasted and saved. The same
     with a picture whose PNG file is over 16 MiB, pasted in Files.

"viewer": a copy of the ISO is made in which /bin/images is the text editor,
  as if a picture had taken the viewer over. The desktop starts it as the
  viewer.
  5. It is given a file, asks to save it and to save a new one: refused, the
     file is the same. The text editor, by the same keys, saves its file.

Not here: the Wi-Fi password's field, which needs a Wi-Fi card. Its text is a
gui::Field, whose own test is `a_password_is_never_copied`.

The password below is only this test's. Pictures of each step are left in
build/app-safety. Positions are those of a 1280 x 800 screen, in English.

Usage: test-app-safety.py ISO APP.sr [session|viewer]
ISO: built with CMDLINE_EXTRA=installed (build/login.iso). MEM=4G for one with
Sefar Browser in it.
"""
import os, random, re, shutil, socket, struct, subprocess, sys, tempfile, time, zlib

out = "build/app-safety"
PASSWORD, MARK = "test1234", "sefar-mark"
MIB = 1 << 20
HOME = "home/mimi"
PILL = 77  # the middle row of the desktop's messages (main.rs, PILL_Y)
fails = 0
work = disk = serial = sock = q = None


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "app-safety: " + what, flush=True)
    fails += not ok


# ----- The machine -----


def boot(iso, files):
    """Start `iso` with a fresh disk that holds `files` (path: bytes) in the
    home of mimi, who owns them, and make her account."""
    global disk, serial, sock, q
    d = tempfile.mkdtemp(dir=work)
    disk, serial, sock = f"{d}/disk.img", f"{d}/serial.log", f"{d}/mon"
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "131072"], check=True, stdout=subprocess.DEVNULL)
    folders = sorted({os.path.dirname(p) for p in files} - {""})
    subprocess.run(["mmd", "-i", disk, "::/home", f"::/{HOME}"] + [f"::/{HOME}/{f}" for f in folders], check=True)
    owners = "".join(f"1000 700 /disk/{HOME}/{f}\n" for f in folders)
    for path, data in files.items():
        put(data, f"{HOME}/{path}")
        owners += f"1000 600 /disk/{HOME}/{path}\n"
    put(owners.lower().encode(), "perms")
    put(b"lang en\nkeyboard en\ntheme dark\n", "desktop.cfg")
    ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                            "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
    q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", os.environ.get("MEM", "1G"),
                          "-smp", "2", "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                          "-drive", f"file={disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
                          "-display", "none", "-serial", f"file:{serial}",
                          "-monitor", f"unix:{sock},server,nowait", "-no-reboot"])
    check(wait_log("took over the screen", 240), "the desktop starts")
    time.sleep(10)
    keys(f"mimi\t{PASSWORD}\t{PASSWORD}\n")
    check(wait_log("first run: account mimi created"), "an account is made")
    time.sleep(6)


def halt(name):
    time.sleep(10 if q.poll() is None else 0)  # the disk cache is written out
    q.kill()
    q.wait()
    if os.path.exists(serial):
        shutil.copy(serial, f"{out}/{name}.log")


def put(data, path):
    subprocess.run(["mcopy", "-i", disk, "-", f"::/{path}"], input=data, check=True)


def on_disk(path):
    r = subprocess.run(["mcopy", "-n", "-i", disk, f"::/{path}", "-"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return r.stdout if r.returncode == 0 else None


def log():
    return open(serial, "rb").read().decode("utf-8", "replace") if os.path.exists(serial) else ""


def wait_log(text, timeout=30, since=0):
    """`since`: how many times it was there before."""
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        if log().count(text) > since:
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


def click(x, y, times=1):
    # PS/2 is relative: to the top-left corner first, then in small steps.
    steps = ["mouse_move -100 -100"] * 30
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        steps.append(f"mouse_move {dx} {dy}")
        x, y = x - dx, y - dy
    mon(*steps, pause=0.03)
    mon(*["mouse_button 1", "mouse_button 0"] * times, pause=0.1)
    time.sleep(1)


KEYS = {" ": "spc", ".": "dot", "-": "minus", "\n": "ret", "\t": "tab", "/": "slash", ">": "shift-dot"}


def keys(text):
    mon(*[f"sendkey {KEYS.get(c, c)}" for c in text], pause=0.15)


def key(*names):
    for name in names:
        mon(f"sendkey {name}")
        time.sleep(1.2)


def screen(name):
    """What is on the screen: (width, RGB); kept as a PNG file."""
    ppm = f"{work}/s.ppm"
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    size = -1
    while not os.path.exists(ppm) or os.path.getsize(ppm) != size or size <= 0:
        size = os.path.getsize(ppm) if os.path.exists(ppm) else -1
        time.sleep(0.2)
    d = open(ppm, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    w, h, px = int(m[1]), int(m[2]), d[m.end():]
    open(f"{out}/{name}.png", "wb").write(png(w, h, px, 1))
    return w, px


def pill(w, px, was):
    """The width of the message at the top of the screen; 0: there is none.
    It is of glass: what tells it is that its middle row is no
    longer as in `was`, as far on both sides."""
    row = lambda p: p[PILL * w * 3:(PILL + 1) * w * 3]
    now, old = row(px), row(was)
    other = [x for x in range(w) if sum(abs(now[x * 3 + i] - old[x * 3 + i]) for i in range(3)) > 24]
    if not other:
        return 0
    a, b = other[0], other[-1]
    return b - a + 1 if b - a >= 100 and abs(a + b - w) <= 40 else 0


def message(name, timeout, *keys):
    """Press `keys`, wait for a message, and say how wide it is. Those that
    refuse are over 250 points; "Copied" and "Picture copied" are under 200."""
    was = screen(name + "-before")[1]
    mon(*[f"sendkey {k}" for k in keys])
    end = time.time() + timeout
    while True:
        wide = pill(*screen(name), was)
        if wide or time.time() > end:
            return wide


# ----- What a person does -----


def start(name):
    """Open an app from Start by its name."""
    key("meta_l")
    keys(name + "\n")
    time.sleep(4)


def copy_word(text):
    """Type it in Start's search, and copy it there."""
    key("meta_l")
    keys(text)
    key("ctrl-a", "ctrl-c", "esc")


def paste_to(file):
    """What the clipboard holds, written to a file by a new Terminal."""
    start("terminal")
    keys("echo ")
    key("ctrl-shift-v")
    keys(f" > /disk/{HOME}/{file}\n")
    time.sleep(1)


def type_password():
    """In a password field, with every key that would copy or cut it."""
    keys(PASSWORD)
    key("ctrl-a", "ctrl-c", "ctrl-x", "ctrl-shift-c")


def lock():
    key("meta_l")
    click(919, 157)  # Start: Lock


def choose(row, tool):
    """The file at `row` of the window that Ctrl+O opens."""
    given = f"org.sefar.{tool} was given a file the person opened"
    before = log().count(given)
    key("ctrl-o")
    time.sleep(1)
    click(640, 258 + 46 * row, 2)
    return wait_log(given, 20, before)


def shots():
    return log().count("a picture of the screen was taken and saved")


# ----- The files -----


def png(w, h, rgb, level):
    part = lambda k, b: struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b))
    rows = b"".join(b"\0" + rgb[y * w * 3:(y + 1) * w * 3] for y in range(h))
    return (b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + part(b"IDAT", zlib.compress(rows, level)) + part(b"IEND", b""))


def png_rows(d, rows):
    """Size, whether it is whole, and the first rows of a PNG file Sefar OS
    wrote: RGB, 8 bits, filters 0 to 2."""
    w, h, depth, kind = struct.unpack(">IIBB", d[16:26])
    at, z = 8, b""
    while at < len(d):
        n, k = struct.unpack(">I4s", d[at:at + 8])
        z += d[at + 8:at + 8 + n] if k == b"IDAT" else b""
        at += n + 12
    raw, got, above = zlib.decompress(z), b"", bytes(w * 3)
    whole = (depth, kind) == (8, 2) and len(raw) == h * (w * 3 + 1)
    for y in range(rows if whole else 0):
        r = bytearray(raw[y * (w * 3 + 1):(y + 1) * (w * 3 + 1)])
        how, r = r[0], r[1:]
        for i in range(w * 3 if how else 0):
            r[i] = (r[i] + (above[i] if how == 2 else r[i - 3] if i >= 3 else 0)) & 255
        above = bytes(r)
        got += above
    return w, h, whole, got


def text(size):
    line = b"The quick brown fox jumps over the lazy dog, 1 MiB at the most\n"
    return (line * (size // len(line) + 1))[:size - 1] + b"\n"


def taken_over(iso):
    """A copy of `iso` whose /bin/images is /bin/editor. Made as
    scripts/build-iso.sh makes one."""
    tree, new = f"{work}/iso", f"{work}/viewer.iso"
    subprocess.run(["xorriso", "-osirrox", "on", "-indev", iso, "-extract", "/", tree],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["chmod", "-R", "u+w", tree], check=True)
    initrd = f"{tree}/boot/initrd.tar.gz"
    # The tar, then the large programs one by one (scripts/pack-demand.py):
    # the editor's again under the viewer's name.
    first = zlib.decompressobj(31)
    data = open(initrd, "rb").read()
    first.decompress(data)
    rest, programs = first.unused_data, {}
    while rest:
        extra, = struct.unpack_from("<H", rest, 10)
        body, size = struct.unpack_from("<II", rest, 16)
        end = 12 + extra + 2 + body
        programs[rest[24:12 + extra].decode()] = size, rest[12 + extra + 2:end]
        rest = rest[end:]
    programs["images"] = programs["editor"]
    out = data[:len(data) - len(first.unused_data)]
    for name, (size, body) in programs.items():
        meta = struct.pack("<II", len(body), size) + name.encode()
        extra = b"SF" + struct.pack("<H", len(meta)) + meta
        head = struct.pack("<BBBBIBBH", 31, 139, 8, 6, 0, 0, 255, len(extra)) + extra
        out += head + struct.pack("<H", zlib.crc32(head) & 0xffff) + body
    open(initrd, "wb").write(out)
    image = next(p for p in ["boot/limine/limine-uefi-cd.bin", "boot/sefar/efi.img"] if os.path.isfile(f"{tree}/{p}"))
    subprocess.run(["xorriso", "-as", "mkisofs", "-R", "-r", "-J", "--efi-boot", image, "-efi-boot-part",
                    "--efi-boot-image", "--protective-msdos-label", tree, "-o", new],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.rmtree(tree)
    return new


# ----- The rules -----


def session(iso, app):
    noise = random.Random(1)
    side, large = 2000, 2400
    small_px = noise.randbytes(side * side * 3)
    small, big = png(side, side, small_px, 0), png(large, large, noise.randbytes(large * large * 3), 0)
    assert len(small) < 13 * MIB and large * large * 3 > 16 * MIB
    boot(iso, {"calculator.sr": app, "Documents/a-fits.txt": text(MIB), "Documents/b-large.txt": text(MIB + 1),
               "Pictures/a-fits.png": small, "Pictures/b-large.png": big})
    try:
        # 2. The lock screen takes no paste.
        copy_word(PASSWORD)
        paste_to("z1.txt")
        lock()
        key("spc")  # the clock goes, the password's field comes
        key("ctrl-v", "ctrl-shift-v", "shift-insert")
        screen("1-lock-pasted")
        key("ret")
        refused = wait_log("screen unlock: wrong password", 10)
        check(refused and "screen unlocked" not in log(), "the right password, pasted on the lock screen, does not unlock")
        keys(PASSWORD + "\n")
        check(wait_log("screen unlocked", 10), "typed there, it unlocks")

        # 1 and 3. The consent sheet, with its password.
        copy_word(MARK)
        n = shots()
        start("files")
        click(901, 401, 2)  # calculator.sr, after the seven folders
        check(wait_log('consent #1 asked: Install the app "Calculator"', 40), "installing an app asks for a password")
        time.sleep(3)
        type_password()
        key("print", "ret")  # Enter would take it; it never allows
        time.sleep(2)
        screen("2-consent-print")
        check(shots() == n, "Print Screen takes no picture of the consent sheet")
        click(899, 534)  # "Allow once"
        check(wait_log("consent #1: administrator mimi gave the password", 20), "copy and cut left the sheet's password whole")
        wait_log("app installed: org.sefar.calculator", 40)
        time.sleep(3)

        # The same in Settings > Users.
        start("settings")
        click(358, 687)  # the end of the list of pages
        click(265, 566)  # Users
        type_password()
        wide = message("3-users-print", 5, "print")
        check(wide > 250 and shots() == n, f"nor with a password typed in Settings, and it says so ({wide})")
        key("ret")
        check(wait_log("users page unlocked by administrator mimi", 20), "copy and cut left the page's password whole")
        time.sleep(1)
        key("print", "ret")
        check(wait_log("a picture of the screen was taken and saved", 10, n), "once it is not there, a picture is taken")
        time.sleep(8)  # its card goes

        # The same on the lock screen, and a wait of 10 s that ends there.
        n = shots()
        key("print")
        click(684, 618)
        click(684, 618)  # no wait, 3 seconds, 10 seconds
        screen("4-wait")
        mon("sendkey ret")
        due = time.time() + 10
        lock()
        early = time.time() < due and shots() == n
        key("spc")
        type_password()
        time.sleep(max(0, due + 3 - time.time()))
        key("print")
        screen("5-lock-print")
        unlocked = log().count("screen unlocked")
        key("ret")
        check(wait_log("screen unlocked", 10, unlocked), "copy and cut left the lock screen's password whole")
        check(early and shots() == n, "no picture of the lock screen, by the key or by a wait that ends there")
        time.sleep(2)
        key("print", "ret")
        check(wait_log("a picture of the screen was taken and saved", 20, n), "after it, the same wait takes one")
        time.sleep(8)
        paste_to("z2.txt")
        screen("6-after-passwords")

        # 4. Text.
        start("text ed")
        opened = choose(0, "editor")
        time.sleep(4)
        key("ctrl-a", "ctrl-c")
        time.sleep(6)
        opened &= choose(1, "editor")
        time.sleep(4)
        key("ctrl-a")
        wide = message("7-text-refused", 12, "ctrl-c")
        check(opened and wide > 250, f"1 MiB of text and one byte is refused, and it says so ({wide})")
        start("text ed")
        key("ctrl-v")
        time.sleep(6)
        screen("8-text-pasted")
        key("ctrl-s")
        time.sleep(1)
        keys("pasted\n")
        check(wait_log("a file was saved for the text editor", 20), "a new text is saved, with what the clipboard gave")

        # A picture.
        start("images")
        time.sleep(8)  # on a busy machine Ctrl+O was lost here; why is not known
        opened = choose(0, "images")
        time.sleep(12)
        message("9-picture-copied", 25, "ctrl-c")  # seen or not: the file below decides
        given = "org.sefar.images was given a file the person opened"
        before = log().count(given)
        key("right")
        opened &= wait_log(given, 20, before)
        time.sleep(15)
        wide = message("10-picture-refused", 40, "ctrl-c")
        check(opened and wide > 250, f"a picture over 16 MiB is refused, and it says so ({wide})")
        start("files")
        key("ctrl-v")
        time.sleep(10)
        screen("11-picture-pasted")
    finally:
        halt("session")
    got = [(on_disk(f"{HOME}/{f}") or b"").decode().strip() for f in ["z1.txt", "z2.txt"]]
    check(got[0] == PASSWORD, "the clipboard held the right password before the lock screen")
    check(got[1] == MARK, "after all three password fields it holds what was copied before"
          + (": the password was copied" if got[1] == PASSWORD else ""))
    saved = on_disk(f"{HOME}/Documents/pasted.txt") or b""
    check(saved == text(MIB), f"it is the text of 1 MiB, whole ({len(saved)} bytes)")
    pasted = on_disk(f"{HOME}/Picture.png")
    if pasted:
        w, h, whole, rows = png_rows(pasted, 100)
        check((w, h, whole) == (side, side, True) and rows == small_px[:len(rows)],
              f"the picture pasted is the one that fits ({w} x {h}, {len(pasted)} bytes)")
    else:
        check(False, "the picture that fits is copied, and pasted in Files")


def viewer(iso):
    boot(taken_over(iso), {"Pictures/a-note.png": b"kept\n", "Documents/a-note.txt": b"kept\n"})
    refused = lambda: log().count("the picture viewer asked to write: refused")
    try:
        start("images")
        check(choose(0, "images"), "the program in the viewer's place is given a file")
        time.sleep(2)
        keys("x")
        time.sleep(1)
        n = refused()  # that its text changed is refused too
        key("ctrl-s")
        time.sleep(2)
        screen("12-viewer-save")
        check(refused() > n, "it asks to save it: refused")
        start("images")
        keys("x")
        time.sleep(1)
        n = refused()
        key("ctrl-s")
        time.sleep(2)
        screen("13-viewer-save-new")
        check(refused() > n, "a new one asks to save its text: refused")
        saved = "a file was saved for the text editor"
        check(saved not in log(), "nothing is saved for either")
        start("text ed")
        opened = choose(0, "editor")
        time.sleep(2)
        keys("x")
        key("ctrl-s")
        check(opened and wait_log(saved, 20), "the text editor, by the same keys, saves its file")
        screen("14-editor-save")
    finally:
        halt("viewer")
    kept, written = on_disk(f"{HOME}/Pictures/a-note.png"), on_disk(f"{HOME}/Documents/a-note.txt")
    check(kept == b"kept\n", f"the viewer's file is as it was ({kept!r})")
    check(written == b"xkept\n", f"the editor's file has what was typed ({written!r})")


if __name__ == "__main__":
    image, package = sys.argv[1], open(sys.argv[2], "rb").read()
    part = sys.argv[3] if len(sys.argv) > 3 else ""
    shutil.rmtree(out, ignore_errors=True)  # the pictures of the last run
    os.makedirs(out)
    work = tempfile.mkdtemp(prefix="sefar-safety-")
    try:
        if part != "viewer":
            session(image, package)
        if part != "session":
            viewer(image)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    sys.exit(1 if fails else 0)
