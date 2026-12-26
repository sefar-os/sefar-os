#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Install the system, then its display driver from another USB drive.

Usage: test-driver-usb.py ISO DRIVER.sr OTHER.sr [KEEP_DIR] [NEWER.sr]

ISO: `INSTALL=test scripts/build-gpu-trial.sh`, the ordinary system without
any display driver in it. DRIVER.sr: build/drivers/bochs.sr of that build
(QEMU's card stands in for the Intel ones). OTHER.sr:
build/drivers/intel-gen9.sr, for a card that is not there.

1. The ISO starts from a USB drive and installs onto a blank SATA disk.
2. That disk starts alone: the firmware's picture, no driver. The first
   account is made. A second USB drive (FAT32, both drivers on it) is
   plugged in; the other card's driver is refused; the driver is opened in Files and allowed with the
   administrator's password; "Restart" is clicked.
3. The disk starts again, without any USB drive: the GPU Manager finds the
   driver on the disk, starts it, and its services are in use.
4. The menu's last entry starts without the driver.
   The account's folder is on the big partition, and takes more than the
   small one could ever hold (512 MiB).
5. With NEWER.sr (the same driver, built with SEFAR_TEST_POINTER=1 and
   version 1.1.0): it replaces the first one and is used after a restart.
   Then the menu's last entry starts without it and the first one is put
   back over it, as somebody does whose new driver shows no picture.

With an ISO without a menu (LOADER=sefar BOOT_MENU=none) the install is done
by mouse on the desktop, and the space bar while the system loads takes the
place of the menu's last entry; the folder's size (a server start) is left out.

KEEP_DIR: where disk images, logs and pictures stay; an installed disk
there is used again.
"""
import os, re, shutil, socket, struct, subprocess, sys, tarfile, tempfile, threading, time

iso, pkg, other = (os.path.abspath(p) for p in sys.argv[1:4])
newer = os.path.abspath(sys.argv[5]) if len(sys.argv) > 5 else None
work = os.path.abspath(sys.argv[4]) if len(sys.argv) > 4 else tempfile.mkdtemp(prefix="sefar-driver-")
os.makedirs(work, exist_ok=True)
CODE = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd"] if os.path.isfile(p))
VARS = next((p for p in [os.path.dirname(CODE) + "/edk2-i386-vars.fd", CODE.replace("CODE", "VARS")]
             if os.path.isfile(p) and p != CODE))
KEYS = {"\n": "ret", "\t": "tab", " ": "spc", "/": "slash", ".": "dot", "-": "minus"}
fails = 0
_dir = tempfile.mkdtemp()
subprocess.run(["xorriso", "-osirrox", "on", "-indev", iso, "-extract", "/boot", _dir + "/boot"],
               check=True, stderr=subprocess.DEVNULL)
_conf = _dir + "/boot/sefar/boot.conf"
SEFAR = os.path.exists(_conf)
NO_MENU = SEFAR and "space_cmdline" in open(_conf).read()
INITRD = _dir + "/boot/initrd.tar.gz"


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "driver-usb: " + what, flush=True)
    fails += not ok
    return ok


def stick(path, files, label="DRIVERS", mib=64):
    """A USB drive as computers format it: MBR, one FAT32 partition."""
    part = path + ".part"
    subprocess.run(["mkfs.fat", "-F", "32", "-n", label, "-C", part, str(mib * 1024)], check=True,
                   stdout=subprocess.DEVNULL)
    for f in files:
        subprocess.run(["mcopy", "-i", part, f, "::/" + os.path.basename(f)], check=True)
    data = open(part, "rb").read()
    os.remove(part)
    mbr = bytearray(512)
    mbr[446:462] = struct.pack("<B3sB3sII", 0, b"\xfe\xff\xff", 0x0C, b"\xfe\xff\xff", 2048, len(data) // 512)
    mbr[510:] = b"\x55\xaa"
    with open(path, "wb") as f:
        f.write(mbr + bytes(2047 * 512) + data)


class Guest:
    def __init__(self, name, *args):
        self.name, self.serial = name, f"{work}/{name}.log"
        sock = f"/tmp/sefar-{os.getpid()}.sock"
        if os.path.exists(sock):
            os.remove(sock)
        open(self.serial, "w").close()
        self.q = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "2G", "-smp", "2",
             "-drive", f"if=pflash,format=raw,readonly=on,file={CODE}",
             "-drive", f"if=pflash,format=raw,file={work}/vars.fd",
             "-drive", f"file={disk},format=raw,if=none,id=d0", "-device", "ide-hd,drive=d0,bus=ide.0",
             "-device", "qemu-xhci,id=xhci", "-nic", "none", "-display", "none",
             "-chardev", f"socket,id=s0,path={sock}.serial,server=on,wait=off,logfile={self.serial}",
             "-serial", "chardev:s0", "-monitor", f"unix:{sock},server=on,wait=off", *args])
        for _ in range(100):
            if os.path.exists(sock) and os.path.exists(sock + ".serial"):
                break
            time.sleep(.1)
        self.m, self.s = socket.socket(socket.AF_UNIX), socket.socket(socket.AF_UNIX)
        self.m.connect(sock)
        self.s.connect(sock + ".serial")
        # Unread, the serial port would stop the guest.
        for c in (self.m, self.s):
            threading.Thread(target=lambda c=c: all(iter(lambda: c.recv(65536), b"")), daemon=True).start()

    def log(self):
        return open(self.serial, "rb").read().decode("utf-8", "replace")

    def wait(self, text, timeout=60, since=0):
        end = time.time() + timeout
        while time.time() < end and self.q.poll() is None:
            if text in self.log()[since:]:
                return True
            time.sleep(.3)
        return text in self.log()[since:]

    def mon(self, cmd, pause=.12):
        self.m.sendall((cmd + "\n").encode())
        time.sleep(pause)

    def keys(self, text):
        for c in text:
            self.mon("sendkey " + KEYS.get(c, c))

    def line(self, text):
        for b in (text + "\r").encode():
            self.s.sendall(bytes([b]))
            time.sleep(.04)

    def click(self, x, y, double=False):
        for _ in range(16):
            self.mon("mouse_move -100 -100", .03)
        time.sleep(.3)
        while x > 0 or y > 0:
            dx, dy = min(x, 20), min(y, 20)
            self.mon(f"mouse_move {dx} {dy}", .03)
            x, y = x - dx, y - dy
        time.sleep(.5)
        for b in (1, 0, 1, 0) if double else (1, 0):
            self.mon(f"mouse_button {b}", .07)
        time.sleep(1.5)

    def shot(self, name):
        self.mon(f"screendump {work}/{name}.png -f png", 1.5)

    def menu(self, down):
        """The menu waits three seconds, and for good after a key."""
        end = time.time() + 90
        if SEFAR:
            if not self.wait("[sefar-boot] boot files", 90):
                raise SystemExit("no boot menu, see " + self.serial)
            time.sleep(.5)
        # It is drawn letter by letter: without the cursor's moves.
        while not SEFAR and "SefarOSServer" not in re.sub(r"\x1b\[[0-9;?]*[A-Za-z]|\s", "", self.log()):
            if time.time() > end:
                raise SystemExit("no boot menu, see " + self.serial)
            time.sleep(.1)
        for _ in range(down):
            self.mon("sendkey down", .3)
        self.mon("sendkey ret", .5)

    def safe(self):
        """The start without a display driver."""
        if not NO_MENU:
            return self.menu(4)
        self.wait("[sefar-boot] starting", 90)
        self.mon("sendkey spc", .5)
        # Its small menu; the start without a driver is marked first.
        self.wait("space bar: choosing", 30)
        self.mon("sendkey ret", .5)

    def end(self):
        self.q.kill()
        self.q.wait()


disk = f"{work}/disk.img"
try:
    if not os.path.exists(f"{work}/installed.img"):
        with open(disk, "wb") as f:
            f.truncate(2 << 30)
        shutil.copy(VARS, f"{work}/vars.fd")
        g = Guest("1-install", "-drive", f"file={iso},format=raw,if=none,id=u0,snapshot=on",
                  "-device", "usb-storage,bus=xhci.0,drive=u0,bootindex=1")
        try:
            if NO_MENU:
                check(g.wait("took over the screen", 120), "the ISO starts from a USB drive, no menu")
                time.sleep(6)
                g.click(850, 752)  # the Dock: Install Sefar OS
                g.click(855, 654)  # Next
                g.click(480, 294)  # sata0
                g.click(855, 654)  # Next
                g.click(855, 654)  # Erase and install
                time.sleep(1)
                g.shot("1-sheet")
                g.click(899, 562)  # "Erase and install" (no password before the install)
                check(g.wait("install on sata0: done", 100), "installed on a blank SATA disk by mouse")
                time.sleep(1)
                g.shot("1-installed")
                raise StopIteration
            g.menu(2)  # Sefar OS Server: the same installer, driven over the serial port
            check(g.wait("sefar login: ", 120), "the ISO starts from a USB drive")
            g.line("root")
            g.wait("Choose one now")
            g.line("rootpw-42")
            g.wait("Repeat it: ")
            g.line("rootpw-42")
            g.wait("root@sefar:/$ ")
            g.line("install --yes sata0")
            check(g.wait("Done. Sefar OS is installed on sata0.", 300), "installed on a blank SATA disk")
            g.line("shutdown")
            g.q.wait(timeout=60)
        except StopIteration:
            pass
        finally:
            g.shot("1-end") if g.q.poll() is None else None
            g.end()
        shutil.copy(disk, f"{work}/installed.img")
        shutil.copy(f"{work}/vars.fd", f"{work}/installed-vars.fd")
    shutil.copy(f"{work}/installed.img", disk)
    shutil.copy(f"{work}/installed-vars.fd", f"{work}/vars.fd")

    stick(f"{work}/stick.img", [pkg, other])
    g = Guest("2-driver")
    try:
        check(g.wait("took over the screen", 150), "the installed disk starts alone")
        check("init: no display driver for the card 1234:1111" in g.log(),
              "without a driver: the firmware's picture")
        time.sleep(6)
        g.keys("mimi\ttest1234\ttest1234\n")
        check(g.wait("first run: account mimi created"), "the first account is made")
        time.sleep(4)
        g.mon(f"drive_add 0 if=none,id=u1,format=raw,file={work}/stick.img", 1)
        g.mon("device_add usb-storage,bus=xhci.0,drive=u1,id=stick", 1)
        check(g.wait("mounted at /media/DRIVERS: 2 entries", 30), "a USB drive plugged in now is seen")
        g.click(520, 752)  # the Dock: Files
        time.sleep(2)
        g.click(160, 493)  # USB · DRIVERS, the last place
        g.click(547, 256, double=True)
        check(g.wait(f"display driver install refused: org.sefar.driver.{os.path.basename(other)[:-3]} is not for card 1234:1111", 20),
              "a driver for another card is refused")
        time.sleep(1)
        g.shot("2-refused")
        g.click(275, 173)  # close the install window
        g.click(372, 256, double=True)
        check(g.wait("asked: Install the display driver", 20), "opening the driver in Files asks first")
        time.sleep(2)
        g.keys("test1234")
        g.click(899, 534)  # "Allow once"
        check(g.wait("display driver installed: org.sefar.driver.bochs", 20),
              "installed with the administrator's password")
        time.sleep(2)
        g.shot("2-installed")
        g.mon("device_del stick", 1)
        check(g.wait("/media/DRIVERS unmounted", 20), "the USB drive is pulled out")
        first = len(g.log())
        g.click(669, 547)  # "Restart now"
        check(g.wait("] package pid", 120), "restarted from the disk")
        again = g.log()[first:]
        check("gpu-manager: 1234:1111 selected /disk/drivers/org.sefar.driver.bochs.sr" in again,
              "the GPU Manager picks the driver from the disk")
        check(g.wait("maps the scene of generation 1", 30) and "services 0xf " in g.log()[first:],
              "the desktop uses the driver's services")
        time.sleep(6)
        g.keys("test1234\n")
        check(g.wait("login mimi (desktop)", 20), "she logs in")
        time.sleep(4)
        g.shot("3-desktop")
    finally:
        g.end()

    g = Guest("4-safe")
    try:
        g.safe()
        check(g.wait("took over the screen", 120), "the last menu entry starts the desktop")
        check("display=firmware installed" in g.log() and "selected /disk/drivers" not in g.log(),
              "and starts no driver")
    finally:
        g.end()

    g = Guest("4-files")
    try:
        if NO_MENU:
            raise StopIteration
        g.menu(2)
        g.wait("sefar login: ", 120)
        g.line("mimi")
        g.wait("Password: ")
        g.line("test1234")
        check(g.wait("mimi@sefar", 20), "she logs in on the text console")
        g.line("perm /data/users/mimi")
        check(g.wait("700 mimi /data/users/mimi"), "her folder is on the big partition, hers alone")
        g.line("cd /data/users/mimi")
        # 8 times 8 times 6 copies of a program of the system.
        for n, (what, times) in enumerate([("/bin/desktop", 8), ("f0", 8), ("f1", 6)]):
            g.line(f"cat {' '.join([what] * times)} > f{n}")
        g.line("echo end-of-writing")
        g.wait("\nend-of-writing", 240)
        first = len(g.log())
        g.line("ls -l")
        g.wait(" f2", 10, first)
        time.sleep(1)
        size = max([int(n) for n in re.findall(r"\b(\d{6,})\b", g.log()[first:])] or [0])
        check(size > 600 << 20, f"a file of {size >> 20} MiB fits in it")
        # Nobody asks for it: the system writes what waits by itself, and
        # the power goes afterwards.
        time.sleep(15)
    except StopIteration:
        pass
    finally:
        g.end()
    if not NO_MENU:
        with tarfile.open(INITRD) as t:
            name = next(n for n in t.getnames() if n.endswith("bin/desktop"))
            open(f"{work}/source", "wb").write(t.extractfile(name).read())
        r = subprocess.run([sys.executable, "scripts/check-ext2.py", disk, f"{work}/source"],
                           capture_output=True, text=True)
        print(r.stdout + r.stderr[-600:], end="")
        check(r.returncode == 0, "15 s later all of it is on the disk, byte for byte")

    def put(g, file, name):
        """Plug in a drive that holds only `file` and install it in Files."""
        stick(f"{work}/{name}.img", [file])
        g.mon(f"drive_add 0 if=none,id=u1,format=raw,file={work}/{name}.img", 1)
        g.mon("device_add usb-storage,bus=xhci.0,drive=u1,id=stick", 1)
        g.wait("mounted at /media/DRIVERS: 1 entries", 30)
        g.click(520, 752)
        time.sleep(2)
        g.click(160, 493)
        g.click(372, 256, double=True)
        g.wait("asked: Install the display driver", 20)
        time.sleep(2)
        g.keys("test1234")
        g.shot(name + "-ask")
        g.click(899, 534)
        ok = g.wait("display driver installed: org.sefar.driver.bochs", 20)
        time.sleep(2)
        g.shot(name)
        g.mon("device_del stick", 1)
        return ok

    def login(g):
        time.sleep(6)
        g.keys("test1234\n")
        g.wait("login mimi (desktop)", 20)
        time.sleep(4)

    if newer:
        g = Guest("5-newer")
        try:
            g.wait("took over the screen", 150)
            login(g)
            check(put(g, newer, "5-put"), "a newer driver replaces the one in use")
            first = len(g.log())
            g.click(669, 547)
            check(g.wait("services 0x1f ", 120, first), "after a restart the newer driver runs")
            g.wait("maps the scene of generation 1", 30, first)
            login(g)
            g.click(520, 752)
            check(g.wait("bochsdrv: speed after 64 jobs", 20), "it says how fast it is")
            print("\n".join(re.findall(r"bochsdrv: speed.*", g.log())[-3:]))
        finally:
            g.end()
        g = Guest("6-back")
        try:
            g.safe()
            g.wait("took over the screen", 120)
            login(g)
            check(put(g, pkg, "6-put"), "the older driver goes over the newer one")
        finally:
            first = len(g.log())
            g.mon("system_reset", 1)
            check(g.wait("services 0xf ", 150, first), "after a restart the older driver runs")
            g.end()
finally:
    shutil.rmtree(_dir, ignore_errors=True)
    print(work)
sys.exit(1 if fails else 0)
