#!/bin/sh
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Settings' own rules, on this computer: the lines of system.cfg, addresses,
# and summer time in each city (userspace/desktop/src/machine.rs), and what
# a French keyboard types (layouts.rs).
set -e
cd "$(dirname "$0")/.."
mkdir -p build
for m in machine layouts; do
  printf 'extern crate alloc;\n#[path = "%s/userspace/desktop/src/%s.rs"]\nmod %s;\n' "$PWD" $m $m > build/$m-test.rs
  rustc --edition 2024 --test -A dead_code build/$m-test.rs -o build/$m-test
  build/$m-test --quiet
done
