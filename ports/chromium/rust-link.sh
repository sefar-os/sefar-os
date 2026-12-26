#!/usr/bin/env bash
# rustc passes compiler driver options. Reuse the static Sefar link path.
set -euo pipefail
exec "$(dirname "$0")/toolchain.sh" link "$@"
