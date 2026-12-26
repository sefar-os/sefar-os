#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Sound on the desktop (docs/audio-plan.md, audio 2), by mouse, in QEMU.

The top bar's speaker opens the sound panel; a click on its slider sets the
master volume; "Sound settings" opens Settings > Sound; "Test sound" plays
440 Hz at that volume (heard in QEMU's WAV file); after Mute, "Test sound"
is silent.

Positions are those of the default layout on a 1280 x 800 screen.

Usage: test-sound-ui.py DESKTOP_ISO
"""
import math, os, re, socket, struct, subprocess, sys, tempfile, time

iso = sys.argv[1]
work = tempfile.mkdtemp(prefix="sefar-sound-ui-")
sock = os.path.join(work, "q.sock")
serial, wav = f"{work}/serial.log", f"{work}/out.wav"
RATE = 48000
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "sound ui: " + what, flush=True)
    fails += not ok


disk = f"{work}/disk.img"
subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", disk, "65536"], check=True,
               stdout=subprocess.DEVNULL)
ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", os.environ.get("TEST_RAM", "4096M"), "-smp", "2", "-nic", "none",
                      "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                      "-drive", f"file={disk},format=raw,if=none,id=d0",
                      "-device", "virtio-blk-pci,drive=d0", "-display", "none",
                      "-serial", f"file:{serial}", "-monitor", f"unix:{sock},server,nowait",
                      "-no-reboot",
                      "-audiodev", f"wav,id=snd0,path={wav},out.frequency=48000",
                      "-device", "ich9-intel-hda", "-device", "hda-output,audiodev=snd0"])


def log():
    try:
        return open(serial, "rb").read().decode("utf-8", "replace")
    except OSError:
        return ""


def wait_log(text, timeout=120):
    end = time.time() + timeout
    while time.time() < end:
        if q.poll() is not None:
            raise RuntimeError("QEMU exited before " + text)
        if text in log():
            return True
        time.sleep(1)
    return False


def mon(cmd):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    s.sendall((cmd + "\n").encode())
    time.sleep(0.3)
    s.close()


def click_at(x, y):
    # PS/2 is relative: to the top-left corner first, then in small steps.
    cmds = ["mouse_move -100 -100"] * 30
    while x > 0 or y > 0:
        dx, dy = min(x, 20), min(y, 20)
        cmds.append(f"mouse_move {dx} {dy}")
        x, y = x - dx, y - dy
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock)
    for c in cmds:
        s.sendall((c + "\n").encode())
        time.sleep(0.03)
    time.sleep(0.5)
    s.close()
    mon("mouse_button 1")
    time.sleep(0.15)
    mon("mouse_button 0")
    time.sleep(3)


def screen():
    ppm = os.path.abspath(f"{work}/screen.ppm")
    if os.path.exists(ppm):
        os.remove(ppm)
    mon(f"screendump {ppm}")
    for _ in range(20):
        time.sleep(0.5)
        if os.path.exists(ppm) and os.path.getsize(ppm) > 1000000:
            break
    d = open(ppm, "rb").read()
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", d)
    w, px = int(m[1]), d[m.end():]

    def pixel(x, y):
        i = (y * w + x) * 3
        return px[i], px[i + 1], px[i + 2]
    return pixel


def blue(p):
    r, g, b = p
    return b > 170 and r < 120


try:
    check(wait_log("took over the screen", 240), "the desktop starts")
    check(wait_log("audio: listening on /run/audio/0", 60), "the sound service runs")
    for _ in range(60):
        if os.path.exists(sock):
            break
        time.sleep(1)
    time.sleep(20)
    # Close Welcome, Terminal and System Monitor so Settings always uses
    # the first window position, including on the live browser image.
    for x, y in [(242, 145), (206, 117), (127, 85)]:
        click_at(x, y)
    px = screen()
    dark = sum(1 for x in range(1055, 1085) for y in range(10, 32) if sum(px(x, y)) < 250)
    check(dark > 15, f"the top bar shows the speaker ({dark} dark pixels)")
    click_at(1067, 20)  # the speaker
    px = screen()
    check(blue(px(1000, 132)), f"the sound panel opens with the master volume ({px(1000, 132)})")
    click_at(1126, 132)  # the slider at about 74%
    px = screen()
    check(blue(px(1090, 132)) and not blue(px(1160, 132)),
          f"a click on the slider moves it ({px(1090, 132)}, {px(1160, 132)})")
    click_at(1176, 180)  # Sound settings
    px = screen()
    check(blue(px(530, 214)), f"Settings opens on Sound ({px(530, 214)})")
    click_at(686, 257)  # Test sound
    time.sleep(3)
    click_at(536, 257)  # Mute
    click_at(686, 257)  # Test sound, muted
    time.sleep(3)
finally:
    q.terminate()
    q.wait()

samples = []
try:
    raw = open(wav, "rb").read()
    data = raw[44:len(raw) - (len(raw) - 44) % 4]
    samples = [l for l, _ in struct.iter_unpack("<hh", data)]
except (OSError, struct.error) as e:
    check(False, f"QEMU wrote a WAV file ({e})")


def power(seg, f):
    k = 2 * math.cos(2 * math.pi * f / RATE)
    a = b = 0.0
    for x in seg:
        a, b = x + k * a - b, a
    return a * a + b * b - k * a * b


loud = [i for i, s in enumerate(samples) if abs(s) > 500]
check(len(loud) > RATE // 4, f"Test sound plays ({len(loud)} loud samples)")
if loud:
    seg = samples[loud[0] + RATE // 20:loud[0] + RATE // 20 + RATE // 4]
    total = sum(x * x for x in seg) * len(seg) / 2
    check(total and power(seg, 440) / total > 0.8, "it is 440 Hz")
    peak = max(abs(x) for x in seg)
    check(5000 < peak < 7200, f"at the volume chosen, about 74% (peak {peak} of 8192)")
    # Muted: the second Test sound adds no sound (one loud stretch only).
    last = loud[-1]
    check((last - loud[0]) / RATE < 1.0,
          f"after Mute, Test sound is silent (sound lasted {(last - loud[0]) / RATE:.1f} s)")

print("sound ui:", "all passed" if not fails else f"{fails} failed")
sys.exit(1 if fails else 0)
