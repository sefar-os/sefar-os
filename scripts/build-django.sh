#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Django 5.2.19 with its dependencies asgiref 3.13.0 and sqlparse 0.6.1
# (BSD-3-Clause; unmodified wheels from PyPI, pinned in fetch-ports.sh),
# prepared for /lib/python3.12/site-packages: build/ports/site-packages.
#
# - Translations: English and Arabic are kept (the others are 20 MB).
# - Code is compiled to .pyc with Python 3.12 next to where the .py was
#   (sourceless, like the standard library); templates, static files and
#   the remaining translations stay as they are.
# Used by build-initrd.sh.
set -euo pipefail
OUT="build/ports/site-packages"
[ -d "$OUT" ] && exit 0
HOSTPY="${PYTHON312:-$(command -v python3.12 || echo "$HOME/.local/bin/python3.12")}"
TMP=$(mktemp -d /tmp/sefar-django.XXXXXX)
trap 'rm -rf "$TMP"' EXIT
S="$TMP/site"
for w in django-5.2.19 asgiref-3.13.0 sqlparse-0.6.1; do
  unzip -q "build/ports/$w-py3-none-any.whl" -d "$S"
done
find "$S" -type d -name locale | while read -r loc; do
  find "$loc" -mindepth 1 -maxdepth 1 -type d ! -name en ! -name ar -exec rm -rf {} +
done
"$HOSTPY" -I -m compileall -q -b -j0 -s "$S" -p /lib/python3.12/site-packages "$S" > /dev/null
find "$S" -name '*.py' -delete
find "$S" -name __pycache__ -type d -prune -exec rm -rf {} +
mv "$S" "$OUT"
echo "django: $OUT ($(du -sk "$OUT" | cut -f1) KiB)"
