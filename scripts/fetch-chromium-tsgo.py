# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Install Chromium's TypeScript 7.0.2 tools from a pinned Mac ARM64 CIPD instance."""
from pathlib import Path
import hashlib
import subprocess
import tempfile
import zipfile

work = Path("build/ports/chromium")
dest = work / "full/third_party/typescript/mac-arm64/src"
instance = "63sEajfB6_MIU0PehstKopK1_P_yfUm21-o-zedkrz0C"
digest = "eb7b046a37c1ebf3085343de86cb4aa292b5fcfff27d49b6d7ea3ecde764af3d"
archive = work / "tsgo-7.0.2.zip"
if not archive.exists():
    subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "300",
                    "-o", str(archive) + ".tmp",
                    "https://chrome-infra-packages.appspot.com/dl/chromium/third_party/typescript/mac-arm64/+/" + instance],
                   check=True)
    Path(str(archive) + ".tmp").rename(archive)
if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
    raise SystemExit("Unexpected TypeScript package hash")
stamp = dest / ".sefar-sha256"
if not stamp.exists() or stamp.read_text() != digest:
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp, zipfile.ZipFile(archive) as z:
        root = Path(tmp) / "src"
        for name in z.namelist():
            if name.startswith("lib/") or name == "package.json":
                z.extract(name, root)
        (root / "lib/tsc").chmod(0o755)
        (root / stamp.name).write_text(digest)
        root.rename(dest)
