#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# A USB image for trying a display driver's engine on a real computer
# (docs/gpu-generic-plan.md): four starts, from "changes nothing" to the
# new engine. BROWSER_ISO=file: also Sefar Browser, taken from an earlier
# image of ours. Output: build/sefar-gpu-trial.iso, or with HP=1 (UHD
# Graphics 630, no engine in the kernel to compare with):
# build/sefar-hp-trial.iso
# INSTALL=1: the ordinary system for any computer instead, with the usual
# boot menu and no Intel driver in it (build/sefar-install.iso). Its drivers
# are the separate files in build/drivers, installed later from a USB drive
# (scripts/test-driver-usb.py; INSTALL=test: no driver for QEMU either).
# With Sefar Boot; LOADER=limine: with the older one. BOOT_MENU=none:
# and no menu. MIC_TONE=1 (tests only): 440 Hz in place of the microphone.
# NAME: the output's name. SYSTEM_KEY=file (with INSTALL=1, Sefar Boot): also
# build/NAME.update, the same version for an installed system to open
# (docs/system-update-plan.md). Needs the SDK's ssdk (make sdk).
set -euo pipefail
cd "$(dirname "$0")/.."
example=1
if [ -n "${INSTALL:-}" ]; then example=0; fi
NATIVE_ONLY=1 SEFAR_GPU_EXAMPLE=$example make iso "FEATURES=native-only${MIC_TONE:+,mic-tone}" ISO=build/gpu-trial-base.iso
name=sefar-gpu-trial
if [ "${HP:-0}" = 1 ]; then name=sefar-hp-trial; fi
case "${INSTALL:-}" in 1) name=sefar-install ;; test) name=sefar-install-test ;; esac
name=${NAME:-$name}
work=$(mktemp -d build/gpu-trial.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
cp -R build/iso_root "$work/root"
# The initrd from the stage: its large programs one by one after the rest
# (docs/native-demand.md), then each read back and compared.
pack() {
  rm -f "$work/root/boot/initrd.tar.gz"
  python3 -I scripts/pack-demand.py --level "${ZIP:-6}" "$work/stage" "$work/root/boot/initrd.tar.gz"
  python3 -I scripts/test-demand.py "$work/root/boot/initrd.tar.gz" "$work/stage"
}
if [ "${INSTALL:-}" = test ]; then
  mkdir -p "$work/stage" build/drivers
  cp -R build/initrd/. "$work/stage/"
  mv "$work/stage/lib/drivers/bochs.sr" build/drivers/bochs.sr
  pack
elif [ -n "${BROWSER_ISO:-}" ]; then
  mkdir "$work/old" "$work/stage"
  xorriso -osirrox on -indev "$BROWSER_ISO" -extract /boot/initrd.tar.gz "$work/old.tar.gz" 2> /dev/null
  chmod u+w "$work/old.tar.gz"
  tar -xzf "$work/old.tar.gz" -C "$work/old"
  if [ ! -f "$work/old/bin/sefar-browser" ]; then
    echo "$BROWSER_ISO packs the browser apart: name an image older than 0.68.0" >&2; exit 1
  fi
  cp -R build/initrd/. "$work/stage/"
  for f in ReadexPro.ttf headless_command_resources.pak headless_lib_data.pak headless_lib_strings.pak \
    icudtl.dat sefar-browser sefar-ui v8_context_snapshot.bin; do
    cp -R "$work/old/bin/$f" "$work/stage/bin/"
  done
  cp -R "$work/old/usr/share/licenses/sefar-browser" "$work/stage/usr/share/licenses/"
  # NEW_BROWSER=1: the program from scripts/build-browser.sh and the toolbar
  # of this checkout, with the older image's data files and notices.
  if [ "${NEW_BROWSER:-0}" = 1 ]; then
    cp build/browser/sefar-browser "$work/stage/bin/"
    # Its own list of notices, when scripts/chromium-credits.py wrote one.
    if [ -f build/browser/CREDITS.txt ]; then
      cp build/browser/CREDITS.txt "$work/stage/usr/share/licenses/sefar-browser/"
    fi
    python3 scripts/package-sefar-ui.py "$work/stage/bin/sefar-ui/index.html"
    cp ports/chromium/ui/{sefar.svg,icon.png,tassili.png,gpu.html,gpu.js,pdf.html,pdf.css,pdf.js} "$work/stage/bin/sefar-ui/"
  fi
  find "$work/stage" -name .DS_Store -delete
  # No display driver at all, not even the one for QEMU's card.
  # Nor the drivers of the tests: people's systems get nothing that is
  # signed with the system's key for a test only.
  # TEST_DRIVER=1: with them, for QEMU only.
  if [ "${INSTALL:-}" = 1 ] && [ "${TEST_DRIVER:-0}" != 1 ]; then rm -rf "$work/stage"/lib/drivers/*; fi
  pack
fi
if [ -z "${INSTALL:-}" ]; then
entry() {
  printf '\n/%s\n    protocol: limine\n    path: boot():/boot/kernel\n    module_path: boot():/boot/initrd.tar.gz\n    cmdline: %s\n' "$1" "$2"
}
{
  printf 'timeout: no\ndefault_entry: 1\nserial: yes\n'
  entry "1 - Check only (changes nothing)" "mode=desktop gpu=auto gpu-engine=look"
  entry "2 - New: engine in the driver" "mode=desktop gpu=auto"
  entry "Safe: no graphics driver" "mode=desktop display=firmware"
} > "$work/root/boot/limine/limine.conf"
fi
efi=boot/limine/limine-uefi-cd.bin
if [ "${LOADER:-sefar}" = sefar ]; then efi=boot/sefar/efi.img; fi
xorriso -as mkisofs -R -r -J --efi-boot "$efi" -efi-boot-part \
  --efi-boot-image --protective-msdos-label "$work/root" -o "$work/raw.iso" 2> /dev/null
python3 -I scripts/make-usb-disk.py --no-note "$work/raw.iso" "build/$name.iso" 64
(cd build && shasum -a 256 "$name.iso" | tee "$name.iso.sha256")
if [ "${INSTALL:-}" = 1 ] && [ "${LOADER:-sefar}" = sefar ] && [ -n "${SYSTEM_KEY:-}" ]; then
  # From the image's own files, so both ways install the same bytes.
  mkdir "$work/info"
  tar -xzf "$work/root/boot/initrd.tar.gz" -C "$work/info" ./share/install
  loader=$(sed -n 's/^pub const VERSION: u32 = \([0-9]*\);.*/\1/p' crates/boot-info/src/lib.rs)
  build/sefar-sdk/bin/ssdk system-update "$(cat "$work/info/share/install/version")" "$loader" \
    "$work/info/share/install/boot.conf" "$work/root/boot/kernel" "$work/root/boot/initrd.tar.gz" \
    "$SYSTEM_KEY" "build/$name.update"
fi
