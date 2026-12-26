#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Fetch the Debian files the image carries (they are not in git):
#   build/debian/root   Debian 12 packages unpacked: glibc, bash, coreutils,
#                       gpgv and Debian's keys (for apt), wayland-utils, wev...
#   build/debian/debs   the .deb files themselves
#   build/debian/repo   a signed index and three packages (jq), for the test
#                       in which apt installs offline
# Checked as apt checks them: the InRelease signature with gpgv and
# Debian's archive keys, then the SHA-256 of the index and of every
# package. Linux only (dpkg-deb, gpgv); used by the Firefox workflow.
# Usage: scripts/fetch-debian.sh   (MIRROR, KEYRING to override)
set -euo pipefail
MIRROR="${MIRROR:-https://deb.debian.org/debian}"
KEYRING="${KEYRING:-/usr/share/keyrings/debian-archive-keyring.gpg}"
SUITE=bookworm
BASE=(bash coreutils debian-archive-keyring gpgv libacl1 libattr1 libbz2-1.0 libc6
      libdrm2 libffi8 libgcrypt20 libgmp10 libgpg-error0 liblzma5 libpcre2-8-0
      libselinux1 libtinfo6 libwayland-client0 libxkbcommon0 ncurses-base tar
      wayland-utils wev xkb-data xz-utils zlib1g)
TEST_REPO=(jq libjq1 libonig5)

D=build/debian
TMP="$D/fetch"
rm -rf "$TMP" "$D/root" "$D/debs" "$D/repo"
mkdir -p "$TMP" "$D/root" "$D/debs"

curl -fsSL --retry 3 -o "$TMP/InRelease" "$MIRROR/dists/$SUITE/InRelease"
# As apt decides: at least one good signature from a key in the keyring,
# and no bad one. Signatures by keys the keyring lacks (a newer release's
# key on an older host) are ignored; gpgv alone fails on those.
gpgv --keyring "$KEYRING" --status-fd 3 --output "$TMP/Release" "$TMP/InRelease" \
  3>"$TMP/gpgv.status" || true
if ! grep -q '^\[GNUPG:\] VALIDSIG ' "$TMP/gpgv.status" \
   || grep -q '^\[GNUPG:\] BADSIG ' "$TMP/gpgv.status"; then
  echo "fetch-debian: InRelease signature not valid" >&2; exit 1
fi
# The index's SHA-256, from the signed part only.
want="$(awk '/^SHA256:/{s=1;next} /^[^ ]/{s=0} s && $3=="main/binary-amd64/Packages.xz"{print $1}' "$TMP/Release")"
[ -n "$want" ] || { echo "fetch-debian: no Packages.xz in InRelease" >&2; exit 1; }
curl -fsSL --retry 3 -o "$TMP/Packages.xz" "$MIRROR/dists/$SUITE/main/binary-amd64/Packages.xz"
echo "$want  $TMP/Packages.xz" | sha256sum -c --quiet
xz -dc "$TMP/Packages.xz" > "$TMP/Packages"

# Filename and SHA256 of package $1 in the index.
lookup() {
  awk -v p="$1" '
    /^Package: /{name=$2} /^Filename: /{file=$2} /^SHA256: /{sum=$2}
    /^$/{ if (name==p) { print file, sum; exit } name="" }' "$TMP/Packages"
}
fetch() { # name -> path of the checked .deb
  local file sum
  read -r file sum < <(lookup "$1") || { echo "fetch-debian: $1 not in $SUITE" >&2; exit 1; }
  local out="$D/debs/$(basename "$file")"
  curl -fsSL --retry 3 -o "$out" "$MIRROR/$file"
  echo "$sum  $out" | sha256sum -c --quiet
  echo "$file"
}

for p in "${BASE[@]}"; do
  f="$(fetch "$p")"
  dpkg-deb -x "$D/debs/$(basename "$f")" "$D/root"
done
# Debian 12 is not merged-/usr inside the packages: /lib64 holds the loader.
[ -e "$D/root/lib64/ld-linux-x86-64.so.2" ] || { echo "fetch-debian: no loader in root" >&2; exit 1; }

mkdir -p "$D/repo/dists/$SUITE/main/binary-amd64"
cp "$TMP/InRelease" "$D/repo/dists/$SUITE/"
cp "$TMP/Packages.xz" "$D/repo/dists/$SUITE/main/binary-amd64/"
for p in "${TEST_REPO[@]}"; do
  f="$(fetch "$p")"
  mkdir -p "$D/repo/$(dirname "$f")"
  cp "$D/debs/$(basename "$f")" "$D/repo/$f"
done
rm -rf "$TMP"
echo "fetch-debian: ${#BASE[@]} packages in $D/root, ${#TEST_REPO[@]} in $D/repo"
