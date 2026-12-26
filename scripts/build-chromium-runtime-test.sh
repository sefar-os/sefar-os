#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
src=${CHROMIUM_SRC:-"$root/build/ports/chromium/full"}
export LLVM="$src/third_party/llvm-build/Release+Asserts/bin"
export SEFAR_SYSROOT=${SEFAR_SYSROOT:-"$root/build/sefar-sysroot"}
tests="$root/ports/chromium/tests"
cd "$src/out/headless"
rust=../../third_party/rust-toolchain/bin/rustc
"$rust" --edition=2024 -Zunstable-options --target=../../build/toolchain/sefar/x86_64-unknown-sefar.json \
  -Cpanic=abort --sysroot=local_rustc_sysroot -Copt-level=2 --crate-type=staticlib \
  "$tests/runtime.rs" -o libsefar_runtime_test.a
../../toolchain.sh cc -c "$tests/runtime.c" -o sefar_runtime_test.o
../../toolchain.sh link -o sefar-runtime-test sefar_runtime_test.o libsefar_runtime_test.a
