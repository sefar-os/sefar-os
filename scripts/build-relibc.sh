#!/usr/bin/env bash
# Build relibc (Redox's C library, MIT) for Sefar OS as a static C library:
# build/sefar-sysroot/{include,lib}. Programs built against it are native
# Sefar programs (target x86_64-unknown-sefar). The Sefar PAL and the
# kernel share a single table of native system call numbers.
# The source is relibc at a pinned commit plus ports/relibc/*.patch.
# Plan: docs/c1-libc-plan.md.
set -euo pipefail
ROOT="$PWD"
SRC="$ROOT/build/ports/relibc"
OUT="$ROOT/build/sefar-sysroot"
# Stage a libc update without discarding the installed C++ libraries.
if [ "${1:-}" = --stage ]; then OUT="$ROOT/build/sefar-libc-stage"; fi
PORT="$ROOT/ports/relibc"
TARGET_JSON="$PORT/x86_64-unknown-sefar.json"
RELIBC_COMMIT=87ff18fa4e7d736be77b1e44c4ab6d3dd825fa52
TOOLCHAIN=nightly-2026-11-01
LLVM="${LLVM:-/opt/homebrew/opt/llvm/bin}"

ABI="$PORT/overlay/sefar-sc/src/abi.rs"
STAMP=$(cat "$PORT"/cxa-thread-atexit.c "$PORT"/*.patch "$PORT"/headers/*.h "$PORT"/headers/sys/*.h "$PORT"/overlay/sefar-sc/src/*.rs "$PORT"/overlay/sefar/*.rs "$TARGET_JSON" "$0" | shasum -a 256)
if [ -f "$OUT/lib/libc.a" ] && [ "${1:-}" != "--force" ] &&
   [ "$(cat "$OUT/.relibc" 2>/dev/null || true)" = "$STAMP" ]; then exit 0; fi

for t in clang llvm-ar llvm-nm llvm-objcopy; do
  [ -x "$LLVM/$t" ] || { echo "build-relibc: need $LLVM/$t (Homebrew llvm)" >&2; exit 1; }
done
command -v cbindgen > /dev/null || PATH="$ROOT/build/tools/bin:$PATH"
command -v cbindgen > /dev/null || { echo "build-relibc: need cbindgen (cargo install cbindgen)" >&2; exit 1; }

# 1. Source: the pinned commit, its submodules, our patches, our overlay.
if [ ! -d "$SRC/.git" ]; then
  git clone --quiet https://gitlab.redox-os.org/redox-os/relibc.git "$SRC"
  git -C "$SRC" checkout --quiet "$RELIBC_COMMIT"
  git -C "$SRC" submodule --quiet update --init --recursive
fi
[ "$(git -C "$SRC" rev-parse HEAD)" = "$RELIBC_COMMIT" ] \
  || { echo "build-relibc: $SRC is not at $RELIBC_COMMIT" >&2; exit 1; }
# Start from the pinned files, even when the cached checkout still holds
# patches for a previous ABI. Never reset the developer's working tree.
CACHE="$SRC"
SRC=$(mktemp -d "$ROOT/build/ports/relibc-sefar.XXXXXX")
trap 'rm -rf "$SRC"' EXIT
export CARGO_TARGET_DIR="$ROOT/build/relibc-target"
git -C "$CACHE" archive "$RELIBC_COMMIT" | tar -xf - -C "$SRC"
for sub in openlibm dlmalloc-rs; do
  rev=$(git -C "$CACHE" rev-parse "$RELIBC_COMMIT:$sub")
  git -C "$CACHE/$sub" archive "$rev" | tar -xf - -C "$SRC/$sub"
done
for p in "$PORT"/*.patch; do
  (cd "$SRC" && GIT_CEILING_DIRECTORIES="$ROOT/build/ports" git apply --no-index "$p")
done
cp "$PORT/overlay/sefar/epoll.rs" "$SRC/src/platform/sefar/"
ln -sfn "$PORT/overlay/sefar-sc" "$SRC/sefar-sc"

export CC_x86_64_unknown_sefar="$LLVM/clang"
export CFLAGS_x86_64_unknown_sefar="-target x86_64-unknown-sefar -D__sefar__"
export AR_x86_64_unknown_sefar="$LLVM/llvm-ar"
export NM="$LLVM/llvm-nm" OBJCOPY="$LLVM/llvm-objcopy"
export RUSTFLAGS="-A unexpected_cfgs"
CARGO=(cargo "+$TOOLCHAIN")
FLAGS=(--release --target "$TARGET_JSON" -Zbuild-std=core,alloc,compiler_builtins
  -Zjson-target-spec)
ln -s "$CARGO_TARGET_DIR" "$SRC/target"
REL="$SRC/target/x86_64-unknown-sefar/release"
rm -rf "$OUT.partial"
mkdir -p "$OUT.partial/lib" "$OUT.partial/include"

cd "$SRC"
# 2. The C library itself, its program start files.
"${CARGO[@]}" rustc --quiet "${FLAGS[@]}" --no-default-features --features no_trace \
  -- --emit link="$REL/librelibc.a"
# (relative paths: these scripts do not quote theirs)
./renamesyms.sh target/x86_64-unknown-sefar/release/librelibc.a \
  target/x86_64-unknown-sefar/release/build/
./stripcore.sh target/x86_64-unknown-sefar/release/librelibc.a
for o in crt0 crti crtn; do
  touch "src/$o/src/lib.rs" # cargo skips an unchanged crate and would emit nothing
  "${CARGO[@]}" rustc --quiet --manifest-path "src/$o/Cargo.toml" "${FLAGS[@]}" \
    -- --emit obj="$REL/$o.o" -C panic=abort
  cp "$REL/$o.o" "$OUT.partial/lib/$o.o"
done
cp "$REL/librelibc.a" "$OUT.partial/lib/libc.a"
"$LLVM/clang" -target x86_64-unknown-sefar -ffreestanding -O2 -c \
  "$PORT/cxa-thread-atexit.c" -o "$SRC/cxa-thread-atexit.o"
"$LLVM/llvm-ar" rcs "$OUT.partial/lib/libc.a" "$SRC/cxa-thread-atexit.o"
ln -sf crt0.o "$OUT.partial/lib/crt1.o"

# 3. Headers: the fixed ones, openlibm's, and those cbindgen writes from Rust.
H="$OUT.partial/include"
cp -r include/* "$H"
cp openlibm/include/*.h openlibm/src/*.h "$H"
for d in src/header/*/; do
  header=$(basename "$d")
  case "$header" in _* | math) continue ;; esac
  [ -f "$d/cbindgen.toml" ] || continue
  [ "$header" != sys_syscall ] || continue
  out="$H/$(echo "$header" | sed 's/_/\//g').h"
  mkdir -p "$(dirname "$out")"
  cat "$d/cbindgen.toml" cbindgen.globdefs.toml \
    | cbindgen --quiet "$d/mod.rs" --config=/dev/stdin --output "$out"
done
mv "$H/elf.h" "$H/sefar-elf-generated.h"
cp -R "$PORT/headers/." "$H/"
# sys/syscall.h must describe the same ABI that syscall(2) actually issues.
awk 'BEGIN { print "#pragma once" }
     $2 == "=" { sub(/,/, "", $3); print "#define __NR_" tolower($1), $3 }' \
    "$ABI" > "$H/sys/syscall.h"
echo "$STAMP" > "$OUT.partial/.relibc"
# 4. The maths library: openlibm (BSD/ISC/MIT; its LGPL tests are not built).
# Built in a copy: its Makefile cannot take a path with a space.
TMP=$(mktemp -d /tmp/sefar-openlibm.XXXXXX)
trap 'rm -rf "$TMP" "$SRC"' EXIT
cp -R openlibm "$TMP/openlibm"
cp -R "$H" "$TMP/include"
make -s -C "$TMP/openlibm" libopenlibm.a ARCH=x86_64 OS=Linux USECLANG=1 \
  CC="$LLVM/clang -target x86_64-unknown-sefar -D__sefar__" AR="$LLVM/llvm-ar" \
  CPPFLAGS="-fno-stack-protector -I$TMP/include" > "$TMP/make.log" 2>&1 || { grep -E "error" "$TMP/make.log" | head -20 >&2; exit 1; }
cp "$TMP/openlibm/libopenlibm.a" "$OUT.partial/lib/libm.a"
for l in libdl libpthread librt; do "$LLVM/llvm-ar" rcs "$OUT.partial/lib/$l.a"; done

cd "$ROOT"
rm -rf "$OUT"
mv "$OUT.partial" "$OUT"
echo "relibc: $OUT ($(wc -c < "$OUT/lib/libc.a" | tr -d ' ') bytes libc.a)"
