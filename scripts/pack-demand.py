#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Pack a boot tar plus individually compressed ELF members in one initrd."""
import argparse
import gzip
from pathlib import Path
import struct
import tarfile
import zlib

DEFAULT = ("sefar-browser", "editor", "images", "calculator", "sdkdemo", "p3test")

def pack(root, output, names, level=3):
    deferred = {root / "bin" / n for n in names}
    if len(deferred) != len(names):
        raise ValueError("duplicate application")
    for p in deferred:
        if not (p.parent == root / "bin" and p.is_file() and not p.is_symlink()
                and p.name.isascii() and 0 < len(p.name) <= 64
                and all(c.isalnum() or c in "-_" for c in p.name)):
            raise ValueError(p)
        with p.open("rb") as f:
            if f.read(4) != b"\x7fELF":
                raise ValueError(p)
    def owner(info):
        info.uid = info.gid = info.mtime = 0
        info.uname = info.gname = "root"
        return info
    with output.open("xb") as out:
        with gzip.GzipFile(filename="", fileobj=out, mode="wb", compresslevel=level, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w|", format=tarfile.USTAR_FORMAT) as archive:
                for p in sorted(root.rglob("*")):
                    if p not in deferred:
                        archive.add(p, arcname="./" + str(p.relative_to(root)), recursive=False, filter=owner)
        for p in sorted(deferred):
            data = p.read_bytes()
            if len(data) > 512 << 20:
                raise ValueError(p)
            # A group of contiguous SF members. Each header checks
            # its own position and the original length with the gzip CRC.
            unit = 128 * 1024
            chunked = p.name == "sefar-browser" and len(data) > unit
            step = unit if chunked else len(data)
            total = 0
            for start in range(0, len(data), step):
                piece = data[start:start + step]
                name = p.name
                if chunked:
                    name += f"__pg_{start // unit:08x}_{len(data):08x}"
                body = gzip.compress(piece, compresslevel=level, mtime=0)[10:]
                meta = struct.pack("<II", len(body), len(piece)) + name.encode("ascii")
                extra = b"SF" + struct.pack("<H", len(meta)) + meta
                hdr = struct.pack("<BBBBIBBH",31,139,8,6,0,0,255,len(extra)) + extra
                out.write(hdr + struct.pack("<H", zlib.crc32(hdr) & 65535))
                out.write(body)
                total += len(body)
            print(p.name, len(data), total, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage",type=Path)
    parser.add_argument("output",type=Path)
    parser.add_argument("programs",nargs="*", help="files in bin/ (default: those of the usual list that are there)")
    parser.add_argument("--level",type=int,default=3)
    args = parser.parse_args()
    names = args.programs or [n for n in DEFAULT if (args.stage / "bin" / n).is_file()]
    pack(args.stage, args.output, names, args.level)
