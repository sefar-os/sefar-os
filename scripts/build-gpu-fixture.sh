#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Isolated software fixture. Only included by build-hp-gpu.sh --lab.
set -euo pipefail
cd "$(dirname "$0")/.."
d=build/hp630
mkdir -p "$d/test-driver"
cat > "$d/test-driver/Cargo.toml" <<'TOML'
[workspace]
[package]
name = "fixture"
version = "0.1.0"
edition = "2024"
[dependencies]
libsefar = { path = "../../../userspace/libsefar" }
[[bin]]
name = "fixture"
path = "../../../scripts/test-gpu-service.rs"
[profile.release]
panic = "abort"
opt-level = "s"
TOML
(cd userspace && cargo build --manifest-path "../$d/test-driver/Cargo.toml" --release --offline)
tools/ssdk/target/release/ssdk system-sign userspace/gfx/drivers/test-gfx.toml \
    "$d/test-driver/target/x86_64-unknown-none/release/fixture" - "${SYSTEM_KEY:-build/dev-system.key}" "$d/fixture.sr"
