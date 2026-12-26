#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build V8 with the pinned host tools and the native Sefar sysroot.
set -euo pipefail
if [[ $(uname -s) == Darwin && ${SEFAR_CLT:-1} == 1 && -d /Library/Developer/CommandLineTools ]]; then
  export DEVELOPER_DIR=/Library/Developer/CommandLineTools
fi
root=$(cd "$(dirname "$0")/.." && pwd)
work="$root/build/ports/chromium"
src=${CHROMIUM_SRC:-"$work/full"}
export LLVM="$src/third_party/llvm-build/Release+Asserts/bin"
export SEFAR_SYSROOT=${SEFAR_SYSROOT:-"$root/build/sefar-sysroot"}
export PATH="$(dirname "${GN:-$work/gn}"):$PATH"
export SEFAR_D8=1
"$root/scripts/prepare-chromium.sh"
"$root/scripts/gn-sefar.sh" d8
ninja=("${NINJA:-$root/build/tools/cmake-venv/bin/ninja}" -C "$src/out/d8" -j "${JOBS:-3}")
# Surface target ABI problems before building the large host snapshot generator.
"${ninja[@]}" v8_libbase v8_libplatform icuuc icui18n boringssl
"${ninja[@]}" phony/v8/run_metagen obj/v8/src/d8/d8.d8.cc.o obj/v8/src/d8/d8.d8-posix.cc.o
exec "${ninja[@]}" d8
