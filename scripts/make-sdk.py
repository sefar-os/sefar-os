#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Assemble the Sefar OS SDK folder: what a developer needs to build apps
outside the system's source tree (docs/sdk-plan.md, step 2).

Usage: make-sdk.py OUT   (make sdk: OUT = build/sefar-sdk)

  OUT/bin/ssdk            the tool, built for this computer
  OUT/sdk, libsefar, gui   the crates an app builds on, with their sources
  OUT/manifest            the reader of sefar.toml (crates/manifest)
  OUT/rust-toolchain.toml the Rust the system is built with
  OUT/README.md, LICENSE-*, and the fonts' licences in gui/fonts

The crates' Cargo.toml files take values from the system's workspace
(`version.workspace = true`); here they are written out, and paths to
crates are made to point inside OUT, so that the folder stands alone.
"""
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CRATES = {
    # name in OUT: (source folder, files and folders to copy)
    "libsefar": ("userspace/libsefar", ["Cargo.toml", "build.rs", "user.ld", "src"]),
    "gui": ("userspace/gui", ["Cargo.toml", "src", "fonts"]),
    "sdk": ("userspace/sdk", ["Cargo.toml", "src"]),
    "sefar-gpu": ("crates/sefar-gpu", ["Cargo.toml", "src"]),
    "manifest": ("crates/manifest", ["Cargo.toml", "src"]),
    "sefar-3d": ("crates/sefar-3d", ["Cargo.toml", "src", "shaders"]),
}
# Dependencies between them, as the sources name them -> as OUT does.
PATHS = {
    '"../../crates/sefar-gpu"': '"../sefar-gpu"',
    '"../../crates/manifest"': '"../manifest"',
}


def die(msg):
    sys.exit("make-sdk: " + msg)


def workspace_values():
    text = open(os.path.join(ROOT, "userspace/Cargo.toml"), encoding="utf-8").read()
    m = re.search(r"^\[workspace\.package\]\n(.*?)(?:^\[|\Z)", text, re.S | re.M)
    if not m:
        die("no [workspace.package] in userspace/Cargo.toml")
    values = dict(re.findall(r'^(\w+)\s*=\s*("[^"]*")\s*$', m.group(1), re.M))
    for key in ("version", "edition", "license"):
        if key not in values:
            die(f"[workspace.package] gives no {key}")
    return values


def standalone(text, values):
    """A crate's Cargo.toml without the workspace: values written out."""
    def value(m):
        key = m.group(1)
        if key not in values:
            die(f"{key}.workspace: the workspace gives no {key}")
        return f"{key} = {values[key]}"
    text = re.sub(r"^(\w+)\.workspace\s*=\s*true\s*$", value, text, flags=re.M)
    for old, new in PATHS.items():
        text = text.replace(old, new)
    return text


def main():
    if len(sys.argv) != 2:
        die("usage: make-sdk.py OUT")
    out = os.path.abspath(sys.argv[1])
    # OUT is emptied first: it must be a folder this script made, or new.
    # (bin/msdk: one made before the tool was renamed ssdk.)
    if os.path.exists(out) and not any(
            os.path.isfile(os.path.join(out, b)) for b in ("bin/ssdk", "bin/msdk")):
        die(f"{out} exists and is not an SDK folder: not touching it")
    subprocess.run(["cargo", "build", "--release", "--offline", "--quiet",
                    "--manifest-path", os.path.join(ROOT, "tools/ssdk/Cargo.toml")], check=True)
    values = workspace_values()
    if os.path.isdir(out):
        shutil.rmtree(out)
    os.makedirs(os.path.join(out, "bin"))
    shutil.copy2(os.path.join(ROOT, "tools/ssdk/target/release/ssdk"), os.path.join(out, "bin/ssdk"))
    ignore = shutil.ignore_patterns(".DS_Store", "target", "Cargo.lock")
    for name, (src, items) in CRATES.items():
        for item in items:
            s, d = os.path.join(ROOT, src, item), os.path.join(out, name, item)
            if os.path.isdir(s):
                shutil.copytree(s, d, ignore=ignore)
            else:
                os.makedirs(os.path.dirname(d), exist_ok=True)
                shutil.copy2(s, d)
        toml = os.path.join(out, name, "Cargo.toml")
        text = standalone(open(toml, encoding="utf-8").read(), values)
        open(toml, "w", encoding="utf-8").write(text)
    # Every crate path must lead inside OUT, and nothing may still lean on
    # the workspace.
    for name in CRATES:
        text = open(os.path.join(out, name, "Cargo.toml"), encoding="utf-8").read()
        if "workspace" in text:
            die(f"{name}/Cargo.toml still names the workspace")
        # Dependencies: `name = { path = "..." }` (not `[lib] path`).
        for p in re.findall(r'\{[^}]*\bpath\s*=\s*"([^"]+)"', text):
            target = os.path.normpath(os.path.join(out, name, p))
            if os.path.commonpath([target, out]) != out or not os.path.isdir(target):
                die(f"{name}/Cargo.toml: path {p} leads outside the SDK folder")
    for f, as_name in [("rust-toolchain.toml", None), ("LICENSE-MIT", None), ("LICENSE-APACHE", None),
                       ("tools/ssdk/README.md", "README.md")]:
        shutil.copy2(os.path.join(ROOT, f), os.path.join(out, as_name or os.path.basename(f)))
    # The console font's licence travels with it.
    shutil.copy2(os.path.join(ROOT, "third_party/spleen/LICENSE"), os.path.join(out, "gui/fonts/LICENSE-spleen"))
    if not os.path.isfile(os.path.join(out, "gui/fonts/OFL.txt")):
        die("the font's licence (gui/fonts/OFL.txt) is missing")
    print(f"SDK: {out}")


if __name__ == "__main__":
    main()
