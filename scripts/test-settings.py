#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Settings on the desktop, in QEMU (docs/settings-plan.md): each of the 18
pages opens, in English and in Arabic; the search finds a setting inside a
page and opens it; an app has a page of its own; what is chosen is written in
/disk/desktop.cfg, and is still chosen after the computer starts again. What
belongs to the computer (its time zone, name, address, firewall) asks for an
administrator's password, is in /disk/system.cfg and counts at once, and a
USB drive can be let go of.

The mouse is the PS/2 mouse moved through QEMU's monitor. Positions are those
of the default layout on a 1280 x 800 screen. Pictures of the pages are left
in build/settings. The password below is only this test's.

A French keyboard types what is on its keys, a held key repeats as chosen,
and the lock screen says which keyboard the password is written with. The
screen goes dark by itself and when the lid is closed. An app's notice comes
up with the app's name, and no more once it is turned off.

Usage: test-settings.py ISO look|choose|computer|typing|away
       test-settings.py ISO notices NOTICE.sr   (ssdk package examples/notice)
They can run at the same time. ISO: built with CMDLINE_EXTRA=installed (build/login.iso).
"""
import os, re, shutil, socket, subprocess, sys, tempfile, time

iso, out, PASSWORD = sys.argv[1], "build/settings", "test1234"
os.makedirs(out, exist_ok=True)
work = tempfile.mkdtemp(prefix="sefar-settings-")
disk, stick, sock, serial = f"{work}/disk.img", f"{work}/stick.img", f"{work}/mon", ""
fails, at, q = 0, None, None


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "settings: " + what, flush=True)
    fails += not ok


def log():
    return open(serial, "rb").read().decode("utf-8", "replace") if os.path.exists(serial) else ""


def wait_log(text, timeout=10, since=0):
    end = time.time() + timeout
    while time.time() < end and q.poll() is None:
        if log().count(text) > since:
            return True
        time.sleep(0.1)
    return False


def mon(*cmds, pause=0.02):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    for c in cmds:
        s.sendall((c + "\n").encode())
        time.sleep(pause)
    time.sleep(0.05)
    s.close()


def move(x, y):
    """From where the pointer is; first to the corner, as that is not known."""
    global at
    steps = [] if at else ["mouse_move -100 -100"] * 30
    dx, dy = x - (at or (0, 0))[0], y - (at or (0, 0))[1]
    while dx or dy:
        a, b = max(-40, min(40, dx)), max(-40, min(40, dy))
        steps.append(f"mouse_move {a} {b}")
        dx, dy = dx - a, dy - b
    at = (x, y)
    mon(*steps)


def click(x, y, wait=0.5):
    move(x, y)
    time.sleep(0.1)
    mon("mouse_button 1", "mouse_button 0", pause=0.08)
    time.sleep(wait)


KEYS = {" ": "spc", "\n": "ret", "\t": "tab", "-": "minus"}


def keys(text):
    mon(*[f"sendkey {KEYS.get(c, c)}" for c in text], pause=0.13)


def screen(name):
    """The picture: (width, RGB); kept as a PPM file."""
    path = f"{work}/{name}.ppm"
    if os.path.exists(path):
        os.remove(path)
    mon(f"screendump {path}")
    size = -1
    while not os.path.exists(path) or os.path.getsize(path) != size or size <= 0:
        size = os.path.getsize(path) if os.path.exists(path) else -1
        time.sleep(0.1)
    shutil.copy(path, f"{out}/{name}.ppm")
    d = open(path, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    return int(m[1]), d[m.end():]


def part(pic, x, y, w, h):
    width, px = pic
    return b"".join(px[(j * width + x) * 3:(j * width + x + w) * 3] for j in range(y, y + h))


def boot(first, *more):
    global q, serial, at
    at, serial = None, f"{work}/serial-{'1' if first else '2'}.log"
    ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                            "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
    q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                          "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                          "-drive", f"file={disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
                          "-device", "qemu-xhci", "-drive", f"file={stick},format=raw,if=none,id=u0",
                          "-device", "usb-storage,drive=u0", "-display", "none", "-serial", f"file:{serial}",
                          "-monitor", f"unix:{sock},server,nowait", "-no-reboot", *more])
    check(wait_log("took over the screen", 180), "the desktop starts" + ("" if first else " again"))
    time.sleep(7)
    keys(f"demo\t{PASSWORD}\t{PASSWORD}\n" if first else PASSWORD + "\n")
    if first:
        check(wait_log("first run: account demo created", 60), "an account is made")
    time.sleep(4)
    mon("sendkey meta_l")
    time.sleep(1)
    keys("settings\n")
    time.sleep(2)


def stop():
    time.sleep(6)  # the disk cache is written out
    q.terminate()
    q.wait()
    shutil.copy(serial, out)


# The list of pages: the first 14, and after its arrow the last 14.
PAGES = [8, 4, 6, 7, 9, 10, 11, 12, 13, 1, 14, 15, 16, 17, 5, 0, 3, 2]


def row(i, first=0):
    lines = sum(first < k <= i for k in (5, 9, 11, 14))
    return 173 + 34 * (i - first) + 13 * lines


def opened(n, ar):
    return f"[settings] page {n} ar={str(ar).lower()} "


def page(i, ar=False, scrolled=False):
    x = 1015 if ar else 265
    n, before = PAGES[i], log().count(opened(PAGES[i], ar))
    click(x, row(i, 4 if scrolled else 0), 0.2)
    return wait_log(opened(n, ar), 6, before)


def all_pages(ar):
    good, seen = [], set()
    for i in range(18):
        if i == 14:
            click(1015 - 90 if ar else 358, 687)
        ok = page(i, ar, i >= 14)
        time.sleep(0.4)
        pic = screen(f"{'ar' if ar else 'en'}-{PAGES[i]}")
        # The name of the page is another each time, and there is something under it.
        x = 190 if ar else 440
        body = part(pic, x, 160, 640, 200)
        seen.add(part(pic, x, 110, 640, 40))
        good.append(ok and len({body[k:k + 3] for k in range(0, len(body), 3)}) > 20)
    name = "Arabic" if ar else "English"
    check(all(good), f"{sum(good)} of 18 pages open in {name}")
    check(len(seen) == 18, f"each has its own name ({len(seen)})")
    click(925 + 90 if ar else 230, 687)  # the list from its start


def config():
    r = subprocess.run(["mcopy", "-n", "-i", disk, "::/desktop.cfg", "-"], stdout=subprocess.PIPE)
    return dict(re.findall(r"^(\w+)=(\w+)$", r.stdout.decode(), re.M))


WANT = {"contrast": "1", "reduced": "1", "dnd": "1", "quiet_night": "1", "quiet_from": "20", "quiet_until": "7",
        "idle": "30", "quiet_usb": "1", "pointer_speed": "4", "reverse_scroll": "1", "clock12": "1", "seconds": "1"}



def look():
    """The pages, the search, an app's page."""
    boot(True)
    all_pages(False)
    before = log().count(opened(13, False))
    click(265, 125)
    keys("lock")
    time.sleep(0.6)
    screen("search")
    keys("\n")
    check(wait_log(opened(13, False), 6, before), "the search finds the lock and opens its page")
    page(11)
    time.sleep(0.6)
    listed = part(screen("apps"), 440, 110, 640, 500)
    click(700, 215)
    mine = part(screen("app"), 440, 110, 640, 500)
    click(453, 130)
    move(265, 586)
    time.sleep(0.4)
    back = part(screen("apps-again"), 440, 110, 640, 500)
    check(mine != listed and back == listed, "an app has its own page, and goes back to the list")
    page(9)
    click(1042, 212)  # Arabic
    time.sleep(1)
    all_pages(True)


def choose():
    """What is chosen is kept."""
    boot(True)
    page(4)
    for x, y in [(1046, 191), (1046, 240), (1046, 332)]:  # do not disturb, every night, USB
        click(x, y)
    click(842, 240)  # from
    screen("hours")
    click(842, 669)  # 20:00
    page(5)
    for y in (218, 273):  # contrast, motion
        click(1046, y)
    page(8)
    click(988, 333)  # the lock
    screen("delays")
    click(988, 559)  # 30 minutes
    page(10)
    click(1024, 483)  # 12 hours
    click(1046, 526)  # seconds
    page(7)
    click(950, 230)  # the other way
    click(1022, 343)  # the fastest: from here on the mouse goes twice as far
    time.sleep(1)
    left = part(screen("mouse"), 440, 160, 560, 230)
    stop()
    got = config()
    wrong = {k: got.get(k) for k in WANT if got.get(k) != WANT[k]}
    check(not wrong, f"all of the choices are in desktop.cfg (not as chosen: {wrong})")

    # Again, from the disk.
    boot(False)
    before = log().count(opened(12, False))
    fast(265, 424)
    check(wait_log(opened(12, False), 6, before), "the pointer has the speed that was chosen")
    time.sleep(0.8)
    check(part(screen("mouse-again"), 440, 160, 560, 230) == left, "the page shows the same choices")
    fast(934, 343)  # the middle of the line: as far as the mouse says, again
    stop()
    got = config()
    kept = {k: got.get(k) for k in WANT if k != "pointer_speed" and got.get(k) != WANT[k]}
    check(not kept, f"the choices are kept when others change (not kept: {kept})")
    check(got.get("pointer_speed") == "2", "the pointer's speed is the middle one again")


def computer():
    """What belongs to the computer: behind the password, and at once."""
    boot(True)
    again = "desktop: system.cfg read again"
    page(10)
    click(1046, 382)  # the time from the internet
    time.sleep(1)
    screen("asked")
    check(again not in log(), "nothing changes before the password")
    keys("wrong\n")
    time.sleep(3)
    check(again not in log() and "wrong administrator password" in log(), "nor with a wrong one")
    keys(PASSWORD + "\n")
    check(wait_log(again, 6), "with the right one, what was clicked is done")
    time.sleep(0.8)
    click(1016, 327)  # the city
    click(990, 175)  # Cairo
    check(wait_log(again, 6, 1), "a city is chosen")
    time.sleep(0.8)
    screen("city")

    page(0)
    click(1025, 317)  # by hand
    click(980, 360)
    mon(*["sendkey backspace"] * 2, pause=0.13)
    keys("77\n")
    check(wait_log("[net] static 10.0.2.77 / 255.255.255.0", 6), "an address typed by hand is taken at once")
    check(wait_log("[settings] the address before is back", 20), "with no answer it goes back by itself")
    check(wait_log("[net] DHCP: 10.0.2.15", 15, 1), "and the network gives one again")
    page(0)
    click(1025, 317)
    click(980, 360)
    mon(*["sendkey backspace"] * 2, pause=0.13)
    keys("78\n")
    wait_log("[net] static 10.0.2.78", 6)
    time.sleep(0.6)
    click(1036, 323)  # Keep
    screen("kept")

    click(358, 687)  # the end of the list
    page(17, False, True)
    click(950, 317)
    mon(*["sendkey backspace"] * 5, pause=0.13)
    keys("sefar-test\n")
    time.sleep(1)
    screen("name")
    click(265, row(13, 4) - 34)  # Storage
    time.sleep(2)
    move(764, 500)
    mon(*["mouse_move 0 0 -1"] * 12, pause=0.05)
    time.sleep(0.5)
    click(1026, 650)
    check(wait_log("[vfs] /media/PHOTOS ejected", 8), "a USB drive is let go of")
    time.sleep(1)
    screen("ejected")
    check("back to" not in log().split("static 10.0.2.78")[-1], "the address that was kept stays")
    stop()
    r = subprocess.run(["mcopy", "-n", "-i", disk, "::/system.cfg", "-"], stdout=subprocess.PIPE).stdout.decode()
    got = dict(l.split("#")[0].split(None, 1) for l in r.splitlines() if len(l.split("#")[0].split()) > 1)
    got = {k: v.strip() for k, v in got.items()}
    want = {"timezone": "+02:00", "timezone.city": "Cairo", "time.sync": "no", "net.mode": "static",
            "net.address": "10.0.2.78", "hostname": "sefar-test"}
    wrong = {k: got.get(k) for k in want if got.get(k) != want[k]}
    check(not wrong, f"all of it is in system.cfg (not as chosen: {wrong})")
    check("Sefar OS system configuration" in r and got.get("login") == "yes" and got.get("ai.backend") == "local",
          "and the rest of the file is as it was")
    left = subprocess.run(["mdir", "-b", "-i", disk, "::/"], stdout=subprocess.PIPE).stdout.decode()
    check("system.cfg.old" not in left and ".new" not in left, "no half of a change is left")

    # The power went between the two files: only the old one is there.
    subprocess.run(["mren", "-i", disk, "::/system.cfg", "::/system.cfg.old"], check=True)
    boot(False)
    check("/disk/system.cfg put back" in log(), "a change the power cut in two is put right")
    check("[net] static 10.0.2.78" in log(), "the address is the chosen one after a restart")
    stop()


def typing():
    """A French keyboard, a held key, and the password."""
    boot(True, "-device", "usb-kbd")
    page(6)
    click(1046, 298)  # have the French one
    click(970, 298)  # use it
    screen("french")
    mon("sendkey meta_l")
    time.sleep(1)
    mon(*[f"sendkey {k}" for k in ("t", "e", "r", "semicolon", "ret")], pause=0.13)  # term
    time.sleep(2)
    home = "shift-dot d i s k shift-dot h o semicolon e shift-dot d e semicolon o shift-dot"  # /disk/home/demo/
    line = f"e c h o spc 3 alt_r-0 alt_r-3 2 less bracket_left e shift-bracket_left i 3 spc shift-less spc {home} x ret"
    mon(*[f"sendkey {k}" for k in line.split()], pause=0.13)
    mon(*[f"sendkey {k}" for k in "e c h o spc".split()], pause=0.13)
    mon("sendkey q 2000")
    time.sleep(2.8)
    mon(*[f"sendkey {k}" for k in f"spc shift-less spc {home} r ret".split()], pause=0.13)
    time.sleep(1)
    screen("typed")
    mon("sendkey meta_l")
    time.sleep(1)
    click(920, 157)  # the lock in Start
    check(wait_log("screen locked", 5), "the lock in Start locks")
    time.sleep(1)
    mon("sendkey spc")
    time.sleep(0.6)
    screen("lock-fr")
    keys(PASSWORD + "\n")
    check(wait_log("screen unlock: wrong password", 6), "the same keys are another word on the French keyboard")
    mon("sendkey alt-shift")
    time.sleep(0.5)
    screen("lock-en")
    keys(PASSWORD + "\n")
    check(wait_log("screen unlocked", 6), "Alt+Shift goes to the English one there, and the password is right")
    stop()
    read = lambda n: subprocess.run(["mcopy", "-n", "-i", disk, f"::/home/demo/{n}", "-"],
                                    stdout=subprocess.PIPE).stdout.decode()
    check(read("x") == "@#é<êï\n", f"AltGr, the key beside Shift, and the accents ({read('x')!r})")
    n = read("r").count("a")
    check(10 <= n <= 18, f"a key held for two seconds typed {n} letters")


def dark():
    _, px = screen("dark")
    return not any(px)


def away():
    """The screen off by itself, and the lid."""
    boot(True, "-acpitable", "file=build/battery-ssdt.aml", "-device", "isa-serial,iobase=0x2f8,irq=3")
    page(8)
    time.sleep(0.5)
    screen("power")
    click(1010, 387)  # turn the screen off
    screen("off-after")
    click(975, 435)  # after a minute
    time.sleep(0.5)
    screen("power-1")
    mon("o /b 0x2ff 1")
    check(wait_log("[lid] closed", 8), "the lid is closed")
    time.sleep(0.5)
    check("screen locked" in log() and dark(), "it locks, and the screen is dark")
    mon("o /b 0x2ff 0")
    check(wait_log("[screen] on", 8) and not dark(), "opening it shows the lock screen")
    mon("sendkey spc")
    time.sleep(0.6)
    keys(PASSWORD + "\n")
    check(wait_log("screen unlocked", 6), "the password opens it")
    check(wait_log("[screen] off", 75, 1), "a minute later the screen goes dark by itself")
    time.sleep(0.5)
    check(dark(), "with nothing on it")
    before = log().count("[settings] page")
    mon("mouse_button 1", "mouse_button 0", pause=0.08)
    time.sleep(0.8)
    check(wait_log("[screen] on", 3, 1) and not dark(), "a click brings it back")
    check(log().count("[settings] page") == before, "and does nothing else")
    stop()
    got = config()
    check(got.get("screen_off") == "1", "the minute is in desktop.cfg")


def notices():
    """An app tells something; the person turns it off; the app is removed."""
    boot(True)
    page(4)
    none = part(screen("no-apps"), 440, 370, 560, 200)
    mon("sendkey meta_l")
    time.sleep(1)
    keys("files\n")
    time.sleep(2)
    click(896, 402, 0)
    mon("mouse_button 1", "mouse_button 0", pause=0.08)
    check(wait_log('consent #1 asked: Install the app "Tell me"', 40), "installing the app asks")
    time.sleep(3)
    keys(PASSWORD)
    click(899, 534)  # Allow once
    check(wait_log("app installed: org.sefar.notice", 40), "it is installed")
    time.sleep(2)
    screen("installed")
    mon("sendkey meta_l")
    time.sleep(1)
    keys("tell\n")
    time.sleep(2)
    screen("tell")
    click(400, 340)
    check(wait_log("[notice] Tell me", 6), "its notice comes up")
    screen("notice")
    click(789, 750)  # Settings, in the Dock
    page(4)
    time.sleep(0.5)
    screen("teller")
    click(1046, 473)  # it may not
    time.sleep(0.5)
    screen("teller-off")
    click(850, 750)  # the app, in the Dock
    time.sleep(0.5)
    click(400, 340)
    time.sleep(2)
    screen("no-notice")
    check(log().count("[notice] Tell me") == 1, "turned off, it does not")
    click(789, 750)
    page(11)
    click(700, 658)  # its page
    time.sleep(0.8)
    screen("its-page")
    move(764, 500)
    mon(*["mouse_move 0 0 -1"] * 12, pause=0.05)
    time.sleep(0.5)
    click(1010, 652)  # Remove
    check(wait_log("consent #2 asked", 20), "removing it asks")
    time.sleep(3)
    screen("remove")
    keys(PASSWORD)
    click(899, 534)
    check(wait_log("app removed: org.sefar.notice", 20), "the app is removed")
    time.sleep(2)
    screen("removed")
    stop()
    text = subprocess.run(["mcopy", "-n", "-i", disk, "::/desktop.cfg", "-"], stdout=subprocess.PIPE).stdout.decode()
    check("notices.org.sefar.notice=0" in text, "that it may not is in desktop.cfg")


def fast(x, y):
    """A click with a pointer that goes twice as far."""
    steps = [f"mouse_move {min(20, x // 2 - d)} 0" for d in range(0, x // 2, 20)]
    steps += [f"mouse_move 0 {min(20, y // 2 - d)}" for d in range(0, y // 2, 20)]
    mon(*["mouse_move -100 -100"] * 20, *steps)
    time.sleep(0.1)
    mon("mouse_button 1", "mouse_button 0", pause=0.08)


try:
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["mcopy", "-i", disk, "-", "::/desktop.cfg"], input=b"lang en\nkeyboard en\ntheme dark\n", check=True)
    if len(sys.argv) > 3:
        for d in ("home", "home/demo"):
            subprocess.run(["mmd", "-i", disk, f"::/{d}"], check=True)
        subprocess.run(["mcopy", "-i", disk, sys.argv[3], "::/home/demo/notice.sr"], check=True)
        subprocess.run(["mcopy", "-i", disk, "-", "::/perms"], input=b"1000 600 /disk/home/demo/notice.sr\n", check=True)
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "PHOTOS", "-C", stick, "65536"], check=True, stdout=subprocess.DEVNULL)
    {"look": look, "choose": choose, "computer": computer, "typing": typing, "away": away,
     "notices": notices}[sys.argv[2]]()
    check("panicked" not in log() and "SEFAR STOPPED" not in log(), "nothing stopped")
finally:
    if q and q.poll() is None:
        q.kill()
        q.wait()
    shutil.rmtree(work, ignore_errors=True)
print(f"settings: {'all passed' if not fails else str(fails) + ' failed'}")
sys.exit(bool(fails))
