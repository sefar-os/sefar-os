# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Name return addresses with an lld link map (-Map).

usage: python3 -I symbolize.py MAP PC [PC ...]

Each PC is looked up as PC-1 (a return address points after its call).
Prints the input section (object file) and the symbol(s) at the largest
address not above it; with --icf=all several names can share one body.
"""
import bisect
import re
import sys

LINE = re.compile(r"\s*([0-9a-f]+)\s+[0-9a-f]+\s+([0-9a-f]+)\s+\d+ ( *)(.*)")


def main():
    path, raw = sys.argv[1], sys.argv[2:]
    pcs = [int(p, 16) for p in raw]
    keys = sorted(set(p - 1 for p in pcs))
    section = {}  # key -> (start, object file:(section))
    best = {}  # key -> (address, [names])
    hits = []  # keys inside the current input section
    with open(path, errors="replace") as f:
        for line in f:
            m = LINE.match(line)
            if not m:
                continue
            addr, size, indent, name = (
                int(m.group(1), 16), int(m.group(2), 16), len(m.group(3)), m.group(4).rstrip("\n"))
            if indent == 8:
                hits = []
                if size:
                    i = bisect.bisect_left(keys, addr)
                    while i < len(keys) and keys[i] < addr + size:
                        hits.append(keys[i])
                        section[keys[i]] = (addr, name)
                        i += 1
            elif indent == 16 and hits:
                for k in hits:
                    if addr <= k:
                        old = best.get(k)
                        if old is None or addr > old[0]:
                            best[k] = (addr, [name])
                        elif addr == old[0] and len(old[1]) < 3:
                            old[1].append(name)
            elif indent == 0:
                hits = []
    for p in pcs:
        k = p - 1
        sec = section.get(k)
        sym = best.get(k)
        where = sec[1] if sec else "?"
        if sym:
            names = " | ".join(n[:150] for n in sym[1])
            print(f"{p:#x}  {names} +{k - sym[0]:#x}\n            in {where[:160]}")
        else:
            print(f"{p:#x}  ? (section {where[:160]})")


if __name__ == "__main__":
    main()
