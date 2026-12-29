#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Draw an SDK app's window on this computer, without Sefar OS or QEMU, at
every approved size, dark and light, in both languages (PNG files).

The app's own drawing code runs, with the real `gui` and SDK drawing code
over a stand-in for the system (scripts/preview/libsefar.rs). It shows the
inside of the window only: it is for looking at a layout quickly, and no
proof that the app works on the system.

Usage: preview-app.py calculator [OUT [PART]]   (OUT: build/preview/NAME;
                                 PART: only pictures with it in their name)
       preview-app.py test [app]         the tests of gui, the SDK and the apps
"""
import os
import re
import shutil
import struct
import subprocess
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APPS = {"calculator": "examples/calculator", "editor": "userspace/editor", "images": "userspace/images", "sheet": "apps/sheet",
        # Not an SDK app: a part of the desktop, over a picture of a screen.
        "shot": "userspace/desktop"}
# Crates of an app's own.
CRATES = {"sheet": {"sheet-core": "apps/sheet/core"}}
# Modules with tests of their own, which name each other through `super`.
TESTED = {"userspace/editor/src": ("doc", "page"), "userspace/desktop/src": ("shot_view",),
          "userspace/desktop/src/wayland": ("clipboard",),
          "userspace/images/src": ("viewer",),
          "apps/sheet/src": ("typing", "view", "window", "words")}
name = sys.argv[1]
testing = name == "test"
app = os.path.join(ROOT, APPS["calculator" if testing else name])
out = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 else os.path.join(ROOT, "build/preview", name)
work = os.path.join(ROOT, "build/preview/work")


def put(path, text):
    """Write only what changed, so that cargo builds only that."""
    path = os.path.join(work, path)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if not os.path.isfile(path) or open(path, encoding="utf-8").read() != text:
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def crate(name, deps=(), kind="lib"):
    lines = "".join(f'{d} = {{ path = "{os.path.join("..", p)}" }}\n' for d, p in deps)
    put(f"{name}/Cargo.toml", f'[package]\nname = "{ {"sdk": "sefar-sdk", "manifest": "sefar-manifest", "picture": "sefar-picture"}.get(name, name)}"\n'
        f'version = "0.1.0"\nedition = "2024"\n\n[dependencies]\n{lines}')


put("Cargo.toml", '[workspace]\nresolver = "3"\nmembers = ["libsefar", "gui", "manifest", "picture", "sdk", "app"]\n'
    '[profile.dev]\nopt-level = 1\ndebug = 0\n')
crate("libsefar")
put("libsefar/src/lib.rs", read("scripts/preview/libsefar.rs"))
crate("gui", [("libsefar", "libsefar")])
crate("manifest")
crate("picture")
crate("sdk", [("libsefar", "libsefar"), ("gui", "gui"), ("sefar-manifest", "manifest")])
for c, src in [("gui", "userspace/gui"), ("manifest", "crates/manifest"), ("picture", "crates/picture"), ("sdk", "userspace/sdk")]:
    for f in sorted(os.listdir(os.path.join(ROOT, src, "src"))):
        text = read(f"{src}/src/{f}")
        if (c, f) == ("sdk", "lib.rs"):
            text += "\npub mod preview;\n"
        put(f"{c}/src/{f}", text)
put("sdk/src/preview.rs", read("scripts/preview/preview.rs"))
os.makedirs(os.path.join(work, "gui/fonts"), exist_ok=True)
for f in os.listdir(os.path.join(ROOT, "userspace/gui/fonts")):
    a, b = os.path.join(ROOT, "userspace/gui/fonts", f), os.path.join(work, "gui/fonts", f)
    if not os.path.isfile(b) or open(a, "rb").read() != open(b, "rb").read():
        shutil.copyfile(a, b)
crate("app", [("sefar-sdk", "sdk"), ("sefar-picture", "picture"), ("gui", "gui"), ("libsefar", "libsefar")]
      + [(c, os.path.join(ROOT, d)) for n in (CRATES if testing else [name]) for c, d in CRATES.get(n, {}).items()])
env = dict(os.environ, CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=os.path.join(work, "target"))
if testing:
    put("app/src/main.rs", "extern crate alloc;\nfn main() {}\n" + "".join(
        f"#[allow(dead_code)]\nmod t{i} {{\n" + "".join(
            f'#[path = "{ROOT}/{d}/{m}.rs"]\npub mod {m};\n' for m in ms) + "}\n"
        for i, (d, ms) in enumerate(TESTED.items())))
    sys.exit(subprocess.run(["cargo", "test", "--quiet", "-j", "1", *(f"-p={p}" for p in sys.argv[2:] or ["gui", "sefar-sdk", "app"]),
                             # one by one: gui/src/timing.rs counts for one thread
                             "--", "--test-threads=1"],
                            cwd=work, env=env).returncode)
put("app/src/main.rs", read(f"scripts/preview/{name}.rs").replace("APP/", app + "/").replace("ROOT/", ROOT + "/"))

os.makedirs(out, exist_ok=True)
for f in os.listdir(out):
    if f.endswith((".rgb", ".png")):
        os.remove(os.path.join(out, f))
subprocess.run(["cargo", "run", "--quiet", "-j", "1", "-p", "app", "--", out, *sys.argv[3:]], cwd=work, env=env, check=True)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


count = 0
for f in sorted(os.listdir(out)):
    m = re.fullmatch(r"(.+)\.(\d+)x(\d+)\.rgb", f)
    if not m:
        continue
    w, h = int(m[2]), int(m[3])
    raw = open(os.path.join(out, f), "rb").read()
    rows = b"".join(b"\0" + raw[y * w * 3:(y + 1) * w * 3] for y in range(h))
    with open(os.path.join(out, m[1] + ".png"), "wb") as p:
        p.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(rows, 3)) + chunk(b"IEND", b""))
    os.remove(os.path.join(out, f))
    count += 1
print(f"{count} pictures in {os.path.relpath(out, ROOT)}")
