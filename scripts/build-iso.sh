#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build a UEFI-bootable ISO containing the boot loader and the kernel.
# LOADER=sefar (Sefar Boot, the default) or limine (the loader before it).
set -euo pipefail
KERNEL="$1"; ISO="$2"
ROOT="build/iso_root"
rm -rf "$ROOT"
mkdir -p "$ROOT/boot/limine" "$ROOT/EFI/BOOT"
cp "$KERNEL" "$ROOT/boot/kernel"
# The initrd goes in compressed (the kernel unpacks it while decompressing):
# less for the firmware and the loader to read and hold in memory at boot.
# Large programs are packed one by one after it and unpacked when they are
# opened (docs/native-demand.md); SEFAR_DEMAND_APPS=0: all of them at boot.
if [ "${SEFAR_DEMAND_APPS:-1}" = 1 ]; then
  python3 -I scripts/pack-demand.py --level "${ZIP:-3}" build/initrd "$ROOT/boot/initrd.tar.gz"
else
  gzip -9 -n -c build/initrd.tar > "$ROOT/boot/initrd.tar.gz"
fi
# Boot menu: MODE picks the default entry; BOOT_MENU_TIMEOUT (seconds) how
# long the menu waits (0 for tests).
case "${MODE:-desktop}" in
  desktop) DEFAULT=1 ;; console) DEFAULT=2 ;; server) DEFAULT=3 ;;
  *) echo "unknown MODE=${MODE} (desktop|console|server)" >&2; exit 1 ;;
esac
# BOOT_DEFAULT=N picks another entry (4: the desktop showing the boot log).
DEFAULT=${BOOT_DEFAULT:-$DEFAULT}
# CMDLINE_EXTRA="word ..." is added to every kernel command line (tests:
# `installed` makes the ISO behave as a system started from its disk).
sed -e "s/@TIMEOUT@/${BOOT_MENU_TIMEOUT:-3}/" -e "s/@DEFAULT@/$DEFAULT/" \
  -e "s/^\( *cmdline: .*\)$/\1${CMDLINE_EXTRA:+ $CMDLINE_EXTRA}/" \
  boot/limine.conf > "$ROOT/boot/limine/limine.conf"
# Optional preview entries, after the normal ones.
if [ "${AUDIO_ROUTE_PREVIEW:-0}" = 1 ]; then
  cat >> "$ROOT/boot/limine/limine.conf" <<'MENU'

/Sefar OS Console (direct 440 Hz boot tone)
    protocol: limine
    path: boot():/boot/kernel
    module_path: boot():/boot/initrd.tar.gz
    cmdline: mode=console audio-test=kernel

/Sefar OS Console (wired headphones only)
    protocol: limine
    path: boot():/boot/kernel
    module_path: boot():/boot/initrd.tar.gz
    cmdline: mode=console audio-output=headphones
MENU
fi
if [ "${GPU_MANAGER_PREVIEW:-0}" = 1 ]; then
  cat >> "$ROOT/boot/limine/limine.conf" <<'MENU'

/Sefar OS Desktop (GPU Manager v2 auto)
    protocol: limine
    path: boot():/boot/kernel
    module_path: boot():/boot/initrd.tar.gz
    cmdline: mode=desktop gpu=auto
MENU
fi
# REPO=dir (a Debian archive copy, e.g. build/debian/gtkrepo): Firefox's
# packages as a boot module (boot/repo.pkgs, a tar archive). The firmware
# reads it with the rest of the boot files; `install` puts it on the new
# disk as /disk/repo for an offline `apt --repo file:///disk/repo`.
if [ -n "${REPO:-}" ]; then
  # Every file is root's: the archive does not name this computer's user.
  COPYFILE_DISABLE=1 tar --format ustar --owner=root:0 --group=root:0 -C "$REPO" -cf "$ROOT/boot/repo.pkgs" dists pool
  sed -i '' -e 's|^\( *\)module_path: boot():/boot/initrd.tar.gz|&\
\1module_path: boot():/boot/repo.pkgs|' "$ROOT/boot/limine/limine.conf"
fi
case "${LOADER:-sefar}" in
  limine)
    EFI_IMAGE=boot/limine/limine-uefi-cd.bin
    cp build/limine/limine-uefi-cd.bin "$ROOT/boot/limine/"
    cp build/limine/BOOTX64.EFI "$ROOT/EFI/BOOT/" ;;
  sefar)
    # The same menu without Limine's own keys, and a small FAT image with
    # the loader: the only part of the ISO the firmware itself can read.
    EFI_IMAGE=boot/sefar/efi.img
    mkdir -p "$ROOT/boot/sefar"
    ./scripts/sefar-boot-conf.sh < "$ROOT/boot/limine/limine.conf" > "$ROOT/boot/sefar/boot.conf"
    rm -r "$ROOT/boot/limine"
    cp build/sefar-boot.efi "$ROOT/EFI/BOOT/BOOTX64.EFI"
    mformat -C -i "$ROOT/$EFI_IMAGE" -f 2880 -N 5EFA0001 ::
    mmd -i "$ROOT/$EFI_IMAGE" ::/EFI ::/EFI/BOOT
    mcopy -i "$ROOT/$EFI_IMAGE" build/sefar-boot.efi ::/EFI/BOOT/BOOTX64.EFI ;;
  *) echo "unknown LOADER=$LOADER (sefar|limine)" >&2; exit 1 ;;
esac
xorriso -as mkisofs -R -r -J \
  --efi-boot "$EFI_IMAGE" \
  -efi-boot-part --efi-boot-image --protective-msdos-label \
  "$ROOT" -o "$ISO.tmp" 2>/dev/null
# A ready save partition (FAT32, named SEFAR) after the ISO: written to a
# USB drive (dd, balenaEtcher, Rufus in DD mode), the system keeps files on
# it from the first start. As a CD it is not used.
python3 -I scripts/make-usb-disk.py --no-note "$ISO.tmp" "$ISO" "${SAVE_MIB:-64}" > /dev/null
rm -f "$ISO.tmp"
echo "ISO: $ISO"
