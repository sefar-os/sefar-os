#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Print a directory holding only the Linux kernel's user-space headers
# (linux/, asm/, asm-generic/, mtd/), made in $1 from the build machine's
# /usr/include. musl-gcc builds add it after musl's own headers: programs
# such as BusyBox need <linux/*.h>, but glibc's headers must not mix in.
set -euo pipefail
K="$1/linux-headers"
mkdir -p "$K"
for d in linux asm-generic mtd; do
  [ -d "/usr/include/$d" ] && ln -sfn "/usr/include/$d" "$K/$d"
done
for a in /usr/include/x86_64-linux-gnu/asm /usr/include/asm; do
  if [ -d "$a" ]; then ln -sfn "$a" "$K/asm"; break; fi
done
echo "$K"
