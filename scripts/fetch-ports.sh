#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Download the third-party C programs Sefar OS runs as Linux programs, into
# build/ports, and check them against pinned SHA-256 sums. Already present
# and correct files are not downloaded again.
set -euo pipefail
DIR=build/ports
mkdir -p "$DIR"
# fetch file url sha256 [mirror-url ...]: the first source whose download
# has the pinned checksum wins (some sites answer automated clients, such as
# CI machines, with a different page).
fetch() {
  local name="$1" url="$2" sum="$3"; shift 3
  local f="$DIR/$name"
  if [ -f "$f" ] && [ "$(shasum -a 256 "$f" | cut -d' ' -f1)" = "$sum" ]; then return; fi
  local got=""
  for u in "$url" "$@"; do
    if curl -fsSL --retry 3 -o "$f.part" "$u"; then
      got="$(shasum -a 256 "$f.part" | cut -d' ' -f1)"
      if [ "$got" = "$sum" ]; then mv "$f.part" "$f"; return; fi
      echo "fetch-ports: $name from $u: checksum mismatch ($got), trying the next source" >&2
    fi
  done
  rm -f "$f.part"
  echo "fetch-ports: $name: no source gave the pinned file" >&2
  exit 1
}
# Lua 5.4.7 (MIT license), SQLite 3.46.1 amalgamation (public domain).
fetch lua-5.4.7.tar.gz https://lua.org/ftp/lua-5.4.7.tar.gz \
  9fbf5e28ef86c69858f6d3d34eccc32e911c1a28b4120ff3e84aaa70cfbf1e30
fetch sqlite-amalgamation-3460100.zip https://www.sqlite.org/2024/sqlite-amalgamation-3460100.zip \
  77823cb110929c2bcb0f5d48e4833b5c59a8a6e40cdea3936b99e199dbbe5784
# BusyBox 1.36.1 (GPL-2.0): built by scripts/build-busybox.sh.
fetch busybox-1.36.1.tar.bz2 https://busybox.net/downloads/busybox-1.36.1.tar.bz2 \
  b8cc24c9574d809e7279c3be349795c5d5ceb6fdf19ca709f80cde50e47de314
# nginx 1.26.2 (BSD-2-Clause): built by scripts/build-nginx.sh.
fetch nginx-1.26.2.tar.gz https://nginx.org/download/nginx-1.26.2.tar.gz \
  627fe086209bba80a2853a0add9d958d7ebbdffa1a8467a5784c9a6b4f03d738
# MicroPython 1.24.1 (MIT): built by scripts/build-micropython.sh.
fetch micropython-1.24.1.tar.xz https://micropython.org/resources/source/micropython-1.24.1.tar.xz \
  5d624a0b23389134d963b204601db9bc4ca57bfb615d13f13592bc2b5b494c03
# CPython 3.12.14 (PSF-2.0): built by scripts/build-cpython.sh.
fetch Python-3.12.14.tar.xz https://www.python.org/ftp/python/3.12.14/Python-3.12.14.tar.xz \
  5c8462af5790baf43a321a1559dbe0db06d1be4300fb85fb53c40060668e548a
# musl 1.2.5 (MIT): its shared library is the dynamic loader
# (scripts/build-musl.sh).
fetch musl-1.2.5.tar.gz https://musl.libc.org/releases/musl-1.2.5.tar.gz \
  a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4
# Django 5.2.19, asgiref 3.13.0, sqlparse 0.6.1 (BSD-3-Clause), wheels
# from PyPI: prepared by scripts/build-django.sh.
PYPI=https://files.pythonhosted.org/packages
fetch django-5.2.19-py3-none-any.whl \
  $PYPI/3c/fb/65b4e897d1268288a46457493d9aec6541be8be08e0093a93cc101c03ab2/django-5.2.19-py3-none-any.whl \
  5965d974a5218a2b68a11dd1276434707f23886525c23f0598eccedaf4f4ca00
fetch asgiref-3.13.0-py3-none-any.whl \
  $PYPI/2e/b0/ec211e1f7966247cb6469158d856bac9aa4c2fe13621bd6a352e4f850453/asgiref-3.13.0-py3-none-any.whl \
  f9596a2434512686473d50f96ff6207fbba49ae1a785dfac614df4aeb085674d
fetch sqlparse-0.6.1-py3-none-any.whl \
  $PYPI/df/ff/2fee788e82e75be8f210c65c5d103bf44c880e3769c884652a4cd911b8ba/sqlparse-0.6.1-py3-none-any.whl \
  3be5a72d04c873d690d7c6dedd33d6fae2ef82759881ceec02fc2efd0cba564f
# zlib 1.3.1 (zlib license): built into CPython (scripts/build-cpython.sh).
fetch zlib-1.3.1.tar.gz https://zlib.net/fossils/zlib-1.3.1.tar.gz \
  9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23 \
  https://github.com/madler/zlib/releases/download/v1.3.1/zlib-1.3.1.tar.gz
[ -d "$DIR/lua-5.4.7" ] || tar -xzf "$DIR/lua-5.4.7.tar.gz" -C "$DIR"
[ -d "$DIR/sqlite-amalgamation-3460100" ] || (cd "$DIR" && unzip -q sqlite-amalgamation-3460100.zip)
