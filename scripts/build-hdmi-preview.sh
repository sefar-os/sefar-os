#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Reuse only the verified Native release payload, including the signed services.
set -euo pipefail
cd "$(dirname "$0")/.."
d=build/hdmi
mkdir -p "$d"
(cd build && shasum -a 256 -c sefar-os-0.61.0-native.iso.sha256)
(cd userspace && cargo build --release --offline -p audio -p desktop --bin play --bin desktop --target-dir ../build/hdmi/user)
(cd kernel && cargo build --offline --features native-only --target-dir ../build/hdmi/kernel)
work=$(mktemp -d "$d/preview.XXXXXXXX")
root="$work/root"
stage="$work/stage"
mkdir -p "$stage" "$root"
xorriso -osirrox on -indev build/sefar-os-0.61.0-native.iso -extract /boot "$root/boot" -extract /EFI "$root/EFI"
chmod -R u+w "$root"
tar -xzf "$root/boot/initrd.tar.gz" -C "$stage"
cp "$d/user/x86_64-unknown-none/release/desktop" "$stage/bin/desktop"
cp "$d/user/x86_64-unknown-none/release/play" "$stage/bin/play"
cp "$d/kernel/x86_64-unknown-none/debug/kernel" "$root/boot/kernel"
echo "HDMI audio v5 (2806/280b): Settings > Sound > Auto / Speakers / HDMI" >> "$stage/etc/motd"
COPYFILE_DISABLE=1 tar --format=ustar --owner=root:0 --group=root:0 -cf - -C "$stage" . | gzip -2 -n > "$root/boot/initrd.tar.gz"
xorriso -as mkisofs -R -r -J --efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label "$root" -o "$work/raw.iso"
name=sefar-hdmi-v5.iso
python3 -I scripts/make-usb-disk.py --no-note "$work/raw.iso" "$work/$name" 64
mv "$work/$name" "build/$name"
(cd build && shasum -a 256 "$name" > "$name.sha256")
