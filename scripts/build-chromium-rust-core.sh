#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Bootstrap no_std dependencies with Chromium's own rustc and library sources.
# These are target rlibs only. Host procedural macros keep the host sysroot.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
"$root/scripts/prepare-chromium.sh"
cd "${CHROMIUM_SRC:-$root/build/ports/chromium/full}"
rust=third_party/rust-toolchain
lib=$rust/lib/rustlib/src/rust/library
target=x86_64-unknown-sefar
out=$rust/lib/rustlib/$target/lib
mkdir -p "$out"
flags=(--edition 2024 -Zunstable-options --target "build/toolchain/sefar/$target.json"
       --crate-type rlib -Cpanic=abort -Copt-level=1)
"$rust/bin/rustc" "${flags[@]}" --crate-name core "$lib/core/src/lib.rs" \
  -o "$out/libcore.rlib"
"$rust/bin/rustc" "${flags[@]}" --crate-name compiler_builtins \
  --extern core="$out/libcore.rlib" --cfg 'feature="compiler-builtins"' \
  "$lib/compiler-builtins/compiler-builtins/src/lib.rs" -o "$out/libcompiler_builtins.rlib"
"$rust/bin/rustc" "${flags[@]}" --crate-name alloc \
  --extern core="$out/libcore.rlib" --extern compiler_builtins="$out/libcompiler_builtins.rlib" \
  "$lib/alloc/src/lib.rs" -o "$out/liballoc.rlib"
