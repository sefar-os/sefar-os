#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Write the licence notices of everything compiled into Sefar Browser.

Usage: scripts/chromium-credits.py [OUTPUT] (default: <src>/out/headless/CREDITS.txt)
Environment: CHROMIUM_SRC (default build/ports/chromium/full).

Two sources, so that nothing linked is left out:

1. Chromium's own tools/licenses/licenses.py (`license_file --format txt`),
   run on the sefar-browser target. Its depot_tools imports are used only
   for checks this command does not run, so an empty stand-in is put on the
   path; gn gets the root target the build directory was generated with.

2. Every source file under a third_party folder that the build compiles,
   read from the .ninja files of out/headless and, for the WebGL build, of
   out/sefar-angle and out/sefar-vk. Our copy of Chromium holds only the
   files the build needs, so licenses.py misses some (Skia, Blink's LGPL
   parts, libc++ and others). For each compiled file, the nearest folder
   above it that has a README.chromium (or is named by one, as the Rust
   crates are) or a licence file is its owner. An owner that licenses.py did
   not list gets its licence files: those next to it, else the ones its
   README.chromium names in `License File:`. A text already in the list is
   not repeated. A compiled file with no owner, or an owner with no licence
   file, stops the script, unless its top folder is in KNOWN below.
"""
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = pathlib.Path(os.environ.get("CHROMIUM_SRC", ROOT / "build/ports/chromium/full")).resolve()
OUT_DIR = SRC / "out/headless"
TARGET = "//headless:sefar-browser"
GN = SRC.parent / "gn"
OUTPUT = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else OUT_DIR / "CREDITS.txt"

TOPS = [SRC / p for p in ("third_party", "v8/third_party", "base/third_party",
                          "net/third_party", "buildtools/third_party")]
LICENCE_NAME = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE)", re.I)
INCLUDE = re.compile(r"-I\.\./\.\./(\S*third_party/[^\s$]+)")
SOURCE = re.compile(r"\.\./\.\./(\S*third_party/\S+?\.(?:c|cc|cpp|cxx|S|s|asm|rs|m|mm))(?=[\s|]|$)")
# Top folders whose compiled files may have no owner, and why that is right.
KNOWN = {
    # Blink's own code is Chromium's (its licence opens this list); its LGPL
    # parts carry their own licence files, which are found and added.
    "third_party/blink": None,
    "buildtools/third_party/libc++": None,  # configuration; libc++ is third_party/libc++
    "third_party/neon_2_sse": None,  # an include path only; empty in our copy (ARM to x86)
    "third_party/smhasher": "MurmurHash2 and MurmurHash3 were written by Austin Appleby "
    "and placed in the public domain; the author disclaims copyright to this source code.",
    "third_party/rust-toolchain": "rust",  # the Rust standard library, see rust_notice()
}


def section(name, text):
    bar = "-" * 20
    return f"{bar}\n{name}\n{bar}\n{text.rstrip()}\n\n"


def run_licenses_py(tmp):
    stub = tmp / "depot_tools"
    custom = stub / "metadata/fields/custom"
    custom.mkdir(parents=True)
    for f in ("gclient.py", "breakpad.py", "metadata/__init__.py",
              "metadata/fields/__init__.py", "metadata/fields/custom/__init__.py"):
        (stub / f).touch()
    (custom / "license_allowlist.py").write_text(
        "def get_license_validation_status(*a, **k):\n"
        "    raise RuntimeError('not used by license_file')\n")
    # The root target the build directory was generated with (build.ninja).
    ninja = (OUT_DIR / "build.ninja").read_text()
    root = re.search(r"--root-target=(\S+)", ninja).group(1).replace("$:", ":")
    wrap = tmp / "gn.py"
    wrap.write_text(
        "import os, sys\n"
        f"gn = {str(GN)!r}\n"
        f"os.execv(gn, [gn, '--root-target={root}', '--root-pattern={root}'] + sys.argv[1:])\n")
    # licenses.py reads Chromium's main LICENSE; our copy may lack it.
    if not (SRC / "LICENSE").exists():
        (SRC / "LICENSE").write_bytes((SRC.parent / "components/LICENSE").read_bytes())
    out = tmp / "credits.txt"
    env = dict(os.environ, PYTHONPATH=str(stub), LICENSES_GN_PATH=str(wrap))
    subprocess.run(
        [sys.executable, "tools/licenses/licenses.py", "license_file", "--format", "txt",
         "--gn-out-dir", str(OUT_DIR), "--gn-target", TARGET, "--exclude-build-tool-deps",
         str(out)],
        cwd=SRC, env=env, check=True, stdout=subprocess.DEVNULL)
    return out.read_text(errors="replace")


def compiled_sources():
    """Compiled files, plus one name inside each include folder, so that
    header-only libraries (Eigen and others) are counted too."""
    files = set()
    for out in (OUT_DIR, SRC / "out/sefar-angle", SRC / "out/sefar-vk"):
        if (out / "obj").is_dir():
            for f in (out / "obj").rglob("*.ninja"):
                text = f.read_text(errors="replace")
                files.update(SOURCE.findall(text))
                files.update(d.rstrip("/") + "/(include)" for d in INCLUDE.findall(text)
                             if (SRC / d).is_dir())
    return files


def parse_readme(path):
    text = path.read_text(errors="replace").split("\nDescription:")[0]
    return dict(re.findall(r"^([A-Za-z ]+): *(.*)$", text, re.M))


def named_files(readme, meta):
    """The licence files a README.chromium names (`//` is Chromium's root)."""
    files = []
    for name in (meta.get("License File") or "").split(","):
        name = name.strip()
        if not name or name.upper() == "NOT_SHIPPED":
            continue
        p = SRC / name[2:] if name.startswith("//") else readme.parent / name
        files.append(pathlib.Path(os.path.normpath(p)))
    return files


def readme_index():
    """Folder -> README.chromium, including folders a README names only
    through its `License File:` (the Rust crates' vendor folders)."""
    index = {}
    for top in TOPS:
        if not top.is_dir():
            continue
        for readme in top.rglob("README.chromium"):
            index.setdefault(readme.parent, readme)
            raw = parse_readme(readme).get("License File") or ""
            for vendor in re.findall(r"(third_party/rust/\S*?/vendor/[^/,\s]+)", raw):
                index.setdefault(SRC / vendor, readme)
    return index


def own_licences(d):
    return sorted(p for p in d.iterdir() if p.is_file() and LICENCE_NAME.match(p.name)
                  and p.suffix not in (".py", ".gn", ".h", ".cc", ".c", ".rs"))


def owner(rel, index):
    d = (SRC / rel).parent
    while d != SRC and d not in TOPS:
        if d in index or own_licences(d):
            return d
        d = d.parent
    return None


def known(rel):
    for k, v in KNOWN.items():
        if rel.startswith(k + "/"):
            return k, v
    return None


def rust_notice():
    lic = SRC / "third_party/rust-toolchain/share/doc/rustc/licenses"
    text = ("The Rust standard library (core, alloc, std), compiled into Sefar Browser, "
            "is dual-licensed under the MIT license or the Apache License 2.0.\n\n")
    return text + (lic / "MIT.txt").read_text() + "\n\n" + (lic / "Apache-2.0.txt").read_text()


def squash(text):
    return re.sub(r"\s+", " ", text).strip()


def main():
    with tempfile.TemporaryDirectory() as t:
        credits = run_licenses_py(pathlib.Path(t))
    names = set(credits.splitlines())
    have = squash(credits)
    index = readme_index()
    extra, missing, owners, notes = [], set(), set(), set()
    later = []
    for rel in sorted(compiled_sources()):
        d = owner(rel, index)
        if d is not None:
            owners.add(d)
        elif known(rel):
            notes.add(known(rel))
        elif rel.endswith("/(include)"):
            later.append(rel)
        else:
            missing.add(str(pathlib.Path(rel).parent))
    # An include folder with no owner of its own (Chromium's config headers
    # next to a library, or a library's parent folder) is fine when its top
    # third_party folder already has an owner.
    for rel in later:
        top = SRC / rel.split("/(include)")[0]
        while top.parent not in TOPS and top != SRC:
            top = top.parent
        if not any(o == top or top in o.parents for o in owners):
            missing.add(rel.replace("/(include)", ""))
    for d in sorted(owners):
        readme = index.get(d)
        meta = parse_readme(readme) if readme else {}
        name = meta.get("Name")
        if meta.get("Shipped", "yes").strip().lower() == "no" or (name and name in names):
            continue
        files = own_licences(d) or (named_files(readme, meta) if readme else [])
        files = [f for f in files if f.is_file()]
        if not files:
            missing.add(str(d.relative_to(SRC)) + " (licence file not in our copy)")
            continue
        parts = []
        for p in files:
            text = p.read_text(errors="replace").rstrip()
            first = next((line.strip() for line in text.splitlines() if line.strip()), "")
            if squash(text) in have:
                # The same text is given above, for another component.
                parts.append(f"[{p.relative_to(SRC)}]\nThe same text as given above, "
                             f"beginning: {first}")
                continue
            have += " " + squash(text)
            parts.append(f"[{p.relative_to(SRC)}]\n{text}")
        if parts:
            extra.append(section(name or str(d.relative_to(SRC)), "\n\n".join(parts)))
    for k, note in sorted(notes):
        if note == "rust":
            extra.append(section("Rust standard library", rust_notice()))
        elif note:
            extra.append(section(k, note))
    if missing:
        sys.exit("chromium-credits: no licence found for:\n  " + "\n  ".join(sorted(missing)))
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(
        "Sefar Browser is built on Chromium. These are the licence notices of\n"
        "Chromium and of every library compiled into it, generated by\n"
        "scripts/chromium-credits.py.\n\n" + credits.rstrip() + "\n\n" + "".join(extra))
    print(f"chromium-credits: {OUTPUT} ({OUTPUT.stat().st_size} bytes, "
          f"{len(owners)} owner folders checked, {len(extra)} entries added)")


if __name__ == "__main__":
    main()
