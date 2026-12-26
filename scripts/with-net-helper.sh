#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Run a command with the host network helper running; afterwards require
# that the guest's TCP server was reached through the forwarded port.
set -uo pipefail
# Pick a free host port for the forward (a fixed one can still be held by
# the previous run's sockets).
NET_FWD_PORT="${NET_FWD_PORT:-$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')}"
export NET_FWD_PORT
NET_HTTP_PORT="${NET_HTTP_PORT:-$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')}"
export NET_HTTP_PORT
LOG=build/net-helper.log
python3 -I scripts/net-helper.py --fwd > "$LOG" 2>&1 &
HELPER=$!
for _ in $(seq 50); do grep -q ready "$LOG" 2>/dev/null && break; sleep 0.1; done
"$@"; CODE=$?
sleep 1
kill "$HELPER" 2>/dev/null; wait "$HELPER" 2>/dev/null
if [ "$CODE" -eq 0 ]; then
  if grep -q FWD-ECHO-OK "$LOG"; then
    echo "PASS: host reached the guest TCP server through the forwarded port"
  else
    cat "$LOG"; echo "FAIL: forwarded-port echo"; CODE=1
  fi
fi
exit "$CODE"
