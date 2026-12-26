# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Fetch the Mac arm64 host tools pinned by Chromium 160.0.8195.20."""
import hashlib
import sys
from pathlib import Path
import subprocess
import tarfile
import tempfile

cache = Path("build/ports/chromium")
packages = {
    "llvm-build/Release+Asserts": (
        "clang-llvmorg-24-init-22876-g87a9299d-2.tar.xz",
        "ee6995217a7e419e9394b4f362745f511fa3601a6d6bd3eec33ec71963ef700a"),
    "llvm-libclang": (
        "rust-libclang-b8794ab3b96cbe1cd0698ecec35b7ffcedc9e995-1-llvmorg-24-init-22876-g87a9299d.tar.xz",
        "0e7fea322c67ca65053368973600ebd7fae547bcb18c3c9a016894ae05291882"),
}
if sys.argv[1:] == ["--with-rust"]:
    packages["rust-toolchain"] = (
        "rust-toolchain-b8794ab3b96cbe1cd0698ecec35b7ffcedc9e995-1-llvmorg-24-init-22876-g87a9299d.tar.xz",
        "b340f12c20a84f00d5eeadce3b0a7a392683e76936d8ba19dda3da0bc2f8c60b")
elif sys.argv[1:]:
    raise SystemExit("usage: fetch-chromium-clang.py [--with-rust]")
for folder, (name, digest) in packages.items():
    path = cache / name
    dest = cache / "full/third_party" / folder
    if not path.exists():
        url = "https://storage.googleapis.com/chromium-browser-clang/Mac_arm64/" + name
        subprocess.run(["curl", "-fsSL", "--retry", "2", "--max-time", "1800",
                        "-o", str(path) + ".tmp", url], check=True)
        Path(str(path) + ".tmp").rename(path)
    with path.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != digest:
        raise SystemExit("SHA256 mismatch for " + name)
    if (dest / ".sefar-sha256").is_file() and (dest / ".sefar-sha256").read_text() == digest:
        continue
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        stage = Path(tmp) / "stage"
        stage.mkdir()
        with tarfile.open(path) as archive:
            archive.extractall(stage, filter="data")
        (stage / ".sefar-sha256").write_text(digest)
        stage.rename(dest)
    print(dest, flush=True)
