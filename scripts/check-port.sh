#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Do our changes to Chromium fit a source tree? Changes nothing in it.
# Usage: check-port.sh TREE
# One line for each patch: "in" (already there), "fits", or "CONFLICT" with
# the files. Patches that change the same file are tried one by one on the
# tree as it is, so "CONFLICT" can also mean "needs the patch before it":
# try those by hand, in order.
set -euo pipefail
port=$(cd "$(dirname "$0")/../ports/chromium" && pwd)
cd "${1:?Pass the Chromium source tree}"
bad=0
for file in "$port"/0*.patch "$port"/full/*.patch; do
  if git apply --no-index --reverse --check "$file" 2> /dev/null; then
    echo "in        ${file##*/}"
  elif why=$(git apply --no-index --check "$file" 2>&1); then
    echo "fits      ${file##*/}"
  else
    bad=$((bad + 1))
    echo "CONFLICT  ${file##*/}: $(printf '%s\n' "$why" | sed -n 's/^error: patch failed: //p; s/^error: \(.*\): No such file.*/\1 is gone/p' | sort -u | tr '\n' ' ')"
  fi
done
echo "$bad to look at"
[ "$bad" = 0 ]
