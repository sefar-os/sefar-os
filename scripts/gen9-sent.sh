#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
#
# As gen7-sent.sh, for the driver of the UHD Graphics 630. Copies, the
# pointer and the size of the picture have worked on a real card: what they
# send must stay as it is whatever is added.
#
#   scripts/gen9-sent.sh build/gen9-sent.new && diff build/gen9-sent build/gen9-sent.new
set -eu
cd "$(dirname "$0")/.."
file=$1
shift
out=build/render-tests
mkdir -p "$out"
rm -f "$file"
rustc --edition=2024 -O --crate-type rlib --crate-name sefar_3d \
  crates/sefar-3d/src/lib.rs -o "$out/libsefar_3d-gen9.rlib"
SHADERS="$PWD/crates/sefar-3d/shaders" rustc --edition=2024 -O -C debug-assertions=on \
  --test userspace/gfx/src/gen9.rs --extern sefar_3d="$out/libsefar_3d-gen9.rlib" -o "$out/gen9-sent"
# The other card's model comes along as part of this one's; its own tests are
# those of gen7-sent.sh.
SEFAR_SENT="$PWD/$file" "$out/gen9-sent" --skip gen7:: "$@" || failed=1
sort -o "$file" "$file"
exit "${failed:-0}"
