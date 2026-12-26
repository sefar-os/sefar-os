#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Compile the programs of crates/*/shaders (GLSL) to SPIR-V with
# Khronos' own compiler and checker. The results are kept in the sources,
# so that a normal build needs neither. GLSLC: its path, by default the one
# in the Android NDK. `check` compares instead of writing.
set -euo pipefail
cd "$(dirname "$0")/.."
glslc=${GLSLC:-$(ls -d "$HOME"/Library/Android/sdk/ndk/*/shader-tools/darwin-x86_64/glslc 2>/dev/null | tail -1)}
[ -x "$glslc" ] || { echo "build-shaders: no glslc; set GLSLC" >&2; exit 1; }
tools=$(dirname "$glslc")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for f in crates/*/shaders/*.vert crates/*/shaders/*.frag; do
  # Twice: as written, and after the optimiser, which writes other steps.
  for kind in O0 O; do
    out=$(basename "$f").$kind.spv
    "$glslc" --target-env=vulkan1.0 -$kind "$f" -o "$work/$out"
    "$tools/spirv-val" --target-env vulkan1.0 "$work/$out"
    if [ "${1:-}" = check ]; then
      cmp "$work/$out" "$(dirname "$f")/$out"
    else
      cp "$work/$out" "$(dirname "$f")/$out"
    fi
  done
done
echo "build-shaders: done"
