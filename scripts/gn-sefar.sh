#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Configure an already populated Chromium tree. Never sync dependencies here.
set -euo pipefail
if [[ $(uname -s) == Darwin && ${SEFAR_CLT:-1} == 1 && -d /Library/Developer/CommandLineTools ]]; then
  export DEVELOPER_DIR=/Library/Developer/CommandLineTools
fi
root=$(cd "$(dirname "$0")/.." && pwd)
work="$root/build/ports/chromium"
cd "${CHROMIUM_SRC:-$work/full}"
gn=${GN:-"$work/gn"}
args='target_os="sefar" target_cpu="x64" is_debug=false is_component_build=false use_llvm_libatomic=false'
if [[ $(uname -s) == Darwin && ${SEFAR_CLT:-1} == 1 ]]; then
  # The system libc++ floating-point to_chars API requires macOS 13.3.
  args+=' mac_deployment_target="13.3" mac_min_system_version="13.3"'
  sdk=$(xcrun --sdk macosx --show-sdk-path)
  bin=$(dirname "$(xcrun --sdk macosx --find clang)")
  if [[ ${1:-chromium} != d8 ]]; then bin+=/; fi
  version=$(xcrun --sdk macosx --show-sdk-version)
  build=$(xcrun --sdk macosx --show-sdk-build-version)
  args+=" sefar_clt_sdk=\"$sdk\" sefar_clt_bin=\"$bin\" sefar_clt_version=\"$version\" sefar_clt_build=\"$build\""
fi
# The standalone V8 build has no Crubit dependency. Browser targets use
# Chromium's matching Rust compiler, support libraries, and bindings tools.
if [[ ${1:-chromium} == d8 ]]; then
  args+=' use_custom_libcxx=false use_custom_libcxx_for_host=false'
  args+=" rust_sysroot_absolute=\"$(rustc --print sysroot)\""
else
  # No Crashpad annotations or dynamically loaded GSSAPI on static Sefar.
  # Use the offscreen backend until the native compositor port is available.
  args+=' use_custom_libcxx=true use_custom_libcxx_for_host=true use_clang_modules=false enable_precompiled_headers=false'
  # Sefar uses Ozone headless by default. Host tools keep their own UI backend.
  args+=' dawn_use_swiftshader=false dawn_enable_vulkan=false angle_enable_vulkan=false'
  args+=' use_alsa=false use_pulseaudio=false'
  args+=' use_crash_key_stubs=true use_kerberos=false use_official_google_api_keys=false branding_file_path="//chrome/app/theme/sefar/BRANDING"'
fi
args+=' symbol_level=0 clang_use_chrome_plugins=false'
# PDF files run no scripts of their own.
args+=' pdf_enable_v8=false pdf_enable_xfa=false'
args+=" clang_base_path=\"$PWD/third_party/llvm-build/Release+Asserts\""
case ${1:-chromium} in
  headless) exec "$gn" gen out/headless --root-target=//sefar:browser --root-pattern=//sefar:browser --args="$args" ;;
  chromium) exec "$gn" gen out/sefar --root-target=//chrome:chrome --root-pattern=//chrome:chrome --args="$args" ;;
  d8)
    args+=' use_ozone=false'
    # Configure the engine alone, without loading unrelated Chrome test targets.
    args+=' v8_use_perfetto=false v8_enable_temporal_support=false'
    exec "$gn" gen out/d8 --root-target=//v8:d8 --root-pattern=//v8:d8 --args="$args" ;;
  *) echo "usage: $0 [chromium|headless|d8]" >&2; exit 2 ;;
esac
