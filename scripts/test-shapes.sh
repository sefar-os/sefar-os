#!/bin/sh
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# The shapes and shadows of the desktop, tested on the host
# (userspace/gui/src/shapes.rs).
set -e
mkdir -p build/shapes
rustc --edition 2024 -O -C debug-assertions=on -A dead_code --test scripts/test-shapes.rs -o build/shapes/test
build/shapes/test -q
