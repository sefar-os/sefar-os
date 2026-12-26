#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Check that what the build made does not name this computer's home folder.

Usage: check-no-home.py PATH...

PATH is a file or a folder (every file in it is read). A tar archive (.tar,
or .pkgs: the Debian packages build-iso.sh adds with REPO) is read member
by member, so the report names the file inside it, and the
owner names in its headers must be root: they would otherwise hold the
account name, which no path search finds (build-initrd.sh writes root).

Rust writes source paths into programs (panic messages, debug information),
and the Makefile writes this computer's folders there as ~ and sefar-os
(--remap-path-prefix). This check tells when something brings a path back.
The ISO carries the initrd compressed, so check build/initrd.tar as well
as the ISO. docs/home-path-plan.md.
"""
import os
import sys
import tarfile

CHUNK = 1 << 20


def die(msg):
    print(f"check-no-home: {msg}", file=sys.stderr)
    sys.exit(2)


def hits(f, needle):
    """How many times `needle` occurs in the stream `f`, and where first."""
    count, first, tail, pos = 0, None, b"", 0
    while True:
        block = f.read(CHUNK)
        if not block:
            return count, first
        data = tail + block
        i = data.find(needle)
        while i != -1:
            count += 1
            if first is None:
                first = pos - len(tail) + i
            i = data.find(needle, i + 1)
        pos += len(block)
        # Shorter than the needle, so no match is counted twice.
        tail = data[-(len(needle) - 1):] if len(needle) > 1 else b""


def times(n, at):
    return f"{n} time{'s' if n != 1 else ''} (first at byte {at})"


def check_tar(path, needle, found, stats):
    with tarfile.open(path) as t:
        owners = []
        for m in t:
            stats["members"] += 1
            if m.uname not in ("root", "") or m.gname not in ("root", ""):
                owners.append(m.name)
            if needle in os.fsencode(m.name) or needle in os.fsencode(m.linkname):
                found.append(f"{path}: {m.name}: the home folder in its name or link")
            if m.isfile():
                n, at = hits(t.extractfile(m), needle)
                if n:
                    found.append(f"{path}: {m.name}: {times(n, at)}")
        if owners:
            found.append(
                f"{path}: {len(owners)} members name an owner other than root "
                f"(first: {owners[0]})"
            )


def check_file(path, needle, found, stats):
    stats["files"] += 1
    if path.endswith((".tar", ".pkgs")):
        check_tar(path, needle, found, stats)
        return
    with open(path, "rb") as f:
        n, at = hits(f, needle)
    if n:
        found.append(f"{path}: {times(n, at)}")


def main():
    if len(sys.argv) < 2:
        die("usage: check-no-home.py PATH...")
    home = os.environ.get("HOME", "").rstrip("/")
    # An empty HOME or "/" would match everything: nothing to check against.
    if len(home) < 2:
        die(f"HOME is {os.environ.get('HOME', '')!r}: too short to search for")
    needle = os.fsencode(home)
    found, stats = [], {"files": 0, "members": 0}
    for top in sys.argv[1:]:
        if os.path.isdir(top):
            for d, _, names in os.walk(top):
                for name in sorted(names):
                    p = os.path.join(d, name)
                    if not os.path.islink(p):
                        check_file(p, needle, found, stats)
        elif os.path.isfile(top):
            check_file(top, needle, found, stats)
        else:
            die(f"{top}: no such file or folder")
    if found:
        print("check-no-home: this computer's home folder is in what the build made:")
        for line in found:
            print("  " + line.replace(home, "~"))
        print("(the Makefile's REMAP rules, docs/home-path-plan.md)")
        sys.exit(1)
    print(
        f"check-no-home: ok, {stats['files']} files and {stats['members']} "
        f"archive members hold no home folder"
    )


if __name__ == "__main__":
    main()
