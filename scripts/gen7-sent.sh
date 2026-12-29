#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
#
# What the driver of the HD Graphics 4000 tells the card, as one number for
# each card of its tests, into the file $1. Code that is shared with another
# card's driver must leave these numbers as they were:
#
#   scripts/gen7-sent.sh build/gen7-sent.new && diff build/gen7-sent build/gen7-sent.new
#
# More arguments go to the test program: names of tests, to run only those.
set -eu
cd "$(dirname "$0")/.."
file=$1
shift
out=build/render-tests
mkdir -p "$out"
rm -f "$file"
rustc --edition=2024 -O --crate-type rlib --crate-name sefar_3d \
  crates/sefar-3d/src/lib.rs -o "$out/libsefar_3d.rlib"
SHADERS="$PWD/crates/sefar-3d/shaders" rustc --edition=2024 -O -C debug-assertions=on \
  --test userspace/gfx/src/gen7.rs --extern sefar_3d="$out/libsefar_3d.rlib" -o "$out/gen7-sent"
SEFAR_SENT="$PWD/$file" "$out/gen7-sent" "$@"
sort -o "$file" "$file"
