# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Fetch pinned source directories needed by Chromium's V8 target."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import tarfile
import tempfile

work = Path("build/ports/chromium")
root = work / "full"
host = "https://chromium.googlesource.com"
rev = "898886e262c2e43ef3558ca73b7d988b67b82b51"
paths = ("fp16", "simdutf", "dragonbox", "fadec", "highway", "fast_float", "zlib",
         "googletest", "boringssl", "chromium-bidi", "jinja2", "markupsafe")
sources = {f"third_party/{d}": f"{host}/chromium/src/+archive/{rev}/third_party/{d}" for d in paths}
sources["testing/scripts"] = f"{host}/chromium/src/+archive/{rev}/testing/scripts"
for d, repo, sha in [
    ("fadec", "aengelke/fadec", "c9f78f532b9004de278489019ab2c6c28ae9746e"),
    ("dragonbox", "jk-jeon/dragonbox", "beeeef91cf6fef89a4d4ba5e95d47ca64ccb3a44"),
    ("fp16", "Maratyszcza/FP16", "782eea126dc5c755827be751a099eb01826175cf"),
    ("fast_float", "fastfloat/fast_float", "517e6b8e008341fc4ebf80cc709d8b51610a888e"),
    ("highway", "google/highway", "2607d3b5b0113992fe84d3848859eae13b3b52c1"),
    ("googletest", "google/googletest", "29c6d63146d587e062217a5dfbbbaaedfab04f9e"),
]:
    sources[f"third_party/{d}/src"] = f"{host}/external/github.com/{repo}/+archive/{sha}"
sources["third_party/boringssl/src"] = "https://boringssl.googlesource.com/boringssl/+archive/e9c7cc6aa4d3b755410958b2b9432b3e1e770956"
sources["third_party/icu"] = f"{host}/chromium/deps/icu/+archive/d3c612f4414600bd06a68db89944df130b5bc248"


def fetch(item):
    key, url = item
    cache = work / (("icu" if key == "third_party/icu" else key.replace("/", "-")) + ".tar.gz")
    if not cache.exists() or cache.stat().st_size == 0:
        with tempfile.NamedTemporaryFile(dir=work, delete=False) as tmp:
            path = Path(tmp.name)
            try:
                subprocess.run(["curl", "-fsSL", "--max-time", "1800", "--retry", "2",
                                url + ".tar.gz"], stdout=tmp, check=True)
                tmp.close()
                with tarfile.open(path, "r:gz") as downloaded:
                    if downloaded.next() is None:
                        raise ValueError("Empty archive for " + key)
                path.replace(cache)
            finally:
                path.unlink(missing_ok=True)
    dest = root / key
    with tarfile.open(cache, "r:gz") as src:
        for member in src:
            if not member.isfile():
                continue
            path = dest / member.name
            if not path.resolve().is_relative_to(dest.resolve()):
                raise ValueError(member.name)
            if not path.exists():
                src.extract(member, dest, filter="data")
    print(key, cache.stat().st_size, flush=True)


if __name__ == "__main__":
    import sys
    selected = sys.argv[1:] or sources
    with ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(fetch, [(d, sources[d]) for d in selected]))
