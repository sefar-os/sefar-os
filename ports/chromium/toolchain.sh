#!/usr/bin/env bash
set -euo pipefail
LLVM=${LLVM:-/opt/homebrew/opt/llvm/bin}
SYS=${SEFAR_SYSROOT:?Set SEFAR_SYSROOT to the Sefar sysroot}
mode=$1
shift
case "$mode" in
  cc|cxx|asm)
    flags=(-target x86_64-unknown-sefar -D__sefar__ -nostdinc
           -isystem "$SYS/include" -isystem "$("$LLVM/clang" -print-resource-dir)/include"
           -ffunction-sections -fdata-sections -fno-stack-protector -O2)
    if [ "$mode" = cxx ]; then
      # Chromium's in-tree C++ headers must precede relibc's C headers.
      if [[ " $* " == *" -nostdinc++ "* ]]; then
        exec "$LLVM/clang++" -std=c++23 -fno-exceptions -fno-rtti \
          -target x86_64-unknown-sefar -D__sefar__ -nostdinc "$@" \
          -isystem "$SYS/include" -isystem "$("$LLVM/clang" -print-resource-dir)/include"
      fi
      exec "$LLVM/clang++" -std=c++23 -fno-exceptions -fno-rtti \
        -isystem "$SYS/include/c++/v1" "${flags[@]}" "$@"
    fi
    exec "$LLVM/clang" "${flags[@]}" "$@" ;;
  alink)
    archive=$1
    shift
    "$LLVM/llvm-ar" rcs "$archive.tmp" "$@"
    mv "$archive.tmp" "$archive" ;;
  link|shared)
    lib=$SYS/lib
    linker=(zig ld.lld)
    if [[ -x "$LLVM/ld.lld" ]]; then
      linker=("$LLVM/ld.lld")
    fi
    # GN emits Clang driver options. Pass only linker arguments to ELF LLD.
    cxx=("$lib/libc++.a" "$lib/libc++abi.a")
    args=()
    for arg in "$@"; do
      case "$arg" in
        -nostdlib++) cxx=() ;;
        -Werror) args+=(--fatal-warnings) ;;
        --target=x86_64-unknown-sefar|-no-canonical-prefixes|-fuse-ld=lld|-m64|-nodefaultlibs|-nostartfiles) ;;
        -Wl,*) IFS=, read -r -a parts <<< "${arg#-Wl,}"
               args+=("${parts[@]}") ;;
        *) args+=("$arg") ;;
      esac
    done
    if [[ "$mode" == shared ]]; then
      exec "${linker[@]}" -shared -L"$lib" --gc-sections "${args[@]}"
    fi
    if [[ -n "${SEFAR_LINK_MAP:-}" && "$1" == -o ]]; then
      args+=("-Map=$2.map")
    fi
    exec "${linker[@]}" -L"$lib" -static -no-pie --gc-sections --eh-frame-hdr -s \
      "$lib/crt0.o" "$lib/crti.o" "${args[@]}" ${cxx[@]+"${cxx[@]}"} \
      "$lib/libunwind.a" "$lib/libc.a" "$lib/libm.a" "$lib/crtn.o" ;;
  *) exit 2 ;;
esac
