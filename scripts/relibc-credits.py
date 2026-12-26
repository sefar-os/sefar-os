#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Write ports/relibc/CREDITS.txt: the Rust packages compiled into Sefar's C
library, and their notices, which go into every image that carries the C
library (scripts/build-initrd.sh).

  relibc-credits.py          after scripts/build-relibc.sh, without a network

Which packages: the libraries cargo left in build/relibc-target for Sefar's
target, so what only runs while building is not in it. Their licences and
notices: cargo's own copies of the packages. It stops when one has none.
"""
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RELIBC = os.path.join(ROOT, "build/ports/relibc")
BUILT = os.path.join(ROOT, "build/relibc-target/x86_64-unknown-sefar")
OUT = os.path.join(ROOT, "ports/relibc/CREDITS.txt")
NOTICE = re.compile(r"^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)", re.I)
# In the notices of the C library itself, or of the Rust toolchain.
OWN = {"core", "alloc", "compiler_builtins", "relibc", "crti", "crtn", "crt0", "generic_rt", "ld_so",
       "dlmalloc", "sc"}


def main():
    built = {re.sub(r"-[0-9a-f]+\.rlib$", "", f)[3:]
             for _, _, files in os.walk(BUILT) for f in files if f.endswith(".rlib")}
    if not built:
        sys.exit(f"relibc-credits: nothing built in {BUILT}; run scripts/build-relibc.sh")
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--offline", "--format-version", "1"],
        cwd=RELIBC, check=True, capture_output=True, text=True).stdout)
    by_lib = {}
    for p in meta["packages"]:
        for t in p["targets"]:
            if "lib" in t["kind"] or "rlib" in t["kind"]:
                by_lib.setdefault(t["name"].replace("-", "_"), []).append(p)
    unknown = sorted(built - OWN - set(by_lib))
    if unknown:
        sys.exit("relibc-credits: packages cargo does not name: " + ", ".join(unknown))
    rows, texts, bare = [], {}, []
    for lib in sorted(built - OWN):
        for p in sorted(by_lib[lib], key=lambda p: p["version"]):
            folder = os.path.dirname(p["manifest_path"])
            found = []
            while not found and folder.startswith(os.path.expanduser("~/.cargo/")):
                found = sorted(f for f in os.listdir(folder)
                               if NOTICE.match(f) and os.path.isfile(os.path.join(folder, f)))
                where, folder = folder, os.path.dirname(folder)
            licence = p["license"] or "see its notice"
            rows.append((p["name"], p["version"], licence, p["repository"] or ""))
            if not found:
                bare.append(f'{p["name"]} {p["version"]} ({licence}), by {", ".join(p["authors"]) or "?"}')
            for f in found:
                text = open(os.path.join(where, f), encoding="utf-8", errors="replace").read().strip()
                texts.setdefault(text, []).append(f'{p["name"]} {p["version"]}: {f}')
    if bare:
        print("no notice file in the package:\n  " + "\n  ".join(bare), file=sys.stderr)
    with open(OUT, "w", encoding="utf-8") as f:
        f.write("Rust packages compiled into the C library of Sefar OS (relibc), and their\n"
                "notices. Written by scripts/relibc-credits.py; do not edit.\n\n")
        for name, version, licence, home in rows:
            f.write(f"{name} {version} | {licence} | {home}\n")
        for b in bare:
            f.write(f"\nNo notice file comes with {b}.\n")
        for text, names in texts.items():
            f.write("\n" + "=" * 72 + "\n" + "\n".join(names) + "\n" + "-" * 72 + "\n" + text + "\n")
    print(f"{len(rows)} packages, {len(texts)} notices, {len(bare)} without a notice file")


if __name__ == "__main__":
    main()
