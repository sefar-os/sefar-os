#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MIT OR Apache-2.0
# Run from prepare-chromium.sh for the browser build only.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
src=${1:?Pass the Chromium source directory}
file="$src/headless/app/sefar_browser.cc"
if [[ -e "$file" ]]; then
  cmp -s "$here/sefar_browser.cc" "$file" || {
    echo "Local changes in $file, please merge before building" >&2
    exit 1
  }
else
  cp "$here/sefar_browser.cc" "$file"
fi
