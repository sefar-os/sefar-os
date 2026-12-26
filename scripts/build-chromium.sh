#!/usr/bin/env bash
# Build the standalone Chromium components using Sefar's static C/C++ sysroot.
set -euo pipefail
ROOT=$PWD
PORT="$ROOT/ports/chromium"
WORK="$ROOT/build/ports/chromium"
OUT="$WORK/components"
export SEFAR_SYSROOT="$ROOT/build/sefar-sysroot"
GN_REV=265bd2c1415c0a364db2e3f48f2a5f43be3a8dbb
if [ "${SEFAR_OFFLINE:-}" = 1 ]; then
  : "${GN:=$WORK/gn}"
  [ -x "$GN" ] && [ -s "$SEFAR_SYSROOT/lib/libc++.a" ] ||
    { echo "Offline build requires cached GN and C++ sysroot" >&2; exit 1; }
else
  ./scripts/build-libcxx.sh
fi
mkdir -p "$WORK"
if [ -z "${GN:-}" ]; then
  if [ "$(uname -sm)" != "Darwin arm64" ]; then
    echo "Set GN to an absolute path to gn ($GN_REV)" >&2
    exit 1
  fi
  if [ ! -s "$WORK/gn.zip" ]; then
    curl -fsSL --retry 3 "https://chrome-infra-packages.appspot.com/dl/gn/gn/mac-arm64/+/git_revision:$GN_REV" -o "$WORK/gn.zip.tmp"
    mv "$WORK/gn.zip.tmp" "$WORK/gn.zip"
  fi
  [ "$(shasum -a 256 "$WORK/gn.zip" | awk '{print $1}')" = d06565ccd344876ac375919b9abc2cdace9c3e1ad371129921d25af07cc4c165 ] || exit 1
  unzip -qo "$WORK/gn.zip" gn -d "$WORK"
  GN="$WORK/gn"
fi
NINJA=${NINJA:-"$ROOT/build/tools/cmake-venv/bin/ninja"}
STAMP=$(cat "$PORT"/*.{gn,gni,sh,patch,cc,sha256} "$0" scripts/fetch-chromium.py \
  "$SEFAR_SYSROOT"/.{relibc,libcxx} | shasum -a 256)
if [ ! -f "$OUT/.stamp" ] || [ "$(cat "$OUT/.stamp")" != "$STAMP" ]; then
  STAGE=$(mktemp -d "$WORK/sources.XXXXXX")
  trap 'rm -rf "$STAGE"' EXIT
  python3 scripts/fetch-chromium.py "$STAGE"
  for patchfile in "$PORT"/*.patch; do
    patch -s -d "$STAGE" -p1 < "$patchfile"
  done
  mkdir -p "$STAGE/build/toolchain/sefar"
  cp "$PORT/toolchain.gn" "$STAGE/build/toolchain/sefar/BUILD.gn"
  cp "$PORT/platform-sefar.cc" "$STAGE/v8/src/base/platform/"
  cp "$PORT/BUILD.gn" "$PORT"/*.gni "$PORT/toolchain.sh" "$PORT/sefar_url.cc" "$STAGE/"
  echo 'buildconfig = "//build/config/BUILDCONFIG.gn"' > "$STAGE/.gn"
  echo "$STAMP" > "$STAGE/.stamp"
  rm -rf "$OUT"
  mv "$STAGE" "$OUT"
  trap - EXIT
fi
cd "$OUT"
"$GN" gen out/sefar --args='target_os="sefar" target_cpu="x64" is_debug=false is_component_build=false'
"$NINJA" -C out/sefar "$@"
