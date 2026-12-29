#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Offline host-side rendering tests. Neither a display server nor an Intel
# device is needed. Run the native browser in Sefar for end-to-end coverage.
set -eu
cd "$(dirname "$0")/.."
out=build/render-tests
mkdir -p "$out"
rustc --edition=2024 --test userspace/desktop/src/blt.rs -o "$out/blt-binding"
"$out/blt-binding"
rustc --edition=2024 --test crates/sefar-gpu/src/lib.rs -o "$out/gpu-api"
"$out/gpu-api"
rustc --edition=2024 --test userspace/desktop/src/wayland/arabic.rs -o "$out/arabic"
"$out/arabic"
rustc --edition=2024 --test userspace/desktop/src/wayland/damage.rs -o "$out/damage"
"$out/damage"
# Where the time of drawing goes (docs/gpu-3d-plan.md, C5-1).
rustc --edition=2024 --test userspace/gui/src/timing.rs -o "$out/parts"
"$out/parts"
rustc --edition=2024 --test userspace/desktop/src/timing.rs -o "$out/timing"
"$out/timing"
rustc --edition=2024 --test kernel/src/iommu/vtd.rs -o "$out/vtd"
"$out/vtd"
rustc --edition=2024 -O --crate-type rlib --crate-name sefar_3d \
  crates/sefar-3d/src/lib.rs -o "$out/libsefar_3d.rlib"
SHADERS="$PWD/crates/sefar-3d/shaders" rustc --edition=2024 -O -C debug-assertions=on \
  --test userspace/gfx/src/gen7.rs --extern sefar_3d="$out/libsefar_3d.rlib" -o "$out/gen7"
"$out/gen7"
rustc --edition=2024 --test userspace/gfx/src/gen7_trace.rs -o "$out/gen7-trace"
"$out/gen7-trace"
rustc --edition=2024 --test userspace/gfx/src/gen7_notes.rs -o "$out/gen7-notes"
"$out/gen7-notes"
# Its model draws programs as the older card's does, whose own tests were
# just run.
SHADERS="$PWD/crates/sefar-3d/shaders" rustc --edition=2024 -O -C debug-assertions=on \
  --test userspace/gfx/src/gen9.rs --extern sefar_3d="$out/libsefar_3d.rlib" -o "$out/gen9"
"$out/gen9" --skip gen7::
"${CXX:-clang++}" -std=c++20 -Wall -Wextra -Werror \
  ports/chromium/ozone/sefar_display.cc ports/chromium/ozone/display_test.cc \
  -o "$out/display"
"$out/display"
"${CXX:-clang++}" -std=c++20 -Wall -Wextra -Werror \
  ports/chromium/tests/egl_probe_test.cc -o "$out/egl-probe"
"$out/egl-probe"
echo 'EGL preflight, invalid readback, missing symbols and cleanup passed'
"${CXX:-clang++}" -std=c++20 -Wall -Wextra -Werror \
  ports/chromium/tests/page_raster_test.cc -o "$out/page-raster"
"$out/page-raster"
echo 'Skia page tiling, borders, stride and fallback passed'
