#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build musl 1.2.5's shared C library (unmodified upstream source, MIT) as
# build/ports/ld-musl-x86_64.so.1. In musl the C library and the dynamic
# loader are one file: the kernel loads it as the interpreter of
# dynamically linked programs, and it then serves as their libc.so.
# Used by build-initrd.sh.
set -euo pipefail
OUT="build/ports/ld-musl-x86_64.so.1"
SRC="$PWD/build/ports/musl-1.2.5.tar.gz"
[ -f "$OUT" ] && exit 0
TMP=$(mktemp -d /tmp/sefar-musl.XXXXXX)
trap 'rm -rf "$TMP"' EXIT
tar -xzf "$SRC" -C "$TMP"
if command -v musl-gcc > /dev/null; then
  CC=gcc AR=ar RANLIB=ranlib
elif command -v zig > /dev/null; then
  printf '#!/usr/bin/env bash\nexec zig cc -target x86_64-linux-musl "$@"\n' > "$TMP/zcc"
  chmod +x "$TMP/zcc"
  CC="$TMP/zcc" AR="zig ar" RANLIB="zig ranlib"
else
  echo "build-musl: need gcc or zig" >&2
  exit 1
fi
cd "$TMP/musl-1.2.5"
CC="$CC" AR="$AR" RANLIB="$RANLIB" ./configure --target=x86_64-linux-musl --prefix=/ \
  --syslibdir=/lib --disable-static > "$TMP/configure.log" 2>&1 \
  || { tail -20 "$TMP/configure.log" >&2; exit 1; }
make -j"$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)" lib/libc.so LDFLAGS=-s \
  > "$TMP/build.log" 2>&1 || { grep -E "error" "$TMP/build.log" | head -20 >&2; exit 1; }
cd - > /dev/null
cp "$TMP/musl-1.2.5/lib/libc.so" "$OUT"
echo "musl: $OUT ($(wc -c < "$OUT" | tr -d ' ') bytes)"
