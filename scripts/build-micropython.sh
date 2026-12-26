#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build MicroPython 1.24.1 (unmodified upstream source, MIT) for Linux/musl
# as a static program: build/ports/micropython. Used by build-initrd.sh.
#
# Only the parts the Unix port needs are extracted (the archive also holds
# libraries for many microcontroller boards). Left out: ffi, ssl, btree
# (they need libraries we do not ship) and frozen Python modules.
set -euo pipefail
OUT="build/ports/micropython"
SRC="$PWD/build/ports/micropython-1.24.1.tar.xz"
[ -f "$OUT" ] && exit 0
TMP=$(mktemp -d /tmp/sefar-micropython.XXXXXX)
trap 'rm -rf "$TMP"' EXIT
D=micropython-1.24.1
tar -xJf "$SRC" -C "$TMP" $D/py $D/extmod $D/shared $D/ports/unix $D/mpy-cross $D/tools \
  $D/lib/littlefs $D/lib/uzlib $D/lib/re1.5 $D/lib/crypto-algorithms $D/lib/libm \
  $D/lib/libm_dbl $D/lib/oofatfs $D/lib/mbedtls_errors

if command -v musl-gcc > /dev/null; then
  CC=musl-gcc
  CPP="musl-gcc -E"
elif command -v zig > /dev/null; then
  # zig cc, minus linker options its linker lacks.
  cat > "$TMP/zcc" <<'Z'
#!/usr/bin/env bash
args=()
for a in "$@"; do
  case "$a" in
    -Wl,-Map=*|-Wl,-Map,*|-Wl,--warn-common|-Wl,--verbose|-Wl,--cref) ;;
    *) args+=("$a") ;;
  esac
done
exec zig cc -target x86_64-linux-musl "${args[@]}"
Z
  # zig cc -E with several files or with standard input loses libc's
  # include paths: always give it one real file.
  cat > "$TMP/zcpp" <<'Z'
#!/usr/bin/env bash
flags=(); files=(); stdin=0
for a in "$@"; do
  case "$a" in
    *.c|*.cc|*.cpp) files+=("$a") ;;
    -E) ;;
    -) stdin=1 ;;
    *) flags+=("$a") ;;
  esac
done
if [ $stdin = 1 ]; then
  tmp=$(mktemp /tmp/zcpp.XXXXXX); mv "$tmp" "$tmp.c"; tmp="$tmp.c"
  cat > "$tmp"
  files+=("$tmp")
fi
st=0
for f in "${files[@]}"; do
  zig cc -target x86_64-linux-musl -E "${flags[@]}" "$f" || { st=1; break; }
done
[ $stdin = 1 ] && rm -f "$tmp"
exit $st
Z
  chmod +x "$TMP/zcc" "$TMP/zcpp"
  CC="$TMP/zcc"
  CPP="$TMP/zcpp"
else
  echo "build-micropython: need musl-gcc or zig" >&2
  exit 1
fi

# UNAME_S=Linux: the target's settings, also when building on macOS.
# -fomit-frame-pointer: the GC helper's inline assembly uses RBP (clang).
make -C "$TMP/$D/ports/unix" -j"$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)" \
  VARIANT=standard UNAME_S=Linux CC="$CC" CPP="$CPP" LD="$CC" SIZE=true STRIP=true \
  FROZEN_MANIFEST= MICROPY_PY_FFI=0 MICROPY_PY_SSL=0 MICROPY_PY_BTREE=0 MICROPY_STANDALONE=0 \
  CFLAGS_EXTRA="-Wno-unterminated-string-initialization -Wno-unknown-warning-option -fomit-frame-pointer" \
  LDFLAGS_EXTRA="-static -s" > "$TMP/build.log" 2>&1 \
  || { grep -E "error:|ERROR" "$TMP/build.log" | head -30 >&2; exit 1; }
cp "$TMP/$D/ports/unix/build-standard/micropython" "$OUT"
echo "micropython: $OUT ($(wc -c < "$OUT" | tr -d ' ') bytes)"
