# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Get the LLVM source revisions required by Chromium's Crubit bindings."""
from pathlib import Path
import runpy

deps = runpy.run_path(str(Path(__file__).with_name("fetch-v8-deps.py")))
host = deps['host']
for directory, repo, sha in [
    ("libc++", "libcxx", "be22c1a02b6dc6c2e5a3f1dcd0fa9518e756441d"),
    ("libc++abi", "libcxxabi", "53d9d9a264e0f2526e6dd8f2eba3a0d6cb2c3d2f"),
    ("libunwind", "libunwind", "9e44ea2ff4f53a60c2a3d2b6f511d7bab9ab12f0"),
    ("llvm-libc", "libc", "3b735942436ec76a9f65135938dfe839e53b833c"),
]:
    key = "third_party/" + directory
    deps["fetch"]((key, f"{host}/chromium/src/+archive/{deps['rev']}/{key}"))
    deps["fetch"]((key + "/src", f"{host}/external/github.com/llvm/llvm-project/{repo}/+archive/{sha}"))
