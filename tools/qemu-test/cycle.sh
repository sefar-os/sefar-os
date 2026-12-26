#!/bin/bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# One open -> Google News -> close cycle of Sefar Browser in your own QEMU,
# with free memory written to the serial log through /dev/console.
#
# usage: cycle.sh MONITOR_SOCKET SERIAL_LOG OUT_DIR N
#   MONITOR_SOCKET  the QEMU started with -monitor unix:PATH,server,nowait
#   SERIAL_LOG      the file given to -serial file:PATH
#   OUT_DIR         where screenshots go (nN-news.png, nN-fail.png)
#   N               the cycle number, used in markers and file names
#
# The clicks assume a 1280x800 desktop as in the images of 2026-12-19, with
# the welcome window closed ("Try Sefar OS") and a terminal window open near
# (400,300): Applications (364,756), the Sefar Browser tile (440,593), the
# News tile on the new tab page (688,443), the terminal in the dock while the
# browser is open (455,756), the browser's close button (120,63).
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
SOCK=$1
LOG=$2
OUT=$3
n=$4

D() { python3 -I "$HERE/drive.py" "$SOCK" "$@"; }

mem() { # $1 = marker word
  D "at:400,300" click "type:echo $1 > /dev/console" key:ret wait:1 \
    "type:cat /proc/sefar-mem > /dev/console" key:ret wait:2
}

O=$(stat -f %z "$LOG")
date "+cycle $n launch: %H:%M:%S"
D "at:364,756" click wait:3 "at:440,593" click
ok=0
for _ in $(seq 1 90); do
  tail -c +"$((O + 1))" "$LOG" | grep -a -q 'Sefar UI first paint' && { ok=1; break; }
  sleep 2
done
[ $ok = 1 ] || { echo "cycle $n: browser UI did not paint"; D "shot:$OUT/n$n-fail.png"; exit 1; }
date "+cycle $n UI painted: %H:%M:%S"
sleep 8
D "at:688,443" click wait:75 "shot:$OUT/n$n-news.png"
date "+cycle $n news shot: %H:%M:%S"
D "at:455,756" click wait:5
mem "run-$n"
D "at:120,63" click wait:25
mem "closed-$n"
tail -c +"$((O + 1))" "$LOG" | tr '\r' '\n' \
  | grep -a -E 'Sefar (command|tab)|^(run|closed)-|memory:|file mappings|sefar-browser [0-9]|out of memory' \
  | grep -a -v 'ev_root_ca' | cut -c1-150
