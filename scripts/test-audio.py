#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Sound in QEMU (docs/audio-plan.md), heard through a WAV file.

QEMU gets an ICH9 HDA controller with an output codec whose sound goes to a
WAV file, which is then analysed (Goertzel: how much of the sound is at a
given pitch).

1. KERNEL_ISO (`audio-test=kernel`): the kernel's driver alone plays one
   second of 440 Hz (audio 1). The WAV must hold that tone: not silence,
   not noise, not another pitch, not loud.
2. SERVICE_ISO (`audio-test`): init starts the sound service audio.sr and
   `play --selftest`. Two programs play 440 Hz and 660 Hz at once: both
   must be heard together. Then the service is killed: silence, init starts
   it again, and 440 Hz plays alone (audio 2).

Usage: test-audio.py KERNEL_ISO SERVICE_ISO
"""
import math, os, re, struct, subprocess, sys, tempfile, time

RATE = 48000
fails = 0


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "audio: " + what, flush=True)
    fails += not ok


def boot(iso, done, timeout=150):
    """Boot ISO until `done` is in the serial log; (log text, left samples)."""
    work = tempfile.mkdtemp(prefix="sefar-audio-")
    serial, wav = f"{work}/serial.log", f"{work}/out.wav"
    ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                            "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
    q = subprocess.Popen(["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "512M", "-smp", "2",
                          "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso,
                          "-display", "none", "-serial", f"file:{serial}", "-no-reboot",
                          "-audiodev", f"wav,id=snd0,path={wav},out.frequency=48000",
                          "-device", "ich9-intel-hda", "-device", "hda-output,audiodev=snd0"])

    def log():
        try:
            return open(serial, "rb").read().decode("utf-8", "replace")
        except OSError:
            return ""

    end = time.time() + timeout
    while time.time() < end and done not in log():
        time.sleep(1)
    time.sleep(2)
    q.terminate()
    q.wait()
    # QEMU fills in the RIFF sizes only on a clean exit; read the header's
    # format and take every byte after the 44-byte header as samples.
    samples = []
    try:
        raw = open(wav, "rb").read()
        ch, rate, _, _, bits = struct.unpack_from("<HIIHH", raw, 22)
        check(raw[:4] == b"RIFF" and raw[8:12] == b"WAVE" and (rate, ch, bits) == (RATE, 2, 16),
              f"QEMU writes 48000 Hz 16-bit stereo ({rate} Hz, {ch} ch, {bits} bit)")
        data = raw[44:len(raw) - (len(raw) - 44) % 4]
        samples = [l for l, _ in struct.iter_unpack("<hh", data)]
    except (OSError, struct.error) as e:
        check(False, f"QEMU wrote a WAV file ({e})")
    return log(), samples


def power(seg, f):  # Goertzel
    k = 2 * math.cos(2 * math.pi * f / RATE)
    a = b = 0.0
    for x in seg:
        a, b = x + k * a - b, a
    return a * a + b * b - k * a * b


def share(seg, f):
    """Fraction of the segment's energy at pitch f."""
    total = sum(x * x for x in seg) * len(seg) / 2
    return power(seg, f) / total if total else 0.0


def sounds(samples, quiet_ms=300):
    """Loud stretches: [(start, end)] in samples, split by silences."""
    out, start, last = [], None, None
    gap = RATE * quiet_ms // 1000
    for i, s in enumerate(samples):
        if abs(s) > 500:
            if start is None or i - last > gap:
                if start is not None:
                    out.append((start, last))
                start = i
            last = i
    if start is not None:
        out.append((start, last))
    return out


# ---- 1. the kernel's driver alone (audio 1)
text, samples = boot(sys.argv[1], "[hda] test tone")
hda = [l for l in text.splitlines() if l.startswith("[hda]")]
print("\n".join(hda))
check(any("output: codec" in l for l in hda), "the driver finds the controller, the codec and an output path")
check("[hda] test tone done" in text, "the kernel plays the test tone")
loud = [i for i, s in enumerate(samples) if abs(s) > 1000]
check(len(loud) > 24000, f"the WAV holds sound, not silence ({len(loud)} loud samples)")
if loud:
    seg = samples[loud[0]:loud[0] + 24000]  # half a second from the start of the tone
    others = max(power(seg, f) for f in (220, 330, 550, 660, 880, 1000))
    check(share(seg, 440) > 0.8, f"most of its energy is at 440 Hz ({100 * share(seg, 440):.0f}%)")
    check(power(seg, 440) > 100 * others, "other pitches are absent")
    peak = max(abs(x) for x in seg)
    check(6000 < peak < 11000, f"it is a quarter of full scale, not loud (peak {peak})")

# ---- 2. the sound service (audio 2)
text, samples = boot(sys.argv[2], "[audio-test] done")
for l in text.splitlines():
    if l.startswith("[audio-test]") or l.startswith("audio:") or "audio service" in l:
        print(l)
check("audio: listening on /run/audio/0" in text, "init starts audio.sr through the kernel's check")
check("[audio-test] two programs played together" in text, "two programs play at once")
check("[audio-test] service stopped" in text and "[audio-test] played after restart" in text,
      "the service is stopped, init starts it again, and sound plays again")
# Only the half-second tone after the restart belongs to the new DMA ring.
# A stationary ring or stale counters from the first pair must not pass.
pcm = re.search(r"\[audio-test\] PCM: (\d+) non-silent frames", text)
elapsed = re.search(r"\[audio-test\] stream: running, .*? (\d+) ms played", text)
check(pcm is not None and RATE * 0.45 <= int(pcm[1]) <= RATE // 2,
      "the new ring counts only non-silent frames since restart")
check(elapsed is not None and int(elapsed[1]) >= 450,
      "DMA advances while playing the second tone")
check("[audio-test] Codec setup: stream 0x10, pin ctl 0x40" in text,
      "the emulated line output reports stream tag 1 and output enabled")
check("FAIL" not in "".join(l for l in text.splitlines() if l.startswith("[audio-test]")),
      "the self-test reports no failure")
parts = [(a, b) for a, b in sounds(samples) if b - a > RATE // 4]
print("audio: loud parts (s):", [(round(a / RATE, 2), round(b / RATE, 2)) for a, b in parts])
check(len(parts) >= 2, f"two separate sounds, with silence between ({len(parts)} found)")
if len(parts) >= 2:
    a, b = parts[0]
    seg = samples[a + RATE // 10:a + RATE // 10 + RATE // 2]
    s440, s660 = share(seg, 440), share(seg, 660)
    check(s440 > 0.3 and s660 > 0.3 and s440 + s660 > 0.9,
          f"440 Hz and 660 Hz are heard together ({100 * s440:.0f}% + {100 * s660:.0f}%)")
    peak = max(abs(x) for x in seg)
    check(4000 < peak < 12000, f"mixed at the 50% master volume, not clipped (peak {peak})")
    a, b = parts[-1]
    seg = samples[a + RATE // 20:min(b, a + RATE // 20 + RATE // 4)]
    check(share(seg, 440) > 0.8 and share(seg, 660) < 0.05,
          f"after the restart 440 Hz plays alone ({100 * share(seg, 440):.0f}%)")
    gap = (a - parts[0][1]) / RATE
    check(gap > 0.5, f"silence while the service was gone ({gap:.1f} s)")

print("audio:", "all passed" if not fails else f"{fails} failed")
sys.exit(1 if fails else 0)
