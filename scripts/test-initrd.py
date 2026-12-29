#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Exercise the native gzip decoder on deterministic streams and truncated inputs."""
import gzip
from pathlib import Path
import random
import subprocess
import tempfile

RUST = """
extern crate alloc;
mod inflate;

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).unwrap();
        let mut decoded = Vec::new();
        inflate::member(&data, &mut |s| {decoded.extend_from_slice(s); Ok(())}).unwrap();
        assert_eq!(decoded, std::fs::read(format!("{path}.data")).unwrap());
        for end in [0, 1, 8, data.len()-1, data.len()/2] {
            assert!(inflate::member(&data[..end], &mut |_| Ok(())).is_err());
        }
        for offset in [8, 4] {
            let mut damaged = data.clone();
            damaged[data.len()-offset] ^= 1;
            assert!(inflate::member(&damaged, &mut |_| Ok(())).is_err());
        }
    }
}
"""

with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    src = Path(__file__).resolve().parents[1] / "kernel/src/fs/inflate.rs"
    (root / "inflate.rs").write_bytes(src.read_bytes())
    (root / "check.rs").write_text(RUST)
    exe = root / "check"
    subprocess.run(["rustc", "--edition=2024", "-O", root / "check.rs", "-o", exe], check=True)
    rng = random.Random(66)
    inputs = [b"", b"x"*700000, b"abcde"*200000, rng.randbytes(170001),
              rng.randbytes(32767)*14, (b"ab"*2281 + rng.randbytes(200))*140]
    paths = []
    for i, data in enumerate(inputs):
        for level in (0, 1, 6, 9):
            path = root / f"{i}-{level}.gz"
            path.write_bytes(gzip.compress(data, compresslevel=level, mtime=0))
            path.with_suffix(".gz.data").write_bytes(data)
            paths.append(path)
    subprocess.run([exe, *paths], check=True)
    print("PASS: 24 streams, 120 truncations and 48 invalid trailers")
