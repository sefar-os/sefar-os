# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Draw docs/architecture.svg, the Sefar OS architecture diagram.

Usage: python3 scripts/draw-architecture.py [OUTPUT] (default docs/architecture.svg)
Edit the bands below when a layer changes.
"""
import html, sys

W = 1200
X0, X1 = 24, W - 24
FONT = "-apple-system, 'Segoe UI', Helvetica, Arial, sans-serif"
out = []
e = html.escape


def text(x, y, s, size=12, weight=400, fill="#2b2b2b", anchor="middle"):
    out.append(f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" '
               f'fill="{fill}" text-anchor="{anchor}">{e(s)}</text>')


def box(x, y, w, h, title, lines, stroke, fill="#ffffff", tfill=None):
    out.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="9" fill="{fill}" '
               f'stroke="{stroke}" stroke-width="1.4"/>')
    cx = x + w / 2
    text(cx, y + 21, title, 13.5, 700, tfill or "#1E1410")
    for i, line in enumerate(lines):
        text(cx, y + 40 + i * 16, line, 11.5, 400, "#4a4a4a")


def band(y, h, name, sub, stroke, fill, boxes, box_h, fills=None):
    out.append(f'<rect x="{X0}" y="{y}" width="{X1 - X0}" height="{h}" rx="14" '
               f'fill="{fill}" stroke="{stroke}" stroke-width="1"/>')
    text(X0 + 16, y + 22, name, 13, 800, stroke, "start")
    text(X0 + 16 + len(name) * 9.2 + 10, y + 22, sub, 11.5, 400, "#6b6b6b", "start")
    n = len(boxes)
    gap = 12
    inner = X1 - X0 - 32
    weights = [b[2] if len(b) > 2 else 1 for b in boxes]
    unit = (inner - gap * (n - 1)) / sum(weights)
    x = X0 + 16
    for (title, lines, *rest), wt in zip(boxes, weights):
        w = unit * wt
        box(x, y + 34, w, box_h, title, lines, stroke)
        x += w + gap


y = 0
out.append(f'<rect width="{W}" height="@H@" rx="18" fill="#FFFCF8"/>')
text(X0 + 4, 42, "Sefar OS architecture", 24, 800, "#1E1410", "start")
text(X0 + 4, 64, "version 0.65 · x86-64 · written in Rust · boots with UEFI · "
     "everything above the kernel runs in its own address space (ring 3)", 12.5, 400, "#6b6b6b", "start")
y = 84

band(y, 150, "APPLICATIONS", "user space · ring 3", "#C4693A", "#FFF1E6", [
    ("Sefar Browser", ["Chromium 160: Blink, V8, Skia", "WebGL 1 and 2: ANGLE + SwiftShader",
                       "a native Sefar program"], 1.15),
    ("Desktop apps", ["Files · Settings · Terminal", "System Monitor · Install",
                      "your apps (.sr packages)"]),
    ("AI assistant and agents", ["act only through the", "Permission Gateway",
                                 "sandboxed · audit log"]),
    ("Linux programs", ["static and dynamic musl", "Wayland clients",
                        "development builds only"], 0.9),
], 104)
y += 162

band(y, 132, "NATIVE PLATFORM", "what apps are built on", "#7A5BC7", "#F4F0FF", [
    ("libsefar", ["the Rust runtime:", "syscalls, threads, sockets"]),
    ("relibc + libc++", ["C and C++ programs", "run natively"]),
    ("Sefar SDK · ssdk", ["builds signed .sr apps", "on macOS and Linux"]),
    ("GPU API v2", ["scenes, layers, tiles", "and the cursor"]),
    ("Driver SDK", ["display drivers as", "signed .sr packages"]),
], 86)
y += 144

band(y, 150, "SYSTEM SERVICES", "signed by Sefar OS · each in its own sandbox", "#3C7DC4", "#EDF5FF", [
    ("init", ["service manager", "boot modes, restarts"], 0.8),
    ("Sefar Display + desktop", ["compositor, windows, Dock", "consent sheet (system only)",
                                 "Wayland server"], 1.2),
    ("Sefar GPU Manager", ["starts the signed driver", "for the card present:",
                           "intel-gen7 · intel-gen9 · bochs"], 1.2),
    ("audio.sr", ["mixes every program's", "sound, outside the kernel"]),
    ("login · passwd", ["users, administrators", "PBKDF2 passwords"], 0.9),
    ("network tools", ["wifi · http (TLS 1.3)", "ping · host · httpd"], 0.9),
], 104)
y += 162

out.append(f'<rect x="{X0}" y="{y}" width="{X1 - X0}" height="40" rx="10" fill="#1E1410"/>')
text(W / 2, y + 25, "▲ ▼   syscall / sysret · Sefar ABI (plus the Linux ABI for compatible programs) · "
     "every user pointer is checked · fuzzed", 12.5, 600, "#FBE9DC")
y += 52

band(y, 150, "SEFAR KERNEL", "ring 0 · Rust no_std · no crate dependencies from outside", "#B0532B", "#FDEEE5", [
    ("Processes and security", ["ELF loader, sandboxes, users", "W^X · ASLR · SMEP/SMAP",
                                "signatures · consent · audit"], 1.25),
    ("Scheduler", ["several cores (SMP)", "preemptive, per-CPU"], 0.85),
    ("Memory", ["page tables, kernel heap", "shared memory"], 0.9),
    ("File systems", ["VFS · initrd · tmpfs", "FAT32 · ext2",
                      "USB drives in /media"]),
    ("Network", ["TCP/IP · DHCP · DNS", "inbound firewall",
                 "802.11 and WPA2"]),
    ("GPU core", ["graphics memory (GGTT)", "copy and render engines",
                  "hardware cursor"]),
], 104)
y += 162

band(y, 150, "DRIVERS", "written for Sefar OS from public specifications", "#3F8A4F", "#EEF8EF", [
    ("Storage", ["SATA (AHCI) · NVMe", "VirtIO"], 0.9),
    ("USB", ["xHCI · hubs", "keyboard, mouse (HID)", "mass storage"], 0.95),
    ("Network", ["Intel e1000 family", "Realtek RTL8168",
                 "Intel Wi-Fi 6000 family"], 1.1),
    ("Sound", ["Intel HD Audio", "HDMI audio"], 0.85),
    ("Input and power", ["PS/2 · I2C-HID touchpads", "ACPI: its own AML interpreter",
                         "power, lid, brightness"], 1.25),
    ("Display", ["UEFI framebuffer", "GPU drivers run as services"], 1.05),
], 104)
y += 162

band(y, 112, "FIRMWARE AND HARDWARE", "", "#7a7a7a", "#F3F3F3", [
    ("UEFI firmware + Sefar Boot", ["our own loader, in Rust"]),
    ("x86-64 PC", ["Intel graphics, network and sound", "tested in QEMU and on three computers"], 1.4),
], 68)
y += 124

svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {y}" width="{W}" height="{y}" '
       f'font-family="{FONT}" role="img" aria-label="Sefar OS architecture">\n'
       f'<title>Sefar OS architecture</title>\n' + "\n".join(out).replace("@H@", str(y)) + "\n</svg>\n")
open(sys.argv[1] if len(sys.argv) > 1 else "docs/architecture.svg", "w").write(svg)
print(y)
