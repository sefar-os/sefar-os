#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Assemble an isolated test image from a prepared signed audio baseline
# and the result of scripts/build-sefar-webgl.py --page-raster.
set -euo pipefail
cd "$(dirname "$0")/.."
d=build/gpu2
browser=${1:-build/sefar-webgl/sefar-browser}
test -s "$browser" && test -s build/sndcheck/initrd.tar || {
    echo "Need a prepared browser and build/sndcheck/initrd.tar" >&2
    exit 1
}
export MODE=desktop
(cd kernel && cargo build --offline --features native-only --target-dir ../build/gpu2/kernel)
(cd userspace && cargo build --offline --release --target-dir ../build/gpu2/userspace -p desktop -p init)
(cd userspace && cargo build --offline --release --target-dir ../build/gpu2/userspace -p gfx --bin display)
stage=$(mktemp -d "$d/stage.XXXXXXXX")
tar -xf build/sndcheck/initrd.tar -C "$stage"
cp "$d/userspace/x86_64-unknown-none/release/init" "$stage/bin/init"
cp "build/gpu2/userspace/x86_64-unknown-none/release/desktop" "$stage/bin/desktop"
cp "$d/userspace/x86_64-unknown-none/release/display" "$stage/bin/display"
cp "$browser" "$stage/bin/sefar-browser"
cp ports/chromium/ui/gpu.{html,js} "$stage/bin/sefar-ui/"
COPYFILE_DISABLE=1 tar --format=ustar --owner=root:0 --group=root:0 -cf "$d/initrd.tar" -C "$stage" .
sed 's@build/iso_root@build/gpu2/root@g;s@build/initrd.tar@build/gpu2/initrd.tar@g;s/gzip -9/gzip -2/' scripts/build-iso.sh > "$d/package.sh"
GPU_MANAGER_PREVIEW=1 AUDIO_ROUTE_PREVIEW=1 BOOT_MENU_TIMEOUT=10 bash "$d/package.sh" "build/gpu2/kernel/x86_64-unknown-none/debug/kernel" build/sefar-gpu2.iso
(cd build && shasum -a 256 sefar-gpu2.iso > sefar-gpu2.sha256)
