#!/bin/sh
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# The glass of the desktop, tested on the host (userspace/gui/src/glass.rs).
set -e
mkdir -p build/glass
rustc --edition 2024 -A dead_code --test scripts/test-glass.rs -o build/glass/test
build/glass/test -q
