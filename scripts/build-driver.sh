#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build a display driver as its own signed package, outside the system image
# (docs/intel-gpu-plan.md): `make driver DRIVER=intel-gen7` makes
# build/drivers/intel-gen7.sr, signed with the Sefar OS key (SYSTEM_KEY from
# the Makefile). A system built with that key installs it from a file
# (Files or `app install`) into /disk/drivers.
set -euo pipefail
name="${1:?usage: build-driver.sh NAME}"
manifest="userspace/gfx/drivers/$name.toml"
[ -f "$manifest" ] || { echo "build-driver: no $manifest" >&2; exit 1; }
bin="${name//-/}"
if [ "$name" = intel-gen7-gpu ]; then bin=intelgen7; fi
mkdir -p build/drivers
"$SIGNER" system-sign "$manifest" "userspace/target/x86_64-unknown-none/release/$bin" - \
  "$SYSTEM_KEY" "build/drivers/$name.sr"
echo "driver: build/drivers/$name.sr (key: $SYSTEM_KEY)"
