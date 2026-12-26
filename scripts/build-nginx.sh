#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Build nginx 1.26.2 (unmodified C sources, BSD-2-Clause) as a static
# Linux/musl program: build/ports/nginx. Used by build-initrd.sh.
#
# nginx's configure compiles small test programs and *runs* them, which a
# cross build cannot do. In the temporary copy only, two configure scripts
# are adjusted: a test that compiles counts as found, type sizes come from
# the x86-64 Linux table, and value tests (sys_nerr, absent in musl) count
# as not found. The C sources are not touched.
#
# Modules that need libraries or temporary directories we do not ship
# (PCRE, zlib, proxying and CGI-style gateways) are left out.
set -euo pipefail
OUT="build/ports/nginx"
SRC="$PWD/build/ports/nginx-1.26.2.tar.gz"
[ -f "$OUT" ] && exit 0
TMP=$(mktemp -d /tmp/sefar-nginx.XXXXXX)
trap 'rm -rf "$TMP"' EXIT
tar -xzf "$SRC" -C "$TMP"
cd "$TMP/nginx-1.26.2"

if command -v musl-gcc > /dev/null; then
  KH="$("$OLDPWD/scripts/linux-headers.sh" "$TMP")"
  # Some musl packages (Ubuntu's) lack <crypt.h>; musl's libc has crypt_r.
  if ! echo '#include <crypt.h>' | musl-gcc -E -x c - > /dev/null 2>&1; then
    cat > "$KH/crypt.h" << 'H'
#include <unistd.h>
struct crypt_data { int initialized; char __buf[256]; };
char *crypt_r(const char *, const char *, struct crypt_data *);
H
  fi
  CC="musl-gcc -idirafter $KH"
elif command -v zig > /dev/null; then
  cat > "$TMP/zcc" <<'EOF'
#!/usr/bin/env bash
exec zig cc -target x86_64-linux-musl "$@"
EOF
  chmod +x "$TMP/zcc"
  CC="$TMP/zcc"
else
  echo "build-nginx: need musl-gcc or zig" >&2
  exit 1
fi

# Cross-build configure (see the header).
sed -i.bak 's|^    ngx_size=`$NGX_AUTOTEST`|    ngx_size=`case "$ngx_type" in int\|sig_atomic_t) echo 4;; *) echo 8;; esac`|' auto/types/sizeof
awk '
  /case "\$ngx_feature_run" in/ { mode = 1 }
  mode && /^        yes\)/   { which = "yes" }
  mode && /^        value\)/ { which = "value" }
  mode && /^        bug\)/   { which = "bug" }
  /if \/bin\/sh -c \$NGX_AUTOTEST/ {
    if (which == "yes") sub(/if \/bin\/sh -c \$NGX_AUTOTEST >> \$NGX_AUTOCONF_ERR 2>&1; then/, "if true; then")
    else if (which == "value") sub(/if \/bin\/sh -c \$NGX_AUTOTEST >> \$NGX_AUTOCONF_ERR 2>&1; then/, "if false; then")
    else if (which == "bug") sub(/if \/bin\/sh -c \$NGX_AUTOTEST >> \$NGX_AUTOCONF_ERR 2>&1; then/, "if true; then")
  }
  { print }
' auto/feature > auto/feature.new && mv auto/feature.new auto/feature

./configure --crossbuild=Linux::x86_64 --with-cc="$CC" \
  --with-cc-opt="-O2 -Wno-sign-compare" --with-ld-opt="-static -s" \
  --prefix=/tmp/nginx --conf-path=/etc/nginx/nginx.conf \
  --error-log-path=/tmp/nginx-error.log --http-log-path=/tmp/nginx-access.log \
  --pid-path=/tmp/nginx.pid --lock-path=/tmp/nginx.lock \
  --http-client-body-temp-path=/tmp/nginx-body \
  --with-poll_module --without-http_rewrite_module --without-http_gzip_module \
  --without-http_proxy_module --without-http_fastcgi_module --without-http_uwsgi_module \
  --without-http_scgi_module --without-http_grpc_module --without-http_memcached_module \
  --without-http_upstream_hash_module --without-http_upstream_ip_hash_module \
  --without-http_upstream_least_conn_module --without-http_upstream_random_module \
  --without-http_upstream_keepalive_module --without-http_upstream_zone_module \
  > "$TMP/configure.log" 2>&1 || { tail -30 "$TMP/configure.log" >&2; exit 1; }
make -j"$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)" > "$TMP/build.log" 2>&1 \
  || { grep -E "error:" "$TMP/build.log" | head -30 >&2; exit 1; }
cd - > /dev/null
cp "$TMP/nginx-1.26.2/objs/nginx" "$OUT"
echo "nginx: $OUT ($(wc -c < "$OUT" | tr -d ' ') bytes)"
