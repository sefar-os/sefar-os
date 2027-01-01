#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Assemble the initrd (ustar archive) from rootfs/ and the user programs.
set -euo pipefail
OUT="$1"; BIN_DIR="userspace/target/x86_64-unknown-none/release"
STAGE="build/initrd"
rm -rf "$STAGE"
mkdir -p "$STAGE/bin"
cp -R rootfs/. "$STAGE/"
# Python's compiled files (__pycache__) record the folder they were compiled
# in, which names this computer's home folder; CPython on Sefar OS compiles
# the sources again when they are missing (docs/home-path-plan.md).
find "$STAGE" -name __pycache__ -type d -prune -exec rm -rf {} +
# The wallpaper: assets/wallpaper.jpg as an uncompressed BMP the desktop
# can read (sips on macOS, ImageMagick elsewhere; without either the
# desktop draws its own scene).
mkdir -p "$STAGE/usr/share/sefar"
# Trusted roots for https: Mozilla's list as published by curl.se
# (assets/ca/cacert.pem; update with scripts/update-ca.sh).
mkdir -p "$STAGE/etc/ssl"
cp assets/ca/cacert.pem "$STAGE/etc/ssl/cert.pem"
# Only images for trials: WebGL pages draw with Sefar's own graphics, and with
# the graphics card (docs/webgl-card-plan.md, step D-4).
if [ "${SEFAR_WEBGL_CARD:-0}" = 1 ]; then
  echo 0x5EFA00000001 > "$STAGE/etc/webgl-device"
  echo 1 > "$STAGE/etc/webgl-card"
fi
# Trials only: what draws for the browser is a process of its own (step D-5).
if [ "${SEFAR_DRAW_APART:-0}" = 1 ]; then
  echo 1 > "$STAGE/etc/draw-apart"
fi
# Tests only (scripts/test-browser.py, "gone"): a service that ends the
# process a test names.
if [ "${SEFAR_TEST_END_TOLD:-0}" = 1 ]; then
  echo "end-told /bin/p3test   end-told" >> "$STAGE/etc/services"
fi
# Licence notices of what every image carries, in /usr/share/licenses
# (THIRD_PARTY.md lists each component). The Intel Wi-Fi firmware is inside
# the kernel; its licence asks for its notice with every copy. Mozilla's
# roots carry their own header in /etc/ssl/cert.pem.
L="$STAGE/usr/share/licenses"
mkdir -p "$L/sefar-os" "$L/spleen" "$L/intel-wifi-firmware" "$L/readex-pro"
cp LICENSE LICENSE-MIT LICENSE-APACHE LICENSING.md NOTICE TRADEMARK.md THIRD_PARTY.md "$L/sefar-os/"
if [ "${LOADER:-sefar}" = limine ]; then
  mkdir -p "$L/limine"
  cp build/limine/LICENSE "$L/limine/LICENSE"
fi
cp third_party/spleen/LICENSE "$L/spleen/LICENSE"
cp userspace/gui/fonts/OFL.txt "$L/readex-pro/OFL.txt"
cp assets/firmware/iwlwifi/LICENCE.iwlwifi_firmware assets/firmware/iwlwifi/README.md "$L/intel-wifi-firmware/"
# relibc and LLVM's C++ runtime are linked into the native C and C++
# programs (Sefar Browser among them), when their sources were fetched.
if [ -f build/ports/relibc/LICENSE ]; then
  mkdir -p "$L/relibc"
  cp build/ports/relibc/LICENSE "$L/relibc/LICENSE"
  cp build/ports/relibc/openlibm/LICENSE.md "$L/relibc/openlibm-LICENSE.md"
  cp build/ports/relibc/dlmalloc-rs/LICENSE-MIT "$L/relibc/dlmalloc-LICENSE-MIT"
  cp ports/relibc/CREDITS.txt "$L/relibc/CREDITS.txt" # scripts/relibc-credits.py
fi
for llvm in build/ports/llvm/llvm-project-*.src; do
  [ -d "$llvm" ] || continue
  mkdir -p "$L/llvm"
  for part in libcxx libcxxabi libunwind; do
    cp "$llvm/$part/LICENSE.TXT" "$L/llvm/$part-LICENSE.TXT"
  done
done
if command -v sips > /dev/null; then
  sips -s format bmp assets/wallpaper.jpg --out "$STAGE/usr/share/sefar/wallpaper.bmp" > /dev/null
elif command -v convert > /dev/null; then
  convert assets/wallpaper.jpg -type TrueColor "BMP3:$STAGE/usr/share/sefar/wallpaper.bmp"
fi
# Keep the paired wallpapers and lightweight gallery previews in the initrd.
for name in silk-light silk-dark tassili-light tassili-dark wallpaper; do
  src="assets/sefar/$name.png"
  dest="$STAGE/usr/share/sefar/$name"
  if [ "$name" = wallpaper ]; then src=assets/wallpaper.jpg; fi
  if command -v sips >/dev/null; then
    if [ "$name" != wallpaper ]; then
      sips -s format bmp "$src" --out "$dest.bmp" >/dev/null
    fi
    sips -Z 192 -s format bmp "$src" --out "$dest-small.bmp" >/dev/null
  elif command -v convert >/dev/null; then
    if [ "$name" != wallpaper ]; then
      convert "$src" -type TrueColor "BMP3:$dest.bmp"
    fi
    convert "$src" -thumbnail 192x192 -type TrueColor "BMP3:$dest-small.bmp"
  fi
done
for p in init sh hello upper fault desktop guitest ping ifconfig host http nc sbtest fuzz ai httpd login passwd aslr p3test install edit agent timesync lspci wifi wltest report sdkdemo app editor images calculator filejob; do
  cp "$BIN_DIR/$p" "$STAGE/bin/$p"
done
# Display drivers run as programs outside the kernel (docs/mkgi-plan.md),
# from their packages only.
# Packages signed with the Sefar OS key (docs/display-step-b-plan.md): the
# kernel starts only these, after checking the signature and the card.
# SIGNER and SYSTEM_KEY come from the Makefile.
mkdir -p "$STAGE/lib/drivers"
D=userspace/gfx/drivers
"$SIGNER" system-sign $D/bochs.toml "$BIN_DIR/bochsdrv" - "$SYSTEM_KEY" "$STAGE/lib/drivers/bochs.sr"
# A console-only QEMU fixture starts on firmware and installs the matching
# driver onto a new disk. Keep the default preview booting directly to Bochs.
if [ "${SEFAR_TEST_INSTALL_BOCHS:-0}" = 1 ]; then
  mkdir -p "$STAGE/share/drivers"
  mv "$STAGE/lib/drivers/bochs.sr" "$STAGE/share/drivers/bochs.sr"
fi
# Optional installable examples, outside init's auto-discovery path.
if [ "${SEFAR_GPU_EXAMPLE:-0}" = 1 ]; then
  mkdir -p "$STAGE/share/drivers"
  "$SIGNER" system-sign "$D/intel-gen7-gpu.toml" "$BIN_DIR/intelgen7" - "$SYSTEM_KEY" "$STAGE/share/drivers/intel-gen7-gpu.sr"
  "$SIGNER" system-sign "$D/intel-gen9.toml" "$BIN_DIR/intelgen9" - "$SYSTEM_KEY" "$STAGE/share/drivers/intel-gen9.sr"
fi
# For the kernel tests: p3test as a driver; one for a missing card; one
# signed by another key (a developer's), which the kernel must refuse.
mkdir -p "$STAGE/lib/drivers/tests"
"$SIGNER" system-sign $D/test-gfx.toml "$BIN_DIR/p3test" - "$SYSTEM_KEY" "$STAGE/lib/drivers/tests/gfx.sr"
"$SIGNER" system-sign $D/test-nocard.toml "$BIN_DIR/p3test" - "$SYSTEM_KEY" "$STAGE/lib/drivers/tests/nocard.sr"
OTHER="$(mktemp -d)/other.key"
"$SIGNER" system-sign $D/test-gfx.toml "$BIN_DIR/p3test" - "$OTHER" "$STAGE/lib/drivers/tests/otherkey.sr" > /dev/null
rm -rf "$(dirname "$OTHER")"
cp "$BIN_DIR/display" "$STAGE/bin/display"
# The sound service (docs/audio-plan.md, audio 2): signed like the display
# drivers; init asks the kernel to start it. `play` talks to it.
mkdir -p "$STAGE/lib/services"
"$SIGNER" system-sign userspace/audio/audio.toml "$BIN_DIR/audiosvc" - "$SYSTEM_KEY" "$STAGE/lib/services/audio.sr"
cp "$BIN_DIR/play" "$STAGE/bin/play"
cp "$BIN_DIR/record" "$STAGE/bin/record"
# Native C test programs on relibc (docs/c1-libc-plan.md), only in the
# test ISO (C_TESTS=1, built by scripts/build-c-tests.sh); `c-test` runs them.
if [ "${C_TESTS:-}" = 1 ] && [ -d build/c ]; then
  mkdir -p "$STAGE/lib/c-tests"
  for f in build/c/*; do
    case "$f" in *.o) ;; *) cp "$f" "$STAGE/lib/c-tests/" ;; esac
  done
fi
if [ "${SEFAR_DISPLAY_TEST:-}" = 1 ]; then
  cp "${CHROMIUM_SRC:-build/ports/chromium/full}/out/headless/sefar-display-test" "$STAGE/bin/"
fi
if [ "${SEFAR_HEADLESS_TEST:-}" = 1 ] || [ "${SEFAR_BROWSER:-}" = 1 ]; then
  src=${CHROMIUM_SRC:-build/ports/chromium/full}
  out="$src/out/headless"
  if [ "${SEFAR_HEADLESS_TEST:-}" = 1 ]; then
    cp "$out/headless_shell" "$STAGE/bin/sefar-browser"
    cp ports/chromium/tests/layout.html "$STAGE/bin/sefar-layout.html"
  else
    if [ "${SEFAR_WEBGL_PREVIEW:-}" = 1 ]; then
      cp build/sefar-webgl/{sefar-browser,vktest} "$STAGE/bin/"
      notices="$STAGE/usr/share/licenses/sefar-browser"
      mkdir -p "$notices"
      cp "$src/third_party/angle/LICENSE" "$notices/ANGLE"
      cp "$src/third_party/swiftshader/LICENSE.txt" "$notices/SwiftShader"
      cp "$src/third_party/vulkan_memory_allocator/LICENSE.txt" "$notices/VMA"
    else
      cp "$out/sefar-browser" "$STAGE/bin/"
    fi
    mkdir -p "$STAGE/bin/sefar-ui"
    python3 scripts/package-sefar-ui.py "$STAGE/bin/sefar-ui/index.html"
    cp ports/chromium/ui/{sefar.svg,icon.png,tassili.png,gpu.html,gpu.js,pdf.html,pdf.css,pdf.js} "$STAGE/bin/sefar-ui/"
  fi
  for data in icudtl.dat v8_context_snapshot.bin headless_lib_data.pak \
              headless_lib_strings.pak headless_command_resources.pak; do
    cp "$out/$data" "$STAGE/bin/"
  done
  notices="$STAGE/usr/share/licenses/sefar-browser"
  mkdir -p "$notices"
  cp ports/chromium/ui/ReadexPro.ttf "$STAGE/bin/"
  cp userspace/gui/fonts/OFL.txt "$notices/ReadexPro-OFL.txt"
  if [ -f "$src/LICENSE" ]; then
    cp "$src/LICENSE" "$notices/Chromium"
  else
    cp build/ports/chromium/components/LICENSE "$notices/Chromium"
  fi
  cp "$src/v8/LICENSE" "$notices/V8"
  cp "$src/third_party/icu/LICENSE" "$notices/ICU"
  # Every library compiled into the browser (Skia, Blink, FreeType, BoringSSL
  # and the rest, with the WebGL build's ANGLE and SwiftShader): regenerated
  # when the browser that is copied is newer than the list.
  browser="$out/sefar-browser"
  if [ "${SEFAR_WEBGL_PREVIEW:-}" = 1 ]; then browser=build/sefar-webgl/sefar-browser; fi
  if [ ! "$out/CREDITS.txt" -nt "$browser" ]; then
    CHROMIUM_SRC="$src" python3 scripts/chromium-credits.py "$out/CREDITS.txt"
  fi
  cp "$out/CREDITS.txt" "$notices/CREDITS.txt"
fi
if [ "${CHROMIUM_HTTP_TEST:-}" = 1 ]; then
  src=${CHROMIUM_SRC:-build/ports/chromium/full}
  mkdir -p "$STAGE/lib/c-tests"
  cp "$src/out/headless/sefar-http-test" "$STAGE/lib/c-tests/"
  cp "$src/out/headless/icudtl.dat" "$STAGE/bin/"
fi
if [ "${CHROMIUM_IPC_TEST:-}" = 1 ]; then
  mkdir -p "$STAGE/lib/c-tests"
  cp "${CHROMIUM_SRC:-build/ports/chromium/full}/out/headless/sefar-ipc-test" "$STAGE/lib/c-tests/"
fi
if [ "${CHROMIUM_RUNTIME_TEST:-}" = 1 ]; then
  mkdir -p "$STAGE/lib/c-tests"
  cp "${CHROMIUM_SRC:-build/ports/chromium/full}/out/headless/sefar-runtime-test" "$STAGE/lib/c-tests/"
fi
# Developer image only. V8 resolves both data files beside the executable.
if [ "${CHROMIUM_D8:-}" = 1 ]; then
  src=${CHROMIUM_SRC:-build/ports/chromium/full}
  cp "$src"/out/d8/{d8,snapshot_blob.bin,icudtl.dat} "$STAGE/bin/"
  notices="$STAGE/usr/share/licenses/d8"
  mkdir -p "$notices"
  cp "$src/v8/LICENSE" "$notices/V8"
  cp "$src/third_party/icu/LICENSE" "$notices/ICU"
  cp "$src/third_party/abseil-cpp/LICENSE" "$notices/Abseil"
fi
if [ "${CHROMIUM_URL:-}" = 1 ]; then
  cp build/ports/chromium/components/out/sefar/sefar-url "$STAGE/bin/"
  mkdir -p "$STAGE/usr/share/licenses/chromium"
  cp build/ports/chromium/components/LICENSE "$STAGE/usr/share/licenses/chromium/"
  cp build/ports/chromium/components/url/third_party/mozilla/url_parse.{cc,h} \
    "$STAGE/usr/share/licenses/chromium/"
fi
if [ "${NATIVE_ONLY:-}" != 1 ]; then
mkdir -p "$STAGE/etc/firefox-esr"
cp assets/firefox/sefar.js "$STAGE/etc/firefox-esr/sefar.js"
cp "$BIN_DIR/apt" "$BIN_DIR/firefox" "$STAGE/bin/"
# `firefox` or `firefox-esr` typed in bash: PATH (/usr/local/bin:/usr/bin:/bin)
# finds the launcher here before Debian's /usr/bin/firefox script, which
# would start Firefox without the settings it needs on Sefar OS.
mkdir -p "$STAGE/usr/local/bin"
ln -s /bin/firefox "$STAGE/usr/local/bin/firefox"
ln -s /bin/firefox "$STAGE/usr/local/bin/firefox-esr"
# Linux programs (C, static musl): built with musl-gcc, or with Zig's
# bundled musl (`zig cc`) on macOS. Sefar OS runs them unchanged.
# C keeps the source paths it is given (__FILE__ in assert messages): an
# absolute path in this checkout is written as sefar-os instead.
PREFIX_MAP="-ffile-prefix-map=$PWD=sefar-os"
if command -v musl-gcc > /dev/null; then
  LINUX_CC=(musl-gcc -static "$PREFIX_MAP")
  DYN_CC=(musl-gcc "$PREFIX_MAP")
elif command -v zig > /dev/null; then
  LINUX_CC=(zig cc -target x86_64-linux-musl -static "$PREFIX_MAP")
  DYN_CC=(zig cc -target x86_64-linux-musl "$PREFIX_MAP")
else
  echo "build-initrd: need musl-gcc or zig for userspace/linux/*.c" >&2; exit 1
fi
for src in userspace/linux/*.c; do
  "${LINUX_CC[@]}" -O2 -s -fno-pie -no-pie -o "$STAGE/bin/$(basename "$src" .c)" "$src"
done
# Dynamic linking: musl's loader as /lib/ld-musl-x86_64.so.1, and a test
# program (PIE) with a library linked at start-up and one for dlopen.
./scripts/fetch-ports.sh
./scripts/build-musl.sh
mkdir -p "$STAGE/lib"
cp build/ports/ld-musl-x86_64.so.1 "$STAGE/lib/"
DYN=userspace/linux-dyn
"${DYN_CC[@]}" -shared -fPIC -O2 -s -o "$STAGE/lib/libgreet.so" "$DYN/greet.c"
"${DYN_CC[@]}" -shared -fPIC -O2 -s -o "$STAGE/lib/libplug.so" "$DYN/plug.c"
"${DYN_CC[@]}" -dynamic -fPIE -pie -O2 -s -o "$STAGE/bin/linux-dyn" "$DYN/linux-dyn.c" \
  -L"$STAGE/lib" -lgreet
# Ported programs, unmodified upstream sources (scripts/fetch-ports.sh):
# Lua and the SQLite shell. Built once, then reused from build/ports.
P=build/ports
if [ ! -f "$P/lua" ]; then
  "${LINUX_CC[@]}" -O2 -s -fno-pie -no-pie -std=gnu99 -DLUA_USE_POSIX -o "$P/lua" \
    $(ls "$P"/lua-5.4.7/src/*.c | grep -v luac.c) -lm
fi
if [ ! -f "$P/sqlite3" ]; then
  S="$P/sqlite-amalgamation-3460100"
  # No threads (no clone yet) and no loadable extensions (static only).
  "${LINUX_CC[@]}" -O2 -s -fno-pie -no-pie -DSQLITE_THREADSAFE=0 -DSQLITE_OMIT_LOAD_EXTENSION \
    -DSQLITE_DQS=0 -o "$P/sqlite3" "$S/shell.c" "$S/sqlite3.c"
fi
./scripts/build-busybox.sh
./scripts/build-nginx.sh
./scripts/build-micropython.sh
./scripts/build-cpython.sh
./scripts/build-django.sh
cp "$P/lua" "$P/sqlite3" "$P/busybox" "$P/nginx" "$P/micropython" "$P/python3" "$STAGE/bin/"
cp "$P/python312.zip" "$STAGE/lib/"
# Where CPython looks for extension modules (all are built in): silences
# its "platform dependent libraries" warning.
mkdir -p "$STAGE/lib/python3.12/lib-dynload"
# Django and its dependencies (scripts/build-django.sh).
cp -R "$P/site-packages" "$STAGE/lib/python3.12/site-packages"
# Debian's glibc and bash (phase F, ADR 0034), when downloaded into
# build/debian/root: the libraries at Debian's own paths, so the programs
# run unchanged; /lib64/ld-linux-x86-64.so.2 stays a symbolic link.
# Not in git; the tests that use them skip without them.
D=build/debian/root
if [ -x "$D/bin/bash" ]; then
  mkdir -p "$STAGE/lib/x86_64-linux-gnu" "$STAGE/lib64"
  cp -a "$D/lib/x86_64-linux-gnu/." "$STAGE/lib/x86_64-linux-gnu/"
  cp -a "$D/lib64/." "$STAGE/lib64/"
  cp "$D/bin/bash" "$STAGE/bin/bash"
  # Terminal descriptions (ncurses-base): how to move the cursor, so that
  # bash's line editing works.
  if [ -d "$D/lib/terminfo" ]; then
    cp -a "$D/lib/terminfo" "$STAGE/lib/"
  fi
fi
# Debian's coreutils and their libraries, in /usr (as on a merged-/usr
# Debian): /bin keeps Sefar OS's own programs.
if [ -x "$D/bin/ls" ]; then
  mkdir -p "$STAGE/usr/bin" "$STAGE/usr/lib/x86_64-linux-gnu"
  cp -a "$D/usr/lib/x86_64-linux-gnu/." "$STAGE/usr/lib/x86_64-linux-gnu/"
  rm -rf "$STAGE/usr/lib/x86_64-linux-gnu/gconv"
  for f in "$D"/bin/* "$D"/usr/bin/*; do
    case "$(basename "$f")" in bash|rbash|bashbug|clear_console) continue ;; esac
    cp -a "$f" "$STAGE/usr/bin/"
  done
fi
# Debian's archive keys, for apt's signature check (gpgv).
if [ -d "$D/usr/share/keyrings" ]; then
  mkdir -p "$STAGE/usr/share"
  cp -a "$D/usr/share/keyrings" "$STAGE/usr/share/"
fi
# The Debian packages already in the image (apt does not install them
# again): every downloaded one except those of the test repository.
if [ -d build/debian/debs ]; then
  mkdir -p "$STAGE/usr/share/sefar"
  for f in build/debian/debs/*.deb; do
    b="$(basename "$f")"
    [ -e "$(find build/debian/repo -name "$b" -print -quit 2>/dev/null)" ] && continue
    echo "${b%%_*}"
  done | sort -u > "$STAGE/usr/share/sefar/base-packages"
fi
# A copy of Debian's signed index and three packages (jq and its
# libraries), for the test that apt checks and installs offline.
if [ -f build/debian/repo/dists/bookworm/InRelease ]; then
  mkdir -p "$STAGE/share/tests"
  cp -R build/debian/repo "$STAGE/share/tests/debian"
fi
# Keyboard layouts (xkb-data), which libxkbcommon reads when a Wayland
# program such as wev starts.
if [ -d "$D/usr/share/X11/xkb" ]; then
  mkdir -p "$STAGE/usr/share/X11"
  cp -a "$D/usr/share/X11/xkb" "$STAGE/usr/share/X11/"
fi
fi  # Linux applications and their dependencies
# An ext2 image made by e2fsprogs' own mke2fs (when the host has one), for
# the test that Sefar OS reads what Linux tools write.
if command -v mke2fs > /dev/null; then
  E2="$(mktemp -d)"
  mkdir -p "$E2/root/dir/sub" "$STAGE/share/tests"
  printf 'hello\n' > "$E2/root/hello.txt"
  ln -s hello.txt "$E2/root/link"
  ln -s "$(printf 'x%.0s' $(seq 80))" "$E2/root/longlink"
  printf 'deep\n' > "$E2/root/dir/sub/deep.txt"
  # 300000 bytes, byte i = i * 7 mod 251: crosses into the indirect blocks.
  python3 -I -c 'import sys; sys.stdout.buffer.write(bytes(i * 7 % 251 for i in range(300000)))' \
    > "$E2/root/dir/big.bin"
  MKE2FS_CONFIG=/dev/null mke2fs -q -t ext2 -b 1024 -O ^resize_inode,^dir_index,^ext_attr \
    -L SEFAR-DATA -d "$E2/root" "$STAGE/share/tests/ext2.img" 4096 2> /dev/null
  rm -rf "$E2"
fi
# For the installer (/bin/install): the loader's UEFI program and the boot menu
# of an installed system (desktop by default, a 3-second menu), laid out on
# the disk as on the ISO.
mkdir -p "$STAGE/share/install"
# The installed menu adds `installed` to each kernel command line: the
# desktop then offers no install and no welcome window.
install_entry=1
if [ "${BOOT_MENU:-}" = none ]; then
  case "${MODE:-desktop}" in server) install_entry=3 ;; console) install_entry=2 ;; esac
fi
sed -e "s/@TIMEOUT@/3/" -e "s/@DEFAULT@/$install_entry/" -e "s/^\( *cmdline: .*\)$/\1 installed/" \
  boot/limine.conf > "$STAGE/share/install/limine.conf"
# The way back when a display driver put on the disk leaves no picture.
cat >> "$STAGE/share/install/limine.conf" <<'MENU'

/Sefar OS Desktop (no display driver)
    protocol: limine
    path: boot():/boot/kernel
    module_path: boot():/boot/initrd.tar.gz
    cmdline: mode=desktop display=firmware installed
MENU
# The version of the system (SEFAR_VERSION: another one, for tests).
echo "${SEFAR_VERSION:-$(cat VERSION)}" > "$STAGE/share/install/version"
if [ "${LOADER:-sefar}" = sefar ]; then
  ./scripts/sefar-boot-conf.sh < "$STAGE/share/install/limine.conf" > "$STAGE/share/install/boot.conf"
  rm "$STAGE/share/install/limine.conf"
  cp build/sefar-boot.efi "$STAGE/share/install/BOOTX64.EFI"
else
  cp build/limine/BOOTX64.EFI "$STAGE/share/install/BOOTX64.EFI"
fi
# COPYFILE_DISABLE stops macOS tar from adding ._ metadata files. Every file
# is root's, so the archive does not name this computer's user (the kernel
# reads no owners).
COPYFILE_DISABLE=1 tar --format=ustar --owner=root:0 --group=root:0 -cf "$OUT" -C "$STAGE" .
echo "initrd: $OUT ($(wc -c < "$OUT" | tr -d ' ') bytes)"
