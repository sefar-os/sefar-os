#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Build `sefar-ai` (ports/llama/sefar-ai.cpp) on llama.cpp 1.2.0 (MIT) for
Sefar OS, for the processor only: build/llama/sefar-ai-avx, for processors
since 2012, and build/llama/sefar-ai-avx2, for those since 2013. `--host`
builds build/llama/sefar-ai-host for this machine, to compare answers with.

The source is build/ports/llama/v1.2.0.tar.gz
from https://github.com/ggml-org/llama.cpp ; it is never
downloaded here. The SHA-256 below is of the copy taken on 2026-12-27."""
import concurrent.futures, hashlib, os, pathlib, subprocess, sys, tarfile

SHA256 = "37b7738ab4410424bc0534720c39b9cfd0157f2ee99f971b2428f512c386f895"
ROOT = pathlib.Path(__file__).resolve().parent.parent
os.chdir(ROOT)  # paths below are relative: the full one may hold a space
PORT = pathlib.Path("build/ports/llama")
SRC, OUT = PORT / "src", pathlib.Path("build/llama")
SYS = pathlib.Path("build/sefar-sysroot")
LLVM = pathlib.Path(os.environ.get("LLVM", "/opt/homebrew/opt/llvm/bin"))
HOST = "--host" in sys.argv
KINDS = {"host": []} if HOST else {
    "avx": ["-msse4.2", "-mpopcnt", "-mavx", "-mf16c"],
    "avx2": ["-msse4.2", "-mpopcnt", "-mavx", "-mf16c", "-mavx2", "-mfma", "-mbmi", "-mbmi2"],
}

def run(cmd):
    r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True)
    if r.returncode:
        sys.exit(f"build-llama: {cmd[-1]}\n{r.stderr[:6000]}")

def sources():
    g, c = SRC / "ggml/src", SRC / "ggml/src/ggml-cpu"
    arch = "arm" if HOST else "x86"
    base = [g / n for n in ("ggml.c", "ggml.cpp", "ggml-alloc.c", "ggml-backend.cpp",
            "ggml-backend-meta.cpp", "ggml-opt.cpp", "ggml-threading.cpp", "ggml-quants.c",
            "gguf.cpp", "ggml-backend-dl.cpp", "ggml-backend-reg.cpp")]
    cpu = [*c.glob("*.c"), *c.glob("*.cpp"), *(c / "amx").glob("*.cpp"), *(c / "tiled").glob("*.cpp"),
           c / "llamafile/sgemm.cpp",
           c / f"arch/{arch}/quants.c", c / f"arch/{arch}/repack.cpp"]
    llama = [*(SRC / "src").glob("*.cpp"), *(SRC / "src/models").glob("*.cpp")]
    # The parts that do the arithmetic are built once for each kind of processor.
    return [(s, "") for s in base + llama + [pathlib.Path("ports/llama/sefar-ai.cpp")]] + \
           [(s, k) for s in cpu for k in KINDS]

def main():
    tar = PORT / "v1.2.0.tar.gz"
    if hashlib.sha256(tar.read_bytes()).hexdigest() != SHA256:
        sys.exit(f"build-llama: {tar}: wrong SHA-256")
    if not (SRC / "LICENSE").exists():
        with tarfile.open(tar) as t:
            for m in t.getmembers():
                m.name = m.name.partition("/")[2]
                if m.name:
                    t.extract(m, SRC, filter="data")
    obj = OUT / ("obj-host" if HOST else "obj")
    gen = OUT / "gen"
    obj.mkdir(parents=True, exist_ok=True)
    gen.mkdir(exist_ok=True)
    for name, text in {
        "ggml-version.h": '#pragma once\n#define GGML_VERSION "1.3.0"\n#define GGML_COMMIT "v1.2.0"\n'
        "#define GGML_VERSION_MAJOR (1)\n#define GGML_VERSION_MINOR (3)\n#define GGML_VERSION_PATCH (0)\n",
        "llama-version.h": '#pragma once\n#define LLAMA_VERSION "1.2.0"\n#define LLAMA_COMMIT "v1.2.0"\n',
    }.items():
        if not (gen / name).exists():
            (gen / name).write_text(text)
    flags = ["-O3", "-DNDEBUG", "-w", "-ffunction-sections", "-fdata-sections", "-DGGML_USE_CPU",
             "-DGGML_SCHED_MAX_COPIES=4", "-DGGML_USE_CPU_REPACK", "-DGGML_USE_LLAMAFILE", "-D_XOPEN_SOURCE=600", "-D_GNU_SOURCE"]
    for d in (gen, SRC / "include", SRC / "src", SRC / "ggml/include", SRC / "ggml/src", SRC / "ggml/src/ggml-cpu"):
        flags += ["-I", d]
    if HOST:
        sdk = subprocess.check_output(["xcrun", "--show-sdk-path"], text=True).strip()
        both, cxx = ["-isysroot", sdk, "-D_DARWIN_C_SOURCE", "-mcpu=native"], []
    else:
        res = subprocess.check_output([LLVM / "clang", "-print-resource-dir"], text=True).strip()
        both = ["-target", "x86_64-unknown-sefar", "-D__sefar__", "-nostdinc", "-fno-stack-protector"]
        cxx = ["-nostdinc++", "-isystem", SYS / "include/c++/v1"]
        both_after = ["-isystem", SYS / "include", "-isystem", f"{res}/include"]
    def one(job):
        src, kind = job
        o = obj / (str(src).replace("/", "_") + (f".{kind}" if kind else "") + ".o")
        if o.exists() and o.stat().st_mtime > src.stat().st_mtime:
            return o, kind
        plus = src.suffix == ".cpp"
        cmd = [LLVM / ("clang++" if plus else "clang"), *both, *(cxx if plus else [])]
        if not HOST:
            cmd += both_after
        cmd += ["-std=c++17" if plus else "-std=c11", *flags, *KINDS.get(kind, []), "-o", o, "-c", src]
        run(cmd)
        return o, kind
    with concurrent.futures.ThreadPoolExecutor(int(os.environ.get("JOBS", 6))) as pool:
        done = list(pool.map(one, sources()))
    lib = SYS / "lib"
    for kind in KINDS:
        objs = [o for o, k in done if k in ("", kind)]
        out = OUT / f"sefar-ai-{kind}"
        if HOST:
            run([LLVM / "clang++", *both, *objs, "-o", out])
        else:
            run(["zig", "ld.lld", "-static", "-no-pie", "--gc-sections", "--eh-frame-hdr", "-s",
                 "-L", lib, "-o", out,
                 lib / "crt0.o", lib / "crti.o", *objs, lib / "libc++.a", lib / "libc.a", lib / "libm.a", lib / "crtn.o"])
        print(out, out.stat().st_size)

main()
