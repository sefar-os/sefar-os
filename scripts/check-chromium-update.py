#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Is Sefar Browser behind Chromium's stable version? Downloads no source.

Usage: check-chromium-update.py [FILE]

Asks Google's public release list (chromiumdash.appspot.com) for the newest
stable version for Linux, and compares it with the one the port is pinned to
(ports/chromium/README.md). FILE: that list, already saved. Ends with 0 when
the port is current, 1 when it is behind, 2 when that cannot be told.
See docs/browser-updates.md.
"""
import json, pathlib, re, sys, time, urllib.request

LIST = "https://chromiumdash.appspot.com/fetch_releases?channel=Stable&platform=Linux&num=20"


def main():
    readme = pathlib.Path(__file__).resolve().parent.parent / "ports/chromium/README.md"
    ours = re.search(r"`(\d+\.\d+\.\d+\.\d+)`", readme.read_text())[1]
    try:
        text = open(sys.argv[1]).read() if len(sys.argv) > 1 else urllib.request.urlopen(LIST, timeout=30).read()
        releases = [(tuple(map(int, r["version"].split("."))), r["time"] / 1000) for r in json.loads(text)]
        newest, when = max(releases)
    except (OSError, ValueError, KeyError, TypeError) as e:
        print("cannot read the release list:", e)
        return 2
    mine = tuple(map(int, ours.split(".")))
    name = ".".join(map(str, newest))
    if newest <= mine:
        print(f"current: {ours} (newest stable: {name})")
        return 0
    later = [t for v, t in releases if v > mine]
    days = (time.time() - min(later)) / 86400
    print(f"behind: {ours}, newest stable {name}; {len(later)} newer releases, the first {days:.0f} days ago")
    if newest[0] > mine[0]:
        print(f"{newest[0] - mine[0]} major version(s) behind: security fixes no longer reach {mine[0]}")
    print("what they fix: https://chromereleases.googleblog.com")
    return 1


sys.exit(main())
