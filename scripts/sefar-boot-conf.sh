#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# The boot menu for Sefar Boot (stdout) from the one for Limine (stdin):
# the same entries, without comments and the keys only Limine has.
set -euo pipefail
# BOOT_MENU=none: start the selected entry at once. The space bar
# while it loads starts it without a display driver (a driver put on the
# disk may leave no picture).
grep -vE '^ *(#|(protocol|serial|interface_[a-z_]+):)' | if [ "${BOOT_MENU:-}" = none ]; then
  awk '/^timeout:/ { print "timeout: 0"; next }
    /^default_entry:/ { selected=$2; print "default_entry: 1"; next }
    /^\// { n++ }
    n && n != selected { next }
    { print }
    n == selected && /^ *cmdline:/ {
      sub("cmdline:", "space_cmdline:")
      if (!sub(" gpu=auto", " display=firmware")) $0 = $0 " display=firmware"
      print
    }
    END { if (selected < 1 || selected > n) exit 1 }'
else
  cat
fi
