#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build the native C test programs (ports/relibc/tests/*.c) against relibc
# for Sefar (build/sefar-sysroot, scripts/build-relibc.sh) into build/c/.
# The `c-test` boot word makes init run them (scripts/test-c.py).
set -euo pipefail
LLVM="${LLVM:-/opt/homebrew/opt/llvm/bin}"
R="$PWD/build/sefar-sysroot"
OUT="$PWD/build/c"
./scripts/build-relibc.sh
mkdir -p "$OUT"
RES=$("$LLVM/clang" -print-resource-dir)
CFLAGS=(-target x86_64-unknown-sefar -D__sefar__ -nostdinc -isystem "$R/include"
  -isystem "$RES/include" -fno-stack-protector -O2)
# SQLite 3.55.0 (public domain), downloaded once and checked against the
# SHA3-256 sqlite.org publishes; built as one object for c-sqlite.
SQLITE_ZIP=build/ports/sqlite/sqlite-amalgamation-3550000.zip
SQLITE_SHA3=d1ae05ff834bde94ce8d795034d3727ea12fae09711b96703539ba580b824214
SQLITE_DIR=build/ports/sqlite/sqlite-amalgamation-3550000
if [ ! -f "$SQLITE_ZIP" ]; then
  mkdir -p build/ports/sqlite
  curl -sfo "$SQLITE_ZIP" https://www.sqlite.org/2026/sqlite-amalgamation-3550000.zip
fi
[ "$(openssl dgst -sha3-256 "$SQLITE_ZIP" | awk '{print $NF}')" = "$SQLITE_SHA3" ] \
  || { echo "build-c-tests: $SQLITE_ZIP: wrong SHA3-256" >&2; exit 1; }
[ -f "$SQLITE_DIR/sqlite3.c" ] || unzip -q -o "$SQLITE_ZIP" -d build/ports/sqlite
if [ ! -f "$OUT/sqlite3.o" ] || [ "$R/lib/libc.a" -nt "$OUT/sqlite3.o" ]; then
  "$LLVM/clang" "${CFLAGS[@]}" -DSQLITE_THREADSAFE=1 -DSQLITE_OMIT_LOAD_EXTENSION \
    -DSQLITE_DQS=0 -c "$SQLITE_DIR/sqlite3.c" -o "$OUT/sqlite3.o"
fi
for src in ports/relibc/tests/*.c; do
  name=$(basename "$src" .c)
  extra=()
  case "$name" in c-sqlite*) extra=("$OUT/sqlite3.o") ;; esac
  "$LLVM/clang" "${CFLAGS[@]}" -I "$SQLITE_DIR" -c "$src" -o "$OUT/$name.o"
  zig ld.lld -static -no-pie --gc-sections -s -o "$OUT/$name" \
    "$R/lib/crt0.o" "$R/lib/crti.o" "$OUT/$name.o" ${extra[@]+"${extra[@]}"} \
    "$R/lib/libc.a" "$R/lib/libm.a" "$R/lib/crtn.o"
done
# C++ test programs (ports/relibc/tests/*.cpp) on LLVM's libc++, libc++abi
# and libunwind (scripts/build-libcxx.sh). The C++ headers go first: they
# include the C library's with #include_next.
./scripts/build-libcxx.sh
for src in ports/relibc/tests/*.cpp; do
  name=$(basename "$src" .cpp)
  "$LLVM/clang++" -target x86_64-unknown-sefar -D__sefar__ -nostdinc -nostdinc++ \
    -isystem "$R/include/c++/v1" -isystem "$R/include" -isystem "$RES/include" \
    -fno-stack-protector -O2 -std=c++20 -c "$src" -o "$OUT/$name.o"
  # libc++.a holds libc++abi and libunwind; -L finds the empty libpthread/libdl.
  zig ld.lld -static -no-pie --gc-sections --eh-frame-hdr -s -L "$R/lib" -o "$OUT/$name" \
    "$R/lib/crt0.o" "$R/lib/crti.o" "$OUT/$name.o" "$R/lib/libc++.a" \
    "$R/lib/libc.a" "$R/lib/libm.a" "$R/lib/crtn.o"
done
