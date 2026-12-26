# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Install the DevTools DEPS version of esbuild for mac-arm64."""
from pathlib import Path
import hashlib
import subprocess
import tempfile
import zipfile

work = Path(__file__).resolve().parents[1] / "build/ports/chromium"
devtools = work / "full/third_party/devtools-frontend/src"
dest = devtools / "third_party/esbuild/esbuild"
instance = "faF4X_ujxOEXHoLYZqpZRoN8oCfc6QYhuK1EObbgNBkC"
digest = "7da1785ffba3c4e1171e82d866aa5946837ca027dce90621b8ad4439b6e03419"
if "version:3@0.28.2.chromium.2" not in (devtools / "DEPS").read_text():
    raise SystemExit("Recheck esbuild revision against DevTools DEPS")
archive = work / "esbuild.zip"
if not archive.exists():
    with tempfile.NamedTemporaryFile(dir=work, delete=False) as f:
        subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "120",
                        "https://chrome-infra-packages.appspot.com/dl/infra/3pp/tools/esbuild/mac-arm64/+/" + instance],
                       stdout=f, check=True)
    Path(f.name).rename(archive)
if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
    raise SystemExit("Unexpected esbuild archive hash")
with zipfile.ZipFile(archive) as z:
    data = z.read("esbuild")
dest.parent.mkdir(parents=True, exist_ok=True)
if dest.exists():
    if dest.read_bytes() != data:
        raise SystemExit("Conflicting local esbuild")
else:
    with dest.open("xb") as out:
        out.write(data)
    dest.chmod(0o755)
subprocess.run([dest, "--version"], check=True)
