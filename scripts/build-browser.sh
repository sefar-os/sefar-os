#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build the Sefar Browser that ships (the WebGL build with the page fills of
# the display driver) in a tree of its own, next to the first one, which
# stays as it was. Both trees must lie at the same depth: Chromium's build
# files hold relative paths. Output: build/browser/sefar-browser.
#
# CHROMIUM_HOME: the folder with full-next, gn and the caches.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
home=${CHROMIUM_HOME:-"$(git worktree list --porcelain | sed -n '1s/^worktree //p')/build/ports/chromium"}
main=$(cd "$home/../../.." && pwd)
export CHROMIUM_SRC="$home/full-next"
[ -d "$CHROMIUM_SRC" ] || { echo "build-browser: no $CHROMIUM_SRC" >&2; exit 1; }
# This checkout's C library when it has one: Chromium needs the rename of
# ports/relibc/0013-rename.patch to keep its files.
if [ -z "${SEFAR_SYSROOT:-}" ] && [ -f build/sefar-sysroot/lib/libc++.a ]; then
  SEFAR_SYSROOT="$root/build/sefar-sysroot"
fi
export SEFAR_SYSROOT=${SEFAR_SYSROOT:-"$main/build/sefar-sysroot"}
export LLVM="$CHROMIUM_SRC/third_party/llvm-build/Release+Asserts/bin"
export GOCACHE="$home/go-cache" GOPATH="$home/go-work" GOTOOLCHAIN=local
export GN="$home/gn" NINJA=${NINJA:-"$main/build/tools/cmake-venv/bin/ninja"}
export PATH="$home:$PATH"
if [ -d /Library/Developer/CommandLineTools ]; then
  export DEVELOPER_DIR=/Library/Developer/CommandLineTools
fi
export SEFAR_WEBGL_DEST="$root/build/browser"
put() { cmp -s "$1" "$2" || cp "$1" "$2"; }
port=ports/chromium
for f in $port/browser/sefar_*.h; do put "$f" "$CHROMIUM_SRC/headless/app/${f##*/}"; done
put $port/browser/sefar_browser.cc "$CHROMIUM_SRC/headless/app/sefar_browser.cc"
for f in $port/ozone/sefar_*.cc $port/ozone/sefar_*.h; do
  put "$f" "$CHROMIUM_SRC/ui/ozone/platform/sefar/${f##*/}"
done
mkdir -p "$CHROMIUM_SRC/ui/ozone/platform/sefar/mojom"
for f in $port/ozone/mojom/*; do
  put "$f" "$CHROMIUM_SRC/ui/ozone/platform/sefar/mojom/${f##*/}"
done
put $port/audio_manager_sefar.cc "$CHROMIUM_SRC/media/audio/audio_manager_sefar.cc"
put $port/child_process_launcher_helper_sefar.cc \
  "$CHROMIUM_SRC/content/browser/child_process_launcher_helper_sefar.cc"
mkdir -p "$CHROMIUM_SRC/components/services/sefar_pdf"
for f in $port/pdf/*; do put "$f" "$CHROMIUM_SRC/components/services/sefar_pdf/${f##*/}"; done
# PDF files run no scripts of their own here.
args="$CHROMIUM_SRC/out/headless/args.gn"
grep -q '^pdf_enable_v8' "$args" ||
  printf 'pdf_enable_v8 = false\npdf_enable_xfa = false\n' >> "$args"
# A changed argument would rebuild all of Chromium: say so before starting.
"$NINJA" -C "$CHROMIUM_SRC/out/headless" build.ninja > /dev/null
steps=$("$NINJA" -C "$CHROMIUM_SRC/out/headless" -n sefar-browser | sed -n 's|^\[[0-9]*/\([0-9]*\)\].*|\1|p' | tail -1)
echo "build-browser: ${steps:-0} steps"
if [ "${steps:-0}" -gt "${MOST_STEPS:-2000}" ]; then
  echo "build-browser: more than ${MOST_STEPS:-2000}; set MOST_STEPS to go on" >&2
  exit 1
fi
"$NINJA" -C "$CHROMIUM_SRC/out/headless" -j "${JOBS:-4}" sefar-browser
exec python3 scripts/build-sefar-webgl.py --page-raster -j "${JOBS:-4}"
