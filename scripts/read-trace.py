#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Print a browser trace as text (docs/webgl-card-plan.md, step D-0c).

Usage: read-trace.py FILE [FROM TO]     seconds after its first event

Without a span: the threads, and how often and how long each event was.
With one: every event in it, in order, by thread. FILE is what Chromium's
--trace-startup-file writes (Perfetto's format, protos/perfetto/trace in its
source; only the few fields needed here are read).
"""
import collections, struct, sys


def fields(b):
    """(number, value) of each field of a protobuf message."""
    i, n = 0, len(b)

    def varint():
        nonlocal i
        v = shift = 0
        while True:
            c = b[i]
            i += 1
            v |= (c & 127) << shift
            shift += 7
            if c < 128:
                return v
    while i < n:
        key = varint()
        kind = key & 7
        if kind == 0:
            yield key >> 3, varint()
        elif kind == 1:
            yield key >> 3, struct.unpack_from("<Q", b, i)[0]
            i += 8
        elif kind == 5:
            yield key >> 3, struct.unpack_from("<I", b, i)[0]
            i += 4
        elif kind == 2:
            size = varint()
            yield key >> 3, b[i:i + size]
            i += size
        else:
            raise ValueError(f"wire type {kind}")


class Writer:
    """What one sequence of packets has said so far."""
    def __init__(self):
        self.names, self.notes, self.clocks = {}, {}, {}
        self.clock = self.track = None


def note(w, b):
    name, value = "?", ""
    for k, v in fields(b):
        if k == 1:
            name = w.notes.get(v, "?")
        elif k == 10:
            name = v.decode("utf-8", "replace")
        elif k in (2, 3, 4, 7):
            value = v
        elif k == 5:
            value = round(struct.unpack("<d", struct.pack("<Q", v))[0], 3)
        elif k in (6, 9):
            value = v.decode("utf-8", "replace")[:60]
    return f"{name}={value}"


def read(path):
    """[(microseconds, kind, track, name, notes)] and the tracks' names."""
    writers, tracks, events = collections.defaultdict(Writer), {}, []
    for k, packet in fields(open(path, "rb").read()):
        if k != 1:
            continue
        p = collections.defaultdict(list)
        for k, v in fields(packet):
            p[k].append(v)
        w = writers[p[10][0] if p[10] else 0]
        if p[13] and p[13][0] & 1:  # the writer starts afresh
            w.names, w.notes = {}, {}
        for d in p[59]:
            for k, v in fields(d):
                if k == 58:
                    w.clock = v
                elif k == 11:
                    w.track = next((x for n, x in fields(v) if n == 11), w.track)
        for d in p[12]:
            for k, v in fields(d):
                if k in (2, 3):
                    e = dict(fields(v))
                    (w.names if k == 2 else w.notes)[e.get(1)] = e.get(2, b"").decode("utf-8", "replace")
        for d in p[6]:
            for k, v in fields(d):
                if k == 1:
                    c = dict(fields(v))
                    w.clocks[c.get(1)] = [c.get(2, 0) * c.get(4, 1), c.get(4, 1), c.get(3, 0)]
        for d in p[60]:
            uuid = name = None
            for k, v in fields(d):
                if k == 1:
                    uuid = v
                elif k in (2, 10):
                    name = v.decode("utf-8", "replace")
                elif k == 4:
                    t = dict(fields(v))
                    name = f"{t.get(5, b'').decode('utf-8', 'replace') or name} (process {t.get(1)})"
            if name:
                tracks[uuid] = name
        at = None
        if p[8]:
            clock = w.clocks.get(p[58][0] if p[58] else w.clock)
            if clock and clock[2]:
                clock[0] += p[8][0] * clock[1]
                at = clock[0]
            else:
                at = p[8][0] * (clock[1] if clock else 1)
        for d in p[11]:
            kind, name, track, notes = 0, "", w.track, []
            for k, v in fields(d):
                if k == 9:
                    kind = v
                elif k == 10:
                    name = w.names.get(v, f"#{v}")
                elif k == 23:
                    name = v.decode("utf-8", "replace")
                elif k == 11:
                    track = v
                elif k == 4:
                    notes.append(note(w, v))
            if at is not None and kind in (1, 2, 3):
                events.append((at / 1000, kind, track, name, " ".join(notes)))
    events.sort(key=lambda e: e[0])
    return events, tracks


def main():
    events, tracks = read(sys.argv[1])
    first = events[0][0]
    say = lambda t: tracks.get(t, f"track {t}")
    if len(sys.argv) > 3:
        lo, hi = (float(x) * 1e6 + first for x in sys.argv[2:4])
    else:
        lo, hi = first, events[-1][0]
        print(f"{len(events)} events in {(hi - lo) / 1e6:.1f} s")
    open_, spans, rows = collections.defaultdict(list), collections.defaultdict(list), []
    for at, kind, track, name, notes in events:
        if kind == 1:
            open_[track].append((at, name, notes, len(open_[track])))
        elif kind == 2 and open_[track]:
            begin, name, more, deep = open_[track].pop()
            spans[say(track), name].append(at - begin)
            rows.append((begin, at - begin, track, deep, name, f"{more} {notes}"))
        elif kind == 3:
            spans[say(track), name + " (moment)"].append(0)
            rows.append((at, 0, track, len(open_[track]), name, notes))
    if len(sys.argv) > 3:
        for at, long, track, deep, name, notes in sorted(rows, key=lambda r: r[0]):
            if lo <= at <= hi:
                print(f"{(at - lo) / 1000:9.3f} {long / 1000:8.3f}  {say(track)[:34]:34} {'  ' * deep}{name} {notes[:150]}")
        return
    for (track, name), all_ in sorted(spans.items(), key=lambda s: (s[0][0], -sum(s[1]))):
        print(f"{track[:40]:40} {name[:60]:60} {len(all_):6} x {sum(all_) / len(all_) / 1000:8.3f} ms")


if __name__ == "__main__":
    main()
