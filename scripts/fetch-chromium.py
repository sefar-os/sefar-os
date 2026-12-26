"""Assemble the GN component tree from pinned Chromium and DEPS inputs."""
import base64
import hashlib
import os
from pathlib import Path, PurePosixPath
import subprocess
import tarfile
import tempfile

PORT = Path("ports/chromium")
CACHE = Path("build/ports/chromium")
REV = "898886e262c2e43ef3558ca73b7d988b67b82b51"
CHROMIUM = f"chromium/src/+archive/{REV}"
LLVM = "external/github.com/llvm/llvm-project/libc/+archive/3b735942436ec76a9f65135938dfe839e53b833c"
ARCHIVES = {
    "base": ("base", f"{CHROMIUM}/base"),
    "config": ("build", f"{CHROMIUM}/build"),
    "mojo": ("mojo", f"{CHROMIUM}/mojo"),
    "url": ("url", f"{CHROMIUM}/url"),
    "third_party-abseil-cpp": ("third_party/abseil-cpp", f"{CHROMIUM}/third_party/abseil-cpp"),
    "v8": ("v8", "v8/v8/+archive/f5349d9e6131bae953ae813abecd43949782069b"),
    **{f"llvm-{d}": (f"third_party/llvm-libc/src/{d}", f"{LLVM}/{d}")
       for d in ("hdr", "include", "shared", "src")},
}
FILES = {
    "LICENSE": f"chromium/src/+/{REV}/LICENSE",
    "chrome/VERSION": f"chromium/src/+/{REV}/chrome/VERSION",
    "third_party/perfetto/include/perfetto/tracing/traced_value_forward.h":
        "external/github.com/google/perfetto/+/5b3620e311d337dcffa642f994ae2fafe233372a/include/perfetto/tracing/traced_value_forward.h",
    "third_party/googletest/src/googletest/include/gtest/gtest_prod.h":
        "external/github.com/google/googletest/+/29c6d63146d587e062217a5dfbbbaaedfab04f9e/googletest/include/gtest/gtest_prod.h",
}


def download(url, dest, encoded=False):
    if dest.is_file():
        return
    if os.environ.get("SEFAR_OFFLINE") == "1":
        raise SystemExit(f"Offline build needs cached file {dest}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=dest.parent, delete=False) as tmp:
        path = Path(tmp.name)
        try:
            subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "300",
                            f"https://chromium.googlesource.com/{url}"],
                           stdout=tmp, check=True)
            tmp.close()
            if encoded:
                path.write_bytes(base64.b64decode(path.read_bytes(), validate=True))
            path.replace(dest)
        finally:
            path.unlink(missing_ok=True)


def members(archive, root):
    # Gitiles gives tar entries the time of download. Hash the sorted names
    # and contents instead. Do not extract links, modes or special files.
    for entry in archive:
        name = PurePosixPath(entry.name)
        if not entry.isfile() or name.is_absolute() or ".." in name.parts:
            continue
        if root == "mojo" and not str(name).startswith("public/c/system/"):
            continue
        if root == "v8" and not str(name).startswith(("include/", "src/base/", "src/libplatform/", "src/tracing/", "testing/gtest/", "LICENSE", "BUILD.gn")):
            continue
        if root == "build" and str(name) not in (
            "build_config.h", "buildflag.h", "config/BUILDCONFIG.gn",
            "config/rust.gni", "rust/known-target-triples.txt"):
            continue
        if not (name.suffix in (".h", ".cc", ".inc", ".gn", ".gni", ".txt", ".def", ".inl")
                or name.name.startswith("LICENSE")):
            continue
        yield str(name), archive.extractfile(entry).read()


def unpack(src, root, out):
    digests = {}
    with tarfile.open(src, "r:gz") as archive:
        for name, data in members(archive, root):
            digest = hashlib.sha256(data).hexdigest()
            digests[name] = digest
            dest = out / root / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
    listing = "".join(f"{digests[k]}  {k}\n" for k in sorted(digests))
    return hashlib.sha256(listing.encode()).hexdigest()


def prepare(out):
    expected = {name: digest for digest, name in
                (line.split() for line in (PORT / "sources.sha256").read_text().splitlines())}
    for key, (root, url) in ARCHIVES.items():
        src = CACHE / f"{key}.tar.gz"
        download(url + ".tar.gz", src)
        if unpack(src, root, out) != expected[key]:
            raise SystemExit(f"Chromium archive content mismatch: {src}")
    for name, url in FILES.items():
        src = CACHE / "src" / name
        download(url + "?format=TEXT", src, encoded=True)
        data = src.read_bytes()
        if hashlib.sha256(data).hexdigest() != expected[name]:
            raise SystemExit(f"Chromium file content mismatch: {src}")
        dest = out / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)


if __name__ == "__main__":
    import sys
    prepare(Path(sys.argv[1]))
