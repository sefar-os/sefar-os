#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Boot the ISO in QEMU with OVMF (UEFI). Extra args are passed to QEMU.
# ISO "none": no CD, the firmware boots from a disk (an installed system).
set -euo pipefail
ISO="$1"; shift
find_ovmf() {
  for f in "${OVMF_CODE:-}" \
    /opt/homebrew/share/qemu/edk2-x86_64-code.fd \
    /usr/local/share/qemu/edk2-x86_64-code.fd \
    /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd /usr/share/ovmf/OVMF.fd \
    /usr/share/qemu/edk2-x86_64-code.fd; do
    [ -n "$f" ] && [ -f "$f" ] && { echo "$f"; return; }
  done
  echo "OVMF firmware not found; set OVMF_CODE" >&2; exit 1
}
# OVMF_VARS=FILE: a writable store for firmware variables (boot entries),
# kept in FILE across runs; made from the firmware's template when missing.
VARS_ARGS=()
if [ -n "${OVMF_VARS:-}" ]; then
  if [ ! -f "$OVMF_VARS" ]; then
    code="$(find_ovmf)"; dir="$(dirname "$code")"
    for t in "$dir/edk2-i386-vars.fd" "${code/CODE/VARS}"; do
      [ "$t" != "$code" ] && [ -f "$t" ] && { cp "$t" "$OVMF_VARS"; break; }
    done
    [ -f "$OVMF_VARS" ] || { echo "no OVMF variable store template next to $code" >&2; exit 1; }
  fi
  VARS_ARGS=(-drive "if=pflash,format=raw,file=$OVMF_VARS")
fi
DISK_ARGS=()
if [ -n "${DISK:-}" ]; then
  DISK_ARGS=(-drive "file=$DISK,format=raw,if=none,id=disk0"
             -device virtio-blk-pci,drive=disk0,disable-legacy=off)
fi
# NET=1: virtio-net on QEMU user networking (guest 10.0.2.15, host = 10.0.2.2).
# NET_OPTS adds -netdev user options, e.g. net=192.168.76.0/24,dhcpstart=...
# Host port $NET_FWD_PORT (default 5555) forwards to guest TCP port 7, and
# $NET_HTTP_PORT (default 8080) to guest port 80 (httpd: http://localhost:8080).
NET_ARGS=()
if [ -n "${NET:-}" ]; then
  NET_ARGS=(-netdev "user,id=net0${NET_OPTS:+,$NET_OPTS},hostfwd=tcp:127.0.0.1:${NET_FWD_PORT:-5555}-:7,hostfwd=tcp:127.0.0.1:${NET_HTTP_PORT:-8080}-:80"
            -device "${NIC_DEVICE:-virtio-net-pci,disable-legacy=off},netdev=net0,romfile=")
fi
# HW=1: extra "real hardware" devices for driver tests: NVMe and SATA disks
# (blank images in build/), more devices are added as drivers arrive.
HW_ARGS=()
if [ -n "${HW:-}" ]; then
  for img in nvme sata; do
    [ -f "build/$img.img" ] || dd if=/dev/zero of="build/$img.img" bs=1048576 count=16 2>/dev/null
  done
  HW_ARGS=(-drive file=build/nvme.img,format=raw,if=none,id=nvm -device nvme,serial=sefar01,drive=nvm
           -drive file=build/sata.img,format=raw,if=none,id=sata -device ide-hd,drive=sata,bus=ide.1
           -netdev user,id=net1 -device e1000,netdev=net1,romfile=
           -netdev user,id=net2 -device e1000e,netdev=net2,romfile=)
fi
SERIAL_ARGS=(-serial stdio)
RAW_TTY=""
if [ "${MODE:-}" = server ] && [ -z "${NO_SERVER_TTY:-}" ]; then
  # Headless: no window; the serial port is this terminal (with QEMU's
  # monitor muxed in: Ctrl+A then X quits, Ctrl+A then C is the monitor).
  SERIAL_ARGS=(-serial mon:stdio -display none)
  if [ -t 0 ]; then
    RAW_TTY="$(stty -g)"
    echo "Sefar OS server mode: the shell runs in this terminal. Quit QEMU with Ctrl+A then X."
    stty raw -echo
  fi
fi
CDROM=()
if [ "$ISO" != none ]; then CDROM=(-cdrom "$ISO"); fi
# ACCEL=kvm: run on the host's processor (Linux with /dev/kvm, e.g. the
# GitHub runners), many times faster than QEMU translating every
# instruction. Without it, the portable "max" CPU in software.
CPU_ARGS=(-cpu max)
if [ "${ACCEL:-}" = kvm ]; then CPU_ARGS=(-accel kvm -cpu host); fi
ARGS=(
  -machine q35 "${CPU_ARGS[@]}" -m 256M
  -drive "if=pflash,format=raw,readonly=on,file=$(find_ovmf)"
  ${VARS_ARGS[@]+"${VARS_ARGS[@]}"}
  ${CDROM[@]+"${CDROM[@]}"}
  "${SERIAL_ARGS[@]}" -no-reboot
  ${DISK_ARGS[@]+"${DISK_ARGS[@]}"}
  ${NET_ARGS[@]+"${NET_ARGS[@]}"}
  ${HW_ARGS[@]+"${HW_ARGS[@]}"}
  "$@"
)
if [ -n "$RAW_TTY" ]; then
  # Not exec: restore the terminal afterwards, whatever happens.
  set +e
  qemu-system-x86_64 "${ARGS[@]}"
  CODE=$?
  stty "$RAW_TTY"
  echo
  exit "$CODE"
fi
exec qemu-system-x86_64 "${ARGS[@]}"
