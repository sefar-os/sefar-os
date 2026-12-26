#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Boot test: kernel must print "Sefar OS booted" and exit QEMU with success.
set -uo pipefail
ISO="$1"; shift  # extra args go to QEMU (e.g. -m 4G)
LOG="build/test-boot.log"
TIMEOUT="${TIMEOUT:-60}"
./scripts/run-qemu.sh "$ISO" -display none \
  -device isa-debug-exit,iobase=0xf4,iosize=0x04 "$@" > "$LOG" 2>&1 &
PID=$!
( sleep "$TIMEOUT"; kill "$PID" 2>/dev/null ) & WATCH=$!
wait "$PID"; CODE=$?
kill "$WATCH" 2>/dev/null; wait "$WATCH" 2>/dev/null
cat "$LOG"
# isa-debug-exit: (0x10 << 1) | 1 = 33 means success.
if [ "$CODE" -eq 33 ] && grep -q "Sefar OS booted" "$LOG" && grep -q "all .* tests passed" "$LOG"; then
  echo "PASS: boot test $*"; exit 0
fi
echo "FAIL: boot test $* (qemu exit code $CODE)"; exit 1
