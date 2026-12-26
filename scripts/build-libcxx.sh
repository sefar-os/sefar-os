#!/usr/bin/env bash
# Build LLVM's C++ runtime for Sefar OS (C1.4 of docs/c1-libc-plan.md):
# libc++, libc++abi and libunwind 22.1.8 (Apache-2.0 WITH LLVM-exception),
# static, on relibc (scripts/build-relibc.sh), into build/sefar-sysroot.
# The source tarball is checked against the SHA-256 LLVM's release lists.
set -euo pipefail
ROOT="$PWD"
VER=22.1.8
SHA256=922f1817a0df7b1489272d18134ee0087a8b068828f87ac63b9861b1a9965888
TARBALL="$ROOT/build/ports/llvm/llvm-project-$VER.src.tar.xz"
SRC="$ROOT/build/ports/llvm/llvm-project-$VER.src"
SYS="$ROOT/build/sefar-sysroot"
LLVM="${LLVM:-/opt/homebrew/opt/llvm/bin}"
TOOLS="$ROOT/build/tools/cmake-venv/bin"

./scripts/build-relibc.sh
STAMP=$(cat "$SYS/.relibc" "$ROOT"/ports/llvm/*.patch "$0" | shasum -a 256)
if [ -f "$SYS/lib/libc++.a" ] && [ "${1:-}" != "--force" ] &&
   [ "$(cat "$SYS/.libcxx" 2>/dev/null || true)" = "$STAMP" ]; then exit 0; fi
if [ ! -x "$TOOLS/cmake" ]; then
  python3 -m venv "$ROOT/build/tools/cmake-venv"
  "$TOOLS/pip" install -q cmake ninja
fi
if [ ! -f "$TARBALL" ]; then
  mkdir -p "$(dirname "$TARBALL")"
  curl -sfL -o "$TARBALL" \
    "https://github.com/llvm/llvm-project/releases/download/llvmorg-$VER/llvm-project-$VER.src.tar.xz"
fi
[ "$(shasum -a 256 "$TARBALL" | awk '{print $1}')" = "$SHA256" ] \
  || { echo "build-libcxx: $TARBALL: wrong SHA-256" >&2; exit 1; }
if [ ! -d "$SRC/libcxx" ]; then
  tar -xJf "$TARBALL" -C "$(dirname "$TARBALL")" \
    "llvm-project-$VER.src/runtimes" "llvm-project-$VER.src/cmake" \
    "llvm-project-$VER.src/llvm/cmake" "llvm-project-$VER.src/llvm/utils/llvm-lit" \
    "llvm-project-$VER.src/libcxx" "llvm-project-$VER.src/libcxxabi" \
    "llvm-project-$VER.src/libunwind" "llvm-project-$VER.src/libc"
  for p in "$ROOT"/ports/llvm/*.patch; do patch -s -d "$SRC" -p1 < "$p"; done
fi

RES=$("$LLVM/clang" -print-resource-dir)
# Compiler flags cannot hold a path with a space ("open os"): a link.
TMP=$(mktemp -d /tmp/sefar-llvm.XXXXXX)
trap 'rm -rf "$TMP"' EXIT
LINK="$TMP/sysroot"
ln -s "$SYS" "$LINK"
FLAGS="-D__sefar__ -nostdinc -isystem $LINK/include -isystem $RES/include -fno-stack-protector"
B="$ROOT/build/libcxx-build"
rm -rf "$B"
"$TOOLS/cmake" -G Ninja -S "$SRC/runtimes" -B "$B" \
  -DCMAKE_MAKE_PROGRAM="$TOOLS/ninja" \
  -DLLVM_ENABLE_RUNTIMES="libunwind;libcxxabi;libcxx" \
  -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=x86_64 \
  -DCMAKE_C_COMPILER="$LLVM/clang" -DCMAKE_CXX_COMPILER="$LLVM/clang++" \
  -DCMAKE_ASM_COMPILER="$LLVM/clang" \
  -DCMAKE_C_COMPILER_TARGET=x86_64-unknown-sefar \
  -DCMAKE_CXX_COMPILER_TARGET=x86_64-unknown-sefar \
  -DCMAKE_ASM_COMPILER_TARGET=x86_64-unknown-sefar \
  -DCMAKE_C_FLAGS="$FLAGS" -DCMAKE_CXX_FLAGS="$FLAGS" -DCMAKE_ASM_FLAGS="$FLAGS" \
  -DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY \
  -DCMAKE_AR="$LLVM/llvm-ar" -DCMAKE_RANLIB="$LLVM/llvm-ranlib" \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$SYS" \
  -DLIBUNWIND_ENABLE_SHARED=OFF -DLIBCXXABI_ENABLE_SHARED=OFF -DLIBCXX_ENABLE_SHARED=OFF \
  -DLIBCXXABI_USE_LLVM_UNWINDER=ON -DLIBCXXABI_USE_COMPILER_RT=OFF \
  -DLIBCXX_CXX_ABI=libcxxabi -DLIBCXX_ENABLE_STATIC_ABI_LIBRARY=ON \
  -DLIBCXXABI_ENABLE_STATIC_UNWINDER=ON -DLIBCXXABI_STATICALLY_LINK_UNWINDER_IN_STATIC_LIBRARY=ON \
  -DLIBCXX_ENABLE_TIME_ZONE_DATABASE=OFF \
  -DLIBCXX_INCLUDE_TESTS=OFF -DLIBCXX_INCLUDE_BENCHMARKS=OFF \
  -DLIBCXXABI_INCLUDE_TESTS=OFF -DLIBUNWIND_INCLUDE_TESTS=OFF \
  -DLIBCXX_USE_COMPILER_RT=OFF -DLIBUNWIND_USE_COMPILER_RT=OFF \
  -DLIBCXX_HAS_PTHREAD_API=ON -DLIBCXXABI_HAS_PTHREAD_API=ON \
  > "$B.configure.log" 2>&1 || { tail -30 "$B.configure.log" >&2; exit 1; }
"$TOOLS/ninja" -C "$B" install > "$B.log" 2>&1 \
  || { grep -E "FAILED:|error:" "$B.log" | head -30 >&2; exit 1; }
echo "$STAMP" > "$SYS/.libcxx"
echo "libc++: $SYS/lib/libc++.a ($(wc -c < "$SYS/lib/libc++.a" | tr -d ' ') bytes)"
