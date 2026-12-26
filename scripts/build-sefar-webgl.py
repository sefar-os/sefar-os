#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Build a separate static Sefar Vulkan test and optional WebGL preview.

Requires a prepared Chromium tree with a built out/headless/sefar-browser.
The default browser and its GN arguments stay untouched. Set NINJA and
GN to override the tools. Run from the repository root. CHROMIUM_SRC,
SEFAR_SYSROOT and SEFAR_WEBGL_DEST choose another tree, sysroot and output
folder (scripts/build-browser.sh).
"""
import argparse
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--page-raster", action="store_true", help="include the opt-in Sefar GPU Skia fills")
parser.add_argument("--vulkan-only", action="store_true")
parser.add_argument("-j", type=int, default=3)
args = parser.parse_args()
root = Path.cwd()
src = Path(os.getenv("CHROMIUM_SRC", root / "build/ports/chromium/full"))
base = src / "out/headless"
dest = Path(os.getenv("SEFAR_WEBGL_DEST", root / "build/sefar-webgl"))
dest.mkdir(parents=True, exist_ok=True)
llvm = src / "third_party/llvm-build/Release+Asserts/bin"
toolchain = src / "toolchain.sh"
ninja = os.getenv("NINJA") or shutil.which("ninja") or root / "build/tools/cmake-venv/bin/ninja"
gn = os.getenv("GN", str(src.parent / "gn"))
os.environ.update(LLVM=str(llvm), SEFAR_SYSROOT=os.getenv("SEFAR_SYSROOT", str(root / "build/sefar-sysroot")))
os.environ["PATH"] = str(src.parent) + os.pathsep + os.environ["PATH"]
if Path("/Library/Developer/CommandLineTools").is_dir():
    os.environ.setdefault("DEVELOPER_DIR", "/Library/Developer/CommandLineTools")


def run(*command, cwd=src):
    subprocess.run(command, cwd=cwd, check=True)


def generate(name, target, options):
    directory = src / "out" / name
    directory.mkdir(exist_ok=True)
    config = (base / "args.gn").read_text()
    for key, value in options.items():
        config = re.sub(rf"^{key} = .*\n", "", config, flags=re.M)
        config += f"{key} = {value}\n"
    path = directory / "args.gn"
    if not path.exists() or path.read_text() != config:
        path.write_text(config)
    run(gn, "gen", "out/" + name, "--root-pattern=" + target, "--root-target=" + target)
    return directory


vk = generate("sefar-vk", "//third_party/swiftshader/src/Vulkan:swiftshader_libvulkan_static", {})
run(ninja, "-C", vk, "-j", str(args.j), "swiftshader_libvulkan_static")
provider = vk / "obj/third_party/swiftshader/src/Vulkan/libswiftshader_libvulkan_static.a"

# Our own small Vulkan device next to SwiftShader (crates/sefar-vk), with
# Chromium's Rust: the browser has that one's library in it already. Its
# front takes the names of the functions both have.
flags = re.search(r"^rustflags = (.*)$", (base / "obj/third_party/rust/ryu/v1/lib.ninja").read_text(), re.M)[1]
wanted = ("--target=", "--sysroot=", "-Cpanic=", "-Copt-level=", "-Z", "-Cforce-unwind", "-Cdefault-linker", "-Cembed", "-Clto")
flags = [f for f in shlex.split(flags) if f.startswith(wanted) and not f.startswith("-Zallow-features")]
def rust(crate, kind, *more):
    out = dest / f"lib{crate.replace('-', '_')}.{'a' if kind == 'staticlib' else 'rlib'}"
    run(src / "third_party/rust-toolchain/bin/rustc", root / "crates" / crate / "src/lib.rs",
        "--crate-name=" + crate.replace("-", "_"), "--crate-type=" + kind, "--edition=2024",
        *flags, "-Coverflow-checks=off", "-Cdebug-assertions=off", "-Ccodegen-units=1", f"-Cmetadata={crate}-{kind}",
        f"--remap-path-prefix={root}/=", *more, "-o", out, cwd=base)
    return out
three = rust("sefar-3d", "rlib")
ours = ["--cfg=sefar_front", f"--extern=sefar_3d={three}"]
device = [rust("sefar-vk", "rlib", *ours), three]
# Chromium's Rust library has no clock on this system: asking it for the time
# builds, and ends the process that draws (card.rs has one of its own).
asked = subprocess.run([llvm / "llvm-nm", "-C", "--undefined-only", device[0]], capture_output=True, text=True, check=True)
if "std::time::" in asked.stdout:
    raise SystemExit("sefar-vk asks Rust's library for the time, which this system does not have")
alone = rust("sefar-vk", "staticlib", *ours)
front = (root / "crates/sefar-vk/src/front.rs").read_text()
names = re.findall(r"^    (vk\w+)$", front, re.M) + [
    "vkEnumeratePhysicalDevices", "vkGetInstanceProcAddr", "vkGetDeviceProcAddr"]
shared = dest / "shared"
shared.write_text("".join(f"{n} sw_{n}\n" for n in names))
both = dest / "vk.a"
run(llvm / "llvm-objcopy", "--redefine-syms=" + str(shared), provider, both)
provider = both

run(toolchain, "cxx", "-I" + str(src / "third_party/swiftshader/include"),
    "-c", root / "ports/chromium/tests/sefar_vk.cc", "-o", dest / "vk.o")
cxx = base / "obj/buildtools/third_party"
run(toolchain, "link", "-o", dest / "vktest", dest / "vk.o", alone, provider, "-nostdlib++",
    cxx / "libc++/libc++.a", cxx / "libc++abi/libc++abi.a")
if args.vulkan_only:
    raise SystemExit(0)

angle = generate("sefar-angle", "//third_party/angle:libGLESv2_static", {
    "angle_enable_vulkan": "true",
    "angle_use_vulkan_null_display": "true",
    "angle_enable_wgpu": "false",
    "angle_use_custom_libvulkan": "false",
    "angle_enable_vulkan_validation_layers": "false",
})
# Only request ANGLE's object files. The shared Vulkan loader and shared
# ICD are data dependencies of the upstream target, unused on static Sefar.
commands = subprocess.check_output([ninja, "-C", angle, "-t", "commands",
                                    "libGLESv2_static"], cwd=src, text=True)
objects = sorted(set(re.findall(
    r" -o (obj/third_party/(?:angle|spirv-tools|vulkan_memory_allocator)/\S+\.o)$",
    commands, re.M)))
if not any("/renderer/vulkan/" in item for item in objects):
    raise SystemExit("Expected ANGLE Vulkan objects in the selected GN graph")
run(ninja, "-C", angle, "-j", str(args.j), *objects)
archive = dest / "libsefar_angle.a"
tmp = dest / "angle-new.a"
tmp.unlink(missing_ok=True)
run(llvm / "llvm-ar", "rcs", tmp, *objects, cwd=angle)
tmp.replace(archive)

# ANGLE and SwiftShader vendor incompatible SPIRV-Tools revisions. Binding
# the latter's optimizer to the former's IR layout aborts at the first draw.
# Rename definitions and references inside the provider, leaving vk* public.
symbols = subprocess.check_output(
    [llvm / "llvm-nm", "--defined-only", "--extern-only", "--just-symbol-name", provider],
    text=True)
private = sorted({s for s in symbols.splitlines()
                  if not s.endswith(":") and re.search("spv|spirv|SPIRV", s)})
if not any("spvtools" in s for s in private):
    raise SystemExit("Missing SwiftShader SPIRV-Tools definitions")
mapping = dest / "redefine"
mapping.write_text("".join(f"{s} __sefar_sw_{s}\n" for s in private))
run(llvm / "llvm-objcopy", "--redefine-syms=" + str(mapping), provider, dest / "private.a")
provider = dest / "private.a"

# The preview uses the existing Chromium build's exact flags and Rust
# sysroot. Recompile only the launcher, replacing ANGLE as a unit.
build = (base / "obj/headless/sefar-browser.ninja").read_text()
def field(key):
    return shlex.split(re.search(rf"^ *{key} = (.*)$", build, re.M)[1])
flags = [flag for key in ("defines", "include_dirs", "cflags", "cflags_cc")
         for flag in field(key)]
# No folder of this computer in the program.
flags.append(f"-ffile-prefix-map={root}/=")
run(toolchain, "cxx", *flags, "-DSEFAR_WEBGL_PREVIEW=1", "-c",
    root / "ports/chromium/browser/sefar_browser.cc", "-o", dest / "launcher.o", cwd=base)
inputs = build.split("build ./sefar-browser: link ")[1].splitlines()[0].split(" |")[0].split()
launcher = "obj/headless/app/sefar-browser.sefar_browser.cc.o"
if launcher not in inputs or not any(i.startswith("obj/third_party/angle/") for i in inputs):
    raise SystemExit("Unrecognized Chromium link graph")
inputs = [i for i in inputs if i != launcher and not i.startswith("obj/third_party/angle/")]
if args.page_raster:
    import runpy
    runpy.run_path(str(root / "scripts/skia-page-raster.py"))["page_objects"](root,base,dest,toolchain,inputs)
rsp = dest / "browser.rsp"
rsp.write_text(" ".join(inputs + field("rlibs")))
run(toolchain, "link", "-o", dest / "sefar-browser", *field("ldflags"),
    dest / "launcher.o", "@" + str(rsp), archive, *device, provider, *field("libs"), cwd=base)
