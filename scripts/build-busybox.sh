#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build BusyBox 1.36.1 (unmodified upstream source, GPL-2.0) as a static
# Linux/musl program: build/ports/busybox. Used by build-initrd.sh.
#
# Kbuild cannot handle spaces in paths (this project lives in "open os"),
# so the build happens in a temporary directory. Configuration: defconfig,
# then
#   - static, and no sendfile (Sefar OS has no sendfile yet);
#   - without `tc` (does not compile with current kernel headers);
#   - the shell runs applets itself and re-executes /bin/busybox instead of
#     /proc/self/exe (there is no /proc).
set -euo pipefail
OUT="build/ports/busybox"
SRC="$PWD/build/ports/busybox-1.36.1.tar.bz2"
[ -f "$OUT" ] && exit 0
TMP=$(mktemp -d /tmp/sefar-busybox.XXXXXX)
trap 'rm -rf "$TMP"' EXIT
tar -xjf "$SRC" -C "$TMP"
cd "$TMP/busybox-1.36.1"

if command -v musl-gcc > /dev/null; then
  # Linux headers (linux/*.h, asm/*.h) come from the host after musl's own.
  CC="musl-gcc -idirafter $("$OLDPWD/scripts/linux-headers.sh" "$TMP")"
  HOSTCC=gcc
  AR=ar
elif command -v zig > /dev/null; then
  # zig cc, minus linker options its linker does not know.
  cat > "$TMP/zcc" <<'EOF'
#!/usr/bin/env bash
args=()
for a in "$@"; do
  case "$a" in
    -Wl,--warn-common|-Wl,-Map,*|-Wl,--verbose) ;;
    *) args+=("$a") ;;
  esac
done
exec zig cc -target x86_64-linux-musl "${args[@]}"
EOF
  chmod +x "$TMP/zcc"
  CC="$TMP/zcc"
  HOSTCC=clang
  AR="zig ar"
else
  echo "build-busybox: need musl-gcc or zig" >&2
  exit 1
fi

make defconfig HOSTCC="$HOSTCC" > /dev/null 2>&1
sed -i.bak \
  -e 's/^# CONFIG_STATIC is not set/CONFIG_STATIC=y/' \
  -e 's/^CONFIG_FEATURE_USE_SENDFILE=y/# CONFIG_FEATURE_USE_SENDFILE is not set/' \
  -e 's/^CONFIG_TC=y/# CONFIG_TC is not set/' \
  -e 's/^# CONFIG_FEATURE_PREFER_APPLETS is not set/CONFIG_FEATURE_PREFER_APPLETS=y/' \
  -e 's/^# CONFIG_FEATURE_SH_STANDALONE is not set/CONFIG_FEATURE_SH_STANDALONE=y/' \
  -e 's#^CONFIG_BUSYBOX_EXEC_PATH=.*#CONFIG_BUSYBOX_EXEC_PATH="/bin/busybox"#' \
  .config
# `yes` ends with SIGPIPE once make stops reading: not an error here.
(set +o pipefail; yes "" | make oldconfig HOSTCC="$HOSTCC" > /dev/null 2>&1)
make -j"$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)" CC="$CC" HOSTCC="$HOSTCC" AR="$AR" \
  STRIP=true SKIP_STRIP=y > "$TMP/build.log" 2>&1 || { tail -40 "$TMP/build.log" >&2; exit 1; }
cd - > /dev/null
cp "$TMP/busybox-1.36.1/busybox" "$OUT"
echo "busybox: $OUT ($(wc -c < "$OUT" | tr -d ' ') bytes)"
