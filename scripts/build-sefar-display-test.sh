#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
src=${CHROMIUM_SRC:-"$root/build/ports/chromium/full"}
export LLVM="$src/third_party/llvm-build/Release+Asserts/bin"
export SEFAR_SYSROOT=${SEFAR_SYSROOT:-"$root/build/sefar-sysroot"}
cd "$src/out/headless"
../../toolchain.sh cxx -c "$root/ports/chromium/tests/display.cc" -o sefar-display-client.o
../../toolchain.sh cxx -c "$root/ports/chromium/ozone/sefar_display.cc" -o sefar-display-wire.o
../../toolchain.sh link -o sefar-display-test sefar-display-client.o sefar-display-wire.o
