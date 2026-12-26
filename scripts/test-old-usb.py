#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""A laptop of 2012 with a fine screen: no PS/2 controller, the keyboard and
the pointer on a USB 2 controller (EHCI), 2560 x 1600 pixels. The desktop
must be drawn twice as large by itself, an account be made by typing, and
the size be chosen in Settings > Display. Beside it the same with a screen
of 1280 x 800, where nothing is doubled and there is nothing to choose.

QEMU's controller has high-speed devices only: what is behind a hub or
slower, as inside a real laptop, is tried in crates/usb-host.

Usage: test-old-usb.py ISO [PICTURES]
ISO: make iso MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=installed ISO=...
"""
import concurrent.futures, importlib.util, json, os, re, socket, subprocess, sys, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
iso = os.path.abspath(sys.argv[1])
pictures = sys.argv[2] if len(sys.argv) > 2 else "build/old-usb"
os.makedirs(pictures, exist_ok=True)
fails = 0


def check(ok, what):
    global fails
    print(("PASS" if ok else "FAIL") + ": old usb: " + what, flush=True)
    fails += not ok


INPUTS = ["-device", "usb-kbd,bus=e.0,usb_version=2,id=kbd", "-device", "usb-tablet,bus=e.0,usb_version=2,id=tablet"]


class Machine:
    def __init__(self, work, size, name, inputs=True):
        """The tools of test-app-safety.py, for a machine of its own."""
        spec = importlib.util.spec_from_file_location("ui", here + "/test-app-safety.py")
        self.ui = ui = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(ui)
        self.size, self.name, self.qmp = size, name, work + "/qmp"
        ui.out, ui.work, ui.disk, ui.serial, ui.sock = pictures, work, work + "/disk.img", work + "/log", work + "/mon"
        subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", ui.disk, "131072"], check=True, stdout=subprocess.DEVNULL)
        ui.put(b"lang en\nkeyboard en\ntheme dark\n", "desktop.cfg")
        ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                                "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
        ui.q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35,i8042=off", "-cpu", "max", "-m", "1G", "-smp", "2",
                                 "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                                 "-drive", f"file={ui.disk},format=raw,if=none,id=d0", "-device", "virtio-blk-pci,drive=d0",
                                 "-vga", "none", "-device", f"VGA,vgamem_mb=64,edid=on,xres={size[0]},yres={size[1]}",
                                 "-device", "usb-ehci,id=e", *(INPUTS if inputs else []),
                                 "-nic", "none", "-display", "none", "-serial", f"file:{ui.serial}",
                                 "-monitor", f"unix:{ui.sock},server,nowait",
                                 "-qmp", f"unix:{self.qmp},server,nowait", "-no-reboot"])

    def click(self, x, y):
        """At a place of the picture, in its own pixels."""
        s = socket.socket(socket.AF_UNIX)
        s.connect(self.qmp)
        f = s.makefile("rw")
        f.readline()
        def send(name, **args):
            f.write(json.dumps({"execute": name, "arguments": args}) + "\n")
            f.flush()
            while "return" not in (a := json.loads(f.readline())):
                assert "error" not in a, a
        def to(x, y):
            at = [min(v * 32767 // (n - 1), 32767) for v, n in zip((x, y), self.size)]
            send("input-send-event", events=[{"type": "abs", "data": {"axis": a, "value": v}} for a, v in zip("xy", at)])
            time.sleep(0.15)
        send("qmp_capabilities")
        # Its first report only says where it is: by way of the corners.
        for p in [(self.size[0] - 1, self.size[1] - 1), (0, 0), (x, y)]:
            to(*p)
        for down in (True, False):
            send("input-send-event", events=[{"type": "btn", "data": {"button": "left", "down": down}}])
            time.sleep(0.15)
        s.close()
        time.sleep(2)

    def picture(self, step):
        """(width, height, is every pixel a square of four?, the pixels)"""
        w, px = self.ui.screen(f"{self.name}-{step}")
        h = len(px) // 3 // w
        odd = 0
        for y in range(0, h - 1, 2):
            a, b = px[y * w * 3:(y + 1) * w * 3], px[(y + 1) * w * 3:(y + 2) * w * 3]
            odd += a != b or any(a[c::6] != a[c + 3::6] for c in range(3))
        return w, h, odd < h // 200, px


def run(work, size, name, steps):
    m = Machine(work, size, name)
    ui = m.ui
    try:
        check(ui.wait_log("took over the screen", 150), f"{name}: the desktop starts")
        time.sleep(10)
        ui.keys(f"mimi\t{ui.PASSWORD}\t{ui.PASSWORD}\n")
        check(ui.wait_log("first run: account mimi created", 60), f"{name}: an account is made with the keyboard on EHCI")
        time.sleep(8)
        steps(m)
        check(not re.search("PANIC|SEFAR STOPPED", ui.log()), f"{name}: no failure in the log")
    finally:
        open(f"{pictures}/{name}.log", "w").write(ui.log())
        ui.q.kill()
        ui.q.wait()


def unplugged(m):
    """The keyboard is pulled out: the pointer goes on; and in again."""
    ui = m.ui
    ui.mon("device_del kbd")
    check(ui.wait_log("[usb] port 03.0-1: disconnected", 10), "the keyboard is pulled out")
    was = m.picture("without")
    m.click(120, 700)  # an icon of the desktop
    check(ui.screen(f"{m.name}-clicked")[1] != was[3], "the pointer beside it still works")
    ui.mon("device_add usb-kbd,bus=e.0,usb_version=2,id=kbd,port=1")
    check(ui.wait_log("Keyboard (boot protocol)", 10, since=1), "it is plugged in again")
    # A terminal has the keys: the first that opened with the account.
    before = ui.screen(f"{m.name}-again")[1]
    ui.keys("hello")
    time.sleep(1)
    check(ui.screen(f"{m.name}-typed")[1] != before, "and types")


def fine(m):
    ui = m.ui
    check("[usb] EHCI" in ui.log(), "the kernel drives the controller")
    w, h, double, _ = m.picture("start")
    check((w, h) == (2560, 1600) and double, f"2560 x 1600: everything twice as large by itself ({w} x {h}, {double})")
    m.click(1640, 1503)  # the Dock: Settings
    time.sleep(2)
    m.click(530, 482)  # Display
    m.click(1912, 1200)  # Size of everything: 100%
    check(ui.wait_log("screen now 2560x1600 (100%)", 20), "Settings > Display: 100% is taken")
    time.sleep(2)
    check(not m.picture("small")[2], "and drawn: every pixel its own")
    m.click(1032, 600)  # the window kept its place, now in the screen's own pixels: 200%
    check(ui.wait_log("screen now 2560x1600 (200%)", 20), "back to 200% (a click lands on the new layout)")
    time.sleep(2)
    check(m.picture("large")[2], "and drawn twice as large again")
    end = time.time() + 20
    while b"scale 200" not in (ui.on_disk("desktop.cfg") or b"") and time.time() < end:
        time.sleep(1)
    check(b"scale 200" in (ui.on_disk("desktop.cfg") or b""), "the choice is kept on the disk")


def plain(m):
    w, h, double, _ = m.picture("start")
    check((w, h) == (1280, 800) and not double, f"1280 x 800: nothing doubled ({w} x {h}, {double})")
    unplugged(m)


def unheard(work):
    """Nothing to type or point with: what is on USB is shown, until a key."""
    m = Machine(work, (1280, 800), "unheard", inputs=False)
    ui = m.ui
    try:
        check(ui.wait_log("nothing typed or moved", 180), "with no keyboard and no mouse, the desktop says what is on USB")
        time.sleep(2)
        with_note = m.picture("note")[3]
        ui.mon("device_add usb-kbd,bus=e.0,usb_version=2,id=kbd")
        check(ui.wait_log("Keyboard (boot protocol)", 10), "a keyboard is plugged in")
        time.sleep(1)
        ui.keys("a")
        time.sleep(2)
        row = 700 * 1280 * 3  # through the note, near the bottom
        check(m.picture("gone")[3][row:row + 3840] != with_note[row:row + 3840], "and a key takes the note away")
    finally:
        ui.q.kill()
        ui.q.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="sefar-old-") as a, tempfile.TemporaryDirectory(prefix="sefar-old-") as b:
        with concurrent.futures.ThreadPoolExecutor() as both:
            runs = [both.submit(run, a, (2560, 1600), "fine", fine), both.submit(run, b, (1280, 800), "plain", plain)]
        [r.result() for r in runs]  # what went wrong there ends this too
    with tempfile.TemporaryDirectory(prefix="sefar-old-") as c:
        unheard(c)
    sys.exit(1 if fails else 0)
