#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# After `make test`: the disk image must be consistent and contain what the
# kernel tests wrote (proves the data really reached the disk).
set -euo pipefail
IMG="$1"
fsck.fat -n "$IMG" > build/fsck.log 2>&1 || { cat build/fsck.log; echo "FAIL: fsck.fat"; exit 1; }
want_persist="persistent data from Sefar OS"
got="$(mtype -i "$IMG" ::/PERSIST.TXT)"
[ "$got" = "$want_persist" ] || { echo "FAIL: PERSIST.TXT = '$got'"; exit 1; }
got="$(mtype -i "$IMG" ::/SH.TXT)"
[ "$got" = "written by the shell" ] || { echo "FAIL: SH.TXT = '$got'"; exit 1; }
got="$(mtype -i "$IMG" ::/agents/assistant/note.txt)"
[ "$got" = "hello from ai" ] || { echo "FAIL: agents/assistant/note.txt = '$got'"; exit 1; }
# Long (VFAT) names created by Sefar OS, read back by the host.
got="$(mtype -i "$IMG" ::/MyNotes.txt)"
[ "$got" = "long names work" ] || { echo "FAIL: MyNotes.txt = '$got'"; exit 1; }
mdir -i "$IMG" ::/ | grep -q "A rather long note written by Sefar OS (phase 4).txt" \
  || { mdir -i "$IMG" ::/; echo "FAIL: long name missing in the host listing"; exit 1; }
# Renamed and moved by the OS: found under the new names only. fsck.fat
# above also checked the moved folder's `..`, which must name its new parent.
got="$(mtype -i "$IMG" "::/moved/inner/deep.txt")"
[ "$got" = "moved with its folder" ] || { echo "FAIL: moved/inner/deep.txt = '$got'"; exit 1; }
got="$(mtype -i "$IMG" "::/Renamed File.txt")"
[ "$got" = "renamed by Sefar OS" ] || { echo "FAIL: Renamed File.txt = '$got'"; exit 1; }
for gone in ::/rn-src.txt ::/tomove; do
  if mdir -i "$IMG" "$gone" > /dev/null 2>&1; then echo "FAIL: $gone is still there"; exit 1; fi
done
# A SQLite database written by the (unmodified, musl) SQLite shell on
# Sefar OS, read by the host's own sqlite3.
if command -v sqlite3 > /dev/null; then
  T="$(mktemp -d)"
  mcopy -i "$IMG" "::/sqlite test.db" "$T/t.db"
  got="$(sqlite3 "$T/t.db" "PRAGMA integrity_check; SELECT count(*) || ' ' || (SELECT name FROM users WHERE uid = 1000) FROM users;" | tr '\n' ' ')"
  rm -rf "$T"
  [ "$got" = "ok 4003 ALICE " ] || { echo "FAIL: host sqlite3 read '$got'"; exit 1; }
fi
audit="$(mtype -i "$IMG" ::/AUDIT.LOG)"
for want in "user approved" "user declined" "deny delete"; do
  grep -q "$want" <<<"$audit" || { echo "FAIL: audit.log lacks '$want'"; exit 1; }
done
# Files written by the OS carry the real (UTC) date from the RTC.
today="$(date -u +%Y-%m-%d)"
mdir -i "$IMG" ::/PERSIST.TXT | grep -q "$today" || { mdir -i "$IMG" ::/PERSIST.TXT; echo "FAIL: PERSIST.TXT not dated $today"; exit 1; }
echo "PASS: disk image consistent (fsck.fat) and contains files written by the OS"
