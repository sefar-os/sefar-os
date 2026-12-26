# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Install Dawn's Go 1.26.6 toolchain from a pinned Mac ARM64 CIPD instance."""
from pathlib import Path
import hashlib
import subprocess
import tempfile
import zipfile

work = Path("build/ports/chromium")
dest = work / "full/third_party/dawn/tools/golang/mac-arm64"
instance = "GV753evfC30xSfiiI6ycB66mmNJupBAGnkcJo8F_mn4C"
digest = "195ef9ddebdf0b7d3149f8a223ac9c07aea698d26ea410069e4709a3c17f9a7e"
archive = work / "go-1.26.6.zip"
if not archive.exists():
    subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "300",
                    "-o", str(archive) + ".tmp",
                    "https://chrome-infra-packages.appspot.com/dl/infra/3pp/tools/go/mac-arm64/+/" + instance],
                   check=True)
    Path(str(archive) + ".tmp").rename(archive)
if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
    raise SystemExit("Unexpected Go package hash")
stamp = dest / ".sefar-sha256"
if not stamp.exists() or stamp.read_text() != digest:
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp, zipfile.ZipFile(archive) as z:
        root = Path(tmp) / "src"
        for entry in z.infolist():
            if entry.filename.startswith(".cipdpkg/"):
                continue
            path = Path(z.extract(entry, root))
            if entry.external_attr >> 16 & 0o111 and path.is_file():
                path.chmod(0o755)
        if not (root / "bin/go").is_file():
            raise SystemExit("Missing Go executable")
        (root / stamp.name).write_text(digest)
        root.rename(dest)
