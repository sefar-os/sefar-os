#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build CPython 3.12.14 (unmodified upstream source, PSF-2.0) for Linux/musl
# as one static program: build/ports/python3, plus its standard library as
# build/ports/python312.zip. Used by build-initrd.sh.
#
# - Cross build: configure needs a Python 3.12 on the build machine
#   (python3.12 on PATH, or PYTHON312=/path/to/python3.12).
# - Every extension module is linked into the program (no shared objects:
#   Sefar OS has no dynamic linker yet). Modules that need libraries we do not
#   ship are left out: bz2, lzma, ssl, hashlib (OpenSSL), ctypes, curses,
#   readline, dbm, tkinter, uuid. zlib 1.3.1 and SQLite (the amalgamation)
#   are built from source in build/ports and linked in (Django needs both).
# - The host's libraries are kept away from configure (no pkg-config, header
#   checks answered in config.site), so nothing of macOS/Homebrew leaks in.
# - The standard library is compiled to .pyc with the same Python version and
#   stored uncompressed in a zip (zipimport reads stored entries without
#   zlib). Left out: tests, GUI and packaging tools, and modules for the
#   left-out extensions.
set -euo pipefail
OUT="build/ports/python3"
ZIP="build/ports/python312.zip"
SRC="$PWD/build/ports/Python-3.12.14.tar.xz"
[ -f "$OUT" ] && [ -f "$ZIP" ] && exit 0
HOSTPY="${PYTHON312:-$(command -v python3.12 || echo "$HOME/.local/bin/python3.12")}"
if ! "$HOSTPY" -c 'import sys; assert sys.version_info[:2] == (3, 12)' 2> /dev/null; then
  echo "build-cpython: need Python 3.12 on the build machine (set PYTHON312)" >&2
  exit 1
fi
TMP=$(mktemp -d /tmp/sefar-cpython.XXXXXX)
[ -n "${KEEP:-}" ] && echo "build-cpython: keeping $TMP" || trap 'rm -rf "$TMP"' EXIT
tar -xJf "$SRC" -C "$TMP"

if command -v musl-gcc > /dev/null; then
  CC="musl-gcc -idirafter $(./scripts/linux-headers.sh "$TMP")"
  AR=ar
  RANLIB=ranlib
elif command -v zig > /dev/null; then
  # zig turns __DATE__/__TIME__ into an error; CPython uses them.
  printf '#!/usr/bin/env bash\nexec zig cc -target x86_64-linux-musl -Wno-date-time "$@"\n' > "$TMP/zcc"
  chmod +x "$TMP/zcc"
  CC="$TMP/zcc"
  AR="zig ar"
  RANLIB="zig ranlib"
else
  echo "build-cpython: need musl-gcc or zig" >&2
  exit 1
fi

cat > "$TMP/config.site" << 'EOF'
ac_cv_file__dev_ptmx=no
ac_cv_file__dev_ptc=no
ac_cv_buggy_getaddrinfo=no
ac_cv_header_bzlib_h=no
ac_cv_header_lzma_h=no
ac_cv_header_ffi_h=no
ac_cv_header_uuid_h=no
ac_cv_header_uuid_uuid_h=no
ac_cv_header_blake2_h=no
py_cv_module__ctypes=n/a
py_cv_module__ssl=n/a
py_cv_module__hashlib=n/a
py_cv_module__tkinter=n/a
py_cv_module__uuid=n/a
py_cv_module__dbm=n/a
py_cv_module__gdbm=n/a
py_cv_module__curses=n/a
py_cv_module__curses_panel=n/a
py_cv_module_readline=n/a
py_cv_module__bz2=n/a
py_cv_module__lzma=n/a
py_cv_module__crypt=n/a
py_cv_module_nis=n/a
EOF

# SQLite as a static library for the _sqlite3 module (copied: configure
# cannot take paths with spaces).
S="$TMP/sqlite"
cp -R build/ports/sqlite-amalgamation-3460100 "$S"
$CC -O2 -c -DSQLITE_OMIT_LOAD_EXTENSION -o "$TMP/sqlite3.o" "$S/sqlite3.c"
$AR rcs "$TMP/libsqlite3.a" "$TMP/sqlite3.o"

# zlib as a static library for the zlib and binascii modules.
tar -xzf build/ports/zlib-1.3.1.tar.gz -C "$TMP"
Z="$TMP/zlib-1.3.1"
for c in adler32 compress crc32 deflate gzclose gzlib gzread gzwrite infback inffast \
  inflate inftrees trees uncompr zutil; do
  $CC -O2 -D_LARGEFILE64_SOURCE=1 -DHAVE_HIDDEN -c -o "$Z/$c.o" "$Z/$c.c"
done
$AR rcs "$TMP/libz.a" "$Z"/*.o

cd "$TMP/Python-3.12.14"
ZLIB_CFLAGS="-I$Z" ZLIB_LIBS="-L$TMP -lz" \
LIBSQLITE3_CFLAGS="-I$S" LIBSQLITE3_LIBS="-L$TMP -lsqlite3 -lm" \
  PKG_CONFIG_LIBDIR=/nonexistent PKG_CONFIG_PATH= CONFIG_SITE="$TMP/config.site" \
  MODULE_BUILDTYPE=static CC="$CC" AR="$AR" RANLIB="$RANLIB" READELF=true LDFLAGS="-static" \
  ./configure --host=x86_64-pc-linux-musl --build="$(./config.guess)" \
  --with-build-python="$HOSTPY" --disable-shared --without-ensurepip \
  --disable-test-modules --prefix=/ > "$TMP/configure.log" 2>&1 \
  || { tail -30 "$TMP/configure.log" >&2; exit 1; }
JOBS="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
make -j"$JOBS" > "$TMP/build.log" 2>&1 || { grep -E "error" "$TMP/build.log" | head -30 >&2; exit 1; }
# Relink stripped. The program is python.exe on case-insensitive file
# systems (macOS), python elsewhere.
EXE=python; [ -f python.exe ] && EXE=python.exe
rm -f "$EXE"
make "$EXE" LDFLAGS="-static -s" > /dev/null 2>&1
cd - > /dev/null
cp "$TMP/Python-3.12.14/$EXE" "$OUT"

# The standard library.
L="$TMP/lib"
cp -R "$TMP/Python-3.12.14/Lib" "$L"
(cd "$L" && rm -rf test idlelib tkinter turtledemo turtle.py lib2to3 ensurepip pydoc_data \
  venv __phello__ ctypes curses dbm site-packages unittest/test)
find "$L" -name tests -type d -prune -exec rm -rf {} +
# The build's configuration (sysconfig, and zoneinfo through it, read it).
cp "$TMP"/Python-3.12.14/build/lib.*/_sysconfigdata_*.py "$L/"
# It records the Python that ran the build (--with-build-python), which may
# be in this computer's home folder: that folder is written as ~ instead.
"$HOSTPY" -I -c 'import sys
home = sys.argv[1].rstrip("/")
for p in sys.argv[2:] if len(home) > 1 else []:
    with open(p, encoding="utf-8") as f:
        text = f.read()
    with open(p, "w", encoding="utf-8") as f:
        f.write(text.replace(home, "~"))' "$HOME" "$L"/_sysconfigdata_*.py
"$HOSTPY" -I -m compileall -q -b -j0 -s "$L" -p /lib/python312.zip "$L" > /dev/null
rm -f "$ZIP"
(cd "$L" && find . -name '*.pyc' -not -path '*__pycache__*' | sed 's|^\./||' | LC_ALL=C sort \
  | zip -q -0 -X "$OLDPWD/$ZIP" -@)
echo "cpython: $OUT ($(wc -c < "$OUT" | tr -d ' ') bytes), $ZIP ($(wc -c < "$ZIP" | tr -d ' ') bytes)"
