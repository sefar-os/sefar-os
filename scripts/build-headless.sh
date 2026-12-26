#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build headless_shell with the pinned host tools and the native Sefar sysroot.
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
# Dawn invokes its pinned Go compiler to generate Tint sources.
export GOCACHE="$work/go-cache" GOPATH="$work/go-work" GOTOOLCHAIN=local
unset SEFAR_D8
"$root/scripts/prepare-chromium.sh"
"$root/scripts/gn-sefar.sh" headless
exec "${NINJA:-$root/build/tools/cmake-venv/bin/ninja}" -C "$src/out/headless" -j "${JOBS:-3}" "${1:-headless_shell}"
