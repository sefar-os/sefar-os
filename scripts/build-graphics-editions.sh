#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Package the tested GGTT v3 desktop. Both images use the same native-only kernel.
set -euo pipefail
cd "$(dirname "$0")/.."
d=build/release061
mkdir -p "$d"
(cd build && shasum -a 256 -c sefar-ggtt-v3.sha256)
cmp build/ggttrows/root/boot/kernel build/ggttrows/kernel/x86_64-unknown-none/debug/kernel
for edition in server native; do
  work=$(mktemp -d "$d/$edition.XXXXXXXX")
  root="$work/root"
  stage="$work/stage"
  mkdir -p "$stage" "$root/boot/limine" "$root/EFI/BOOT"
  tar -xf build/ggttrows/initrd.tar -C "$stage"
  kernel=build/ggttrows/root/boot/kernel
  cmd="mode=desktop gpu=auto"
  case "$edition" in
    server)
      cmd=mode=server
      title=Server
      # Filter only the fresh staging directory.
      rm -rf "$stage"/bin/{desktop,ReadexPro.ttf,display,sefar-browser,sefar-ui,headless*.pak,icudtl.dat,v8_context_snapshot.bin,guitest,wltest,sdkdemo,vktest,play} "$stage"/lib/{services,drivers} "$stage"/share/{drivers,tests,django-demo} "$stage"/usr/share/{licenses/sefar-browser,sefar}
      ;;
    native) title="Desktop Native" ;;
  esac
  printf 'Sefar OS 0.61.0 %s (Graphics Update preview)\n' "$title" >> "$stage/etc/motd"
  cat > "$root/boot/limine/limine.conf" <<MENU
timeout: 0
default_entry: 1
serial: yes
/Sefar OS 0.61.0 $title
    protocol: limine
    path: boot():/boot/kernel
    module_path: boot():/boot/initrd.tar.gz
    cmdline: $cmd
MENU
  sed '/cmdline:/s/$/ installed/' "$root/boot/limine/limine.conf" > "$stage/share/install/limine.conf"
  cp "$kernel" "$root/boot/kernel"
  COPYFILE_DISABLE=1 tar --format=ustar --owner=root:0 --group=root:0 -cf - -C "$stage" . | gzip -2 -n > "$root/boot/initrd.tar.gz"
  cp build/limine/limine-uefi-cd.bin "$root/boot/limine/"
  cp build/limine/BOOTX64.EFI "$root/EFI/BOOT/"
  xorriso -as mkisofs -R -r -J --efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label "$root" -o "$work/raw.iso"
  name=sefar-os-0.61.0-$edition.iso
  python3 -I scripts/make-usb-disk.py --no-note "$work/raw.iso" "$work/$name" 64
  mv "$work/$name" "build/$name"
  (cd build && shasum -a 256 "$name" > "$name.sha256")
  echo "READY $name"
done
