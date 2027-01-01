#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""First run and login on the desktop of an installed system, in QEMU.

Usage: test-login.py ISO APP.sr

ISO is a desktop ISO built with CMDLINE_EXTRA=installed (it then behaves as
a system started from its disk). A fresh FAT disk is /disk. Keys and clicks
go through QEMU's monitor; what happened is read from the audit log on the
serial port, and the account files from the disk afterwards. Positions are
those of a 1280x800 screen.

1. First run: the setup screen; an account "mimi" is made (administrator,
   root gets the same password).
2. Files opens; its folders in mimi's home are mimi's (made as mimi).
3. Log out from the Start menu's Power Menu: the login screen.
4. A wrong password is refused; the right one logs in.
   The session's terminal runs as mimi: it writes in her home, not
   elsewhere on /disk.
   Installing an app from Files asks for her (administrator's) password
   in the consent sheet: a wrong one is refused, the right one installs.
5. Settings > Users: unlocked with her password, an account "sara"
   (not an administrator) is added.
6. sara logs in ("Other user…"): installing an app asks for an
   administrator's name and password (mimi's allows it); she cannot
   unlock Settings > Users with her own.
7. Log out; "Other user…" and root with the same password logs in.
"""
import os, re, shutil, socket, subprocess, sys, tempfile, time

iso, pkg = sys.argv[1], sys.argv[2]
work = tempfile.mkdtemp(prefix="sefar-login-")
sock = os.path.join("build", "login.sock")
if os.path.exists(sock):
    os.remove(sock)
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "login: " + what, flush=True)
    fails += not ok


disk = f"{work}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True,
               stdout=subprocess.DEVNULL)
# An app in mimi's (future) home, to install from Files.
subprocess.run(["mmd", "-i", disk, "::/home", "::/home/mimi", "::/home/sara"], check=True)
for who in ["mimi", "sara"]:
    subprocess.run(["mcopy", "-i", disk, pkg, f"::/home/{who}/calculator.sr"], check=True)
serial = f"{work}/serial.log"
ovmf = ""
for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
          "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"]:
    if os.path.isfile(p):
        ovmf = p
        break
q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "1G", "-smp", "2",
                      "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                      "-drive", f"file={disk},format=raw,if=none,id=d0",
                      "-device", "virtio-blk-pci,drive=d0", "-display", "none",
                      "-serial", f"file:{serial}", "-monitor", f"unix:{sock},server,nowait",
                      "-no-reboot"])


def log():
    try:
        return open(serial, "rb").read().decode("utf-8", "replace")
    except OSError:
        return ""


def wait_log(text, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        if text in log():
            return True
        time.sleep(0.5)
    return False


def connect():
    """To QEMU's monitor; it takes one at a time, and refuses the next while
    the computer is too busy to see that the last one left."""
    end = time.time() + 10
    while True:
        s = socket.socket(socket.AF_UNIX)
        try:
            s.connect(sock)
            return s
        except ConnectionRefusedError:
            s.close()
            if q.poll() is not None or time.time() > end:
                raise
            time.sleep(0.1)


def mon(cmd, pause=0.3):
    s = connect()
    s.sendall((cmd + "\n").encode())
    time.sleep(pause)
    s.close()


KEYS = {"\n": "ret", "\t": "tab", "_": "shift-minus", " ": "spc", "/": "slash",
        ".": "dot", ">": "shift-dot"}


def type_text(text):
    for c in text:
        mon("sendkey " + KEYS.get(c, c))


def click_at(x, y):
    # PS/2 is relative: to the top-left corner first, then in small steps.
    for _ in range(30):
        mon("mouse_move -100 -100", 0.03)
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        mon(f"mouse_move {dx} {dy}", 0.03)
        x, y = x - dx, y - dy
    mon("mouse_button 1")
    time.sleep(0.15)
    mon("mouse_button 0")
    time.sleep(1.5)


def shot(name):
    """Keep a picture of the screen in build/NAME.ppm (to see a failure)."""
    pixel(0, 0)
    shutil.copy(f"{work}/screen.ppm", f"build/{name}.ppm")


def pixel(x, y):
    ppm = os.path.abspath(f"{work}/screen.ppm")
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    for _ in range(20):
        time.sleep(0.5)
        if os.path.exists(ppm) and os.path.getsize(ppm) >= 1280 * 800 * 3:
            break
    shutil.copy(ppm, f"build/login-{x}-{y}.ppm")
    d = open(ppm, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    w, px = int(m[1]), d[m.end():]
    i = (y * w + x) * 3
    return px[i], px[i + 1], px[i + 2]


def field(r, g, b):
    """The edge of the consent sheet's field that has the keyboard."""
    return g > 90 and g > r + 50 and g > b


def double_click_at(x, y):
    click_at(x, y)
    s = connect()
    for b in ["1", "0", "1", "0"]:
        s.sendall(f"mouse_button {b}\n".encode())
        time.sleep(0.06)
    time.sleep(0.3)
    s.close()


def log_out():
    click_at(459, 756)  # the Dock's start button
    click_at(871, 157)  # the power button
    click_at(760, 261)  # Log out (installed systems only)


def disk_file(name):
    r = subprocess.run(["mtype", "-i", disk, "::/" + name], capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else ""


try:
    check(wait_log("took over the screen", 240), "the desktop starts")
    for _ in range(60):
        if os.path.exists(sock):
            break
        time.sleep(1)
    time.sleep(8)
    # The setup card's "Continue" button (blue), not a desktop.
    r, g, b = pixel(660, 604)
    check(b > 150 and r < 90, f"first run shows the account setup ({r},{g},{b})")
    type_text("mimi\ttest1234\ttest1234\n")
    check(wait_log("first run: account mimi created (administrator; root has the same password)"),
          "the first account is made")
    time.sleep(4)
    click_at(520, 756)  # the Dock: Files
    time.sleep(3)
    log_out()
    check(wait_log("logout mimi (desktop)"), "Log out in the Power Menu")
    time.sleep(2)
    r, g, b = pixel(818, 503)  # the login card's arrow
    check(b > 150 and r < 100, f"the login screen is shown ({r},{g},{b})")
    type_text("wrong\n")
    check(wait_log('login failed for "mimi" (desktop)', 30), "a wrong password is refused")
    time.sleep(3)
    type_text("test1234\n")
    check(wait_log("login mimi (desktop)", 30), "the right password logs in")
    time.sleep(4)
    # The session's terminal (in front) runs as mimi: it writes in her
    # home, not elsewhere on /disk.
    type_text("echo hi > /disk/home/mimi/t.txt\n")
    time.sleep(1)
    type_text("echo x > /disk/rootfile.txt\n")
    time.sleep(2)
    # Installing an app is an administrator's action: the consent sheet
    # asks for her password; Allow alone does nothing.
    click_at(520, 756)  # the Dock: Files (her home)
    time.sleep(4)
    double_click_at(901, 401)  # calculator.sr
    check(wait_log('consent #1 asked: Install the app "Calculator"', 40),
          "a double click on an app asks through the consent sheet")
    time.sleep(3)
    r, g, b = pixel(640, 424)  # the password field's green edge
    check(field(r, g, b), f"the sheet asks for a password ({r},{g},{b})")
    type_text("nope\n")  # Enter never allows
    click_at(899, 535)  # "Allow once"
    check(wait_log('consent #1: wrong administrator password ("mimi")', 20),
          "a wrong password is refused")
    time.sleep(3)
    type_text("test1234")
    click_at(899, 535)
    check(wait_log("consent #1: administrator mimi gave the password", 20)
          and wait_log("app installed: org.sefar.calculator", 40),
          "her password allows it, and the app is installed")
    time.sleep(2)
    # She starts it from Start: her own program (her uid) on the desktop.
    click_at(459, 756)  # the Dock: Start
    time.sleep(3)
    shot('login-start')
    click_at(886, 401)  # Start: the installed app (Calculator, after Screenshot)
    ok = wait_log("app started: org.sefar.calculator", 20)
    time.sleep(6)
    check(ok and "needs the desktop" not in log(),
          "she starts the app from Start, and its window opens (as her, not root)")
    shot('login-calc')
    click_at(231, 201)  # its close button: the Dock goes back as it was
    time.sleep(2)
    # Settings > Users: unlock with her password, add sara.
    click_at(820, 756)  # the Dock: Settings
    time.sleep(3)
    click_at(358, 687)  # the end of the list of pages
    click_at(265, 566)  # Users
    type_text("test1234\n")
    check(wait_log("users page unlocked by administrator mimi", 20),
          "Settings > Users unlocks with an administrator's password")
    time.sleep(2)
    type_text("sara\tpass1234\n")
    check(wait_log("account sara added by mimi", 20), "an account is added there")
    time.sleep(2)
    # sara is not an administrator: installing needs an administrator's
    # name and password.
    log_out()
    time.sleep(2)
    click_at(640, 601)  # Switch user
    shot('login-two')
    click_at(640, 419)  # sara
    type_text("pass1234\n")
    check(wait_log("login sara (desktop)", 30), "the new account logs in")
    time.sleep(4)
    click_at(520, 756)  # Files: her home
    time.sleep(4)
    double_click_at(901, 401)
    check(wait_log("consent #2 asked:", 40), "her double click on an app asks too")
    time.sleep(3)
    r, g, b = pixel(640, 395)  # the administrator's name field
    check(field(r, g, b),
          f"for a non-administrator it asks an administrator's name ({r},{g},{b})")
    type_text("mimi\ttest1234")
    click_at(899, 563)  # "Allow once" (a taller sheet)
    check(wait_log("consent #2: administrator mimi gave the password", 20),
          "an administrator's name and password allow it")
    time.sleep(3)
    click_at(820, 756)  # Settings
    time.sleep(3)
    click_at(358, 687)  # the end of the list of pages
    click_at(265, 566)  # Users
    type_text("sara\tpass1234\n")
    check(wait_log('users page: wrong administrator password ("sara")', 20),
          "her own password does not unlock Settings > Users")
    time.sleep(3)
    log_out()
    time.sleep(2)
    click_at(640, 601)  # Switch user
    shot('login-three')
    click_at(640, 475)  # "Other user…", after two accounts
    type_text("root\ttest1234\n")
    check(wait_log("login root (desktop)", 30), "root logs in as another user, same password")
    time.sleep(10)  # the disk cache is written out
finally:
    q.kill()
    q.wait()
    open("build/login-serial.log", "w").write(log())

admins = disk_file("admins")
check("sara:1001:/disk/home/sara" in disk_file("passwd"), "/disk/passwd has sara (uid 1001)")
check(admins.split() == ["mimi"], f"/disk/admins lists the first account ({admins.split()})")
passwd = disk_file("passwd")
check("mimi:1000:/disk/home/mimi" in passwd, "/disk/passwd has mimi (uid 1000)")
shadow = disk_file("shadow")
names = [l.split(":")[0] for l in shadow.splitlines() if l.strip()]
check(sorted(names) == ["mimi", "root", "sara"], f"/disk/shadow has passwords for mimi and root ({names})")
check("test1234" not in shadow, "the password itself is not stored")
perms = disk_file("perms")
# Kept lower-case: FAT names ignore case.
check(re.search(r"^1000 \S+ /disk/home/mimi/documents$", perms, re.M | re.I) is not None,
      "mimi's Documents folder is mimi's (made as her)")
check(re.search(r"^1000 \S+ /disk/home/mimi/t\.txt$", perms, re.M | re.I) is not None,
      "the terminal runs as mimi: a file it makes in her home is hers")
check(disk_file("rootfile.txt") == "", "the terminal cannot write outside her home")
sys.exit(1 if fails else 0)
