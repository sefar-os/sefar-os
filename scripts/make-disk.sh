#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Create a 64 MiB FAT32 disk image with a couple of files written by the host.
set -euo pipefail
OUT="$1"
rm -f "$OUT"
mkfs.fat -F 32 -n SEFAR -C "$OUT" 65536 > /dev/null
TMP="$(mktemp -d)"
printf 'hello from the host\n' > "$TMP/host.txt"
printf 'This file has a long (VFAT) name.\n' > "$TMP/long.txt"
mcopy -i "$OUT" "$TMP/host.txt" ::/HOST.TXT
mcopy -i "$OUT" "$TMP/long.txt" "::/A long file name.txt"
rm -rf "$TMP"
echo "disk: $OUT"
