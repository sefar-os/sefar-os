#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Keep the signed display packages and the native HDMI payload intact.
# The separate --lab image substitutes an instrumented QEMU-only service.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  '') name=sefar-hp-gpu-manager.iso ;;
  --lab) name=sefar-gpu-service-lab.iso ;;
  *) echo "usage: $0 [--lab]" >&2; exit 2 ;;
esac
d=build/hp630
mkdir -p "$d"
(cd build && shasum -a 256 -c sefar-hdmi-v5.iso.sha256)
work=$(mktemp -d "$d/image.XXXXXXXX")
echo "$work" > "$d/$name.work"
root="$work/root"
stage="$work/stage"
mkdir -p "$stage" "$root"
# Verify package contents against the kernel's public key before assembly.
verify_package() {
  python3 -I - "$work" "$1" <<'PY'
from pathlib import Path
import sys
out, package = map(Path,sys.argv[1:])
data, key = package.read_bytes(), Path('build/system.pub').read_bytes()
if len(key) != 32 or data[:8] != b'SEFARAP1' or data[-96:-64] != key:
    raise SystemExit(f'Unexpected system key or format in {package}')
(out/'public.der').write_bytes(bytes.fromhex('302a300506032b6570032100')+key)
(out/'package.bin').write_bytes(data[:-64])
(out/'signature.bin').write_bytes(data[-64:])
PY
  openssl pkeyutl -verify -pubin -keyform DER -inkey "$work/public.der" -rawin \
    -in "$work/package.bin" -sigfile "$work/signature.bin"
}
verify_package build/drivers/intel-gen9.sr
(cd kernel && cargo build --offline --features native-only --target-dir ../build/hp630/kernel)
(cd userspace && cargo build --release --offline -p init -p gfx -p desktop --bin init --bin display --bin desktop --target-dir ../build/hp630/user)
xorriso -osirrox on -indev build/sefar-hdmi-v5.iso -extract /boot "$root/boot" -extract /EFI "$root/EFI"
chmod -R u+w "$root"
tar -xzf "$root/boot/initrd.tar.gz" -C "$stage"
grep -q 'cmdline: mode=desktop gpu=auto' "$root/boot/limine/limine.conf"
grep -q 'cmdline: mode=desktop gpu=auto installed' "$stage/share/install/limine.conf"
for binary in init display desktop; do
  cp "$d/user/x86_64-unknown-none/release/$binary" "$stage/bin/$binary"
done
cp "$d/kernel/x86_64-unknown-none/debug/kernel" "$root/boot/kernel"
cp build/drivers/intel-gen9.sr "$stage/share/drivers/intel-gen9.sr"
cmp build/drivers/intel-gen9.sr "$stage/share/drivers/intel-gen9.sr"
if [ "${1:-}" = --lab ]; then
  bash scripts/build-gpu-fixture.sh
  verify_package "$d/fixture.sr"
  cp "$d/fixture.sr" "$stage/lib/drivers/bochs.sr"
  cp "$stage/lib/drivers/tests/otherkey.sr" "$stage/lib/drivers/00-untrusted.sr"
fi
COPYFILE_DISABLE=1 tar --format=ustar --owner=root:0 --group=root:0 -cf - -C "$stage" . | gzip -2 -n > "$root/boot/initrd.tar.gz"
xorriso -as mkisofs -R -r -J --efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label "$root" -o "$work/raw.iso"
python3 -I scripts/make-usb-disk.py --no-note "$work/raw.iso" "$work/$name" 64
mv "$work/$name" "build/$name"
(cd build && shasum -a 256 "$name" > "$name.sha256" && shasum -a 256 -c "$name.sha256")
