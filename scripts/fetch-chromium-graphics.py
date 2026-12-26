# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Fetch the graphics and tracing revisions pinned by Chromium DEPS."""
from pathlib import Path
import runpy

deps = runpy.run_path(str(Path(__file__).with_name("fetch-v8-deps.py")))
host = deps["host"]
for name, url in [
    ("angle", f"{host}/angle/angle/+archive/13067911ee6f424c65b31ee781791a28c3916569"),
    ("skia", "https://skia.googlesource.com/skia/+archive/bfb86041879c5552e8a138f7d703bde059e2f3a3"),
    ("perfetto", f"{host}/external/github.com/google/perfetto/+archive/5b3620e311d337dcffa642f994ae2fafe233372a"),
]:
    deps["fetch"](("third_party/" + name, url))
