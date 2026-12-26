#!/bin/sh
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Refresh assets/ca/cacert.pem (Mozilla's trusted roots, extracted by curl)
# and check it against the SHA-256 curl.se publishes next to it.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
curl -sSfL https://curl.se/ca/cacert.pem -o "$tmp/cacert.pem"
want=$(curl -sSfL https://curl.se/ca/cacert.pem.sha256 | cut -d' ' -f1)
got=$(shasum -a 256 "$tmp/cacert.pem" | cut -d' ' -f1)
[ "$want" = "$got" ] || { echo "update-ca: checksum mismatch" >&2; exit 1; }
mv "$tmp/cacert.pem" assets/ca/cacert.pem
grep -m1 "as of:" assets/ca/cacert.pem
