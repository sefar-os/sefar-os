# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Install the pinned Mac ARM64 Node and resource build packages locally."""
from pathlib import Path
import hashlib
import subprocess
import tempfile
import tarfile

work = Path("build/ports/chromium")
third = work / "full/third_party"
bidi = "7da310bf46956828c164237a912a201d21f51220dfbe60df454188dbad75889c"
devtools = "c67f72622077f8d20a0d641e63f95772120577b846ace3e3d434db9f13188350"
for directory, obj, checksum in [
    ("node/mac_arm64", "8e0a27bc3825f47409c9c9ffc0111d3d0045f666",
     "17557934c1ff5ebd6cd8d49574937880238a4068c279c0f7e0d1e14278902db1"),
    ("node/node_modules", "be65e7555f115807359d2ed770255e6804b1805d",
     "2cfdc08481c58b13594b6c576d9079c93cf711b5167766725a2274e8be1aefaa"),
    ("chromium-bidi/node_modules", "chromium-bidi/" + bidi, bidi),
    ("devtools-frontend/src/node_modules", "devtools-frontend/" + devtools, devtools),
]:
    dest = third / directory
    stamp = dest / ".sefar-sha256"
    if stamp.is_file() and stamp.read_text() == checksum:
        continue
    archive = work / (checksum + ".tar.gz")
    if not archive.is_file():
        subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "900",
                        "-o", str(archive) + ".tmp",
                        "https://storage.googleapis.com/chromium-nodejs/" + obj], check=True)
        Path(str(archive) + ".tmp").rename(archive)
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != checksum:
            raise SystemExit("Checksum mismatch: " + obj)
    dest.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        stage = Path(tmp) / "payload"
        with tarfile.open(archive) as t:
            t.extractall(stage, filter="data")
        if (stage / dest.name).is_dir() and len(list(stage.iterdir())) == 1:
            stage = stage / dest.name
        (stage / stamp.name).write_text(checksum)
        stage.rename(dest)
    print(directory, flush=True)
