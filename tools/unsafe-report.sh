#!/usr/bin/env bash
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
# Research metric (blueprint §16 Q1): where does the kernel need `unsafe`?
# Counts unsafe blocks / fns / impls / trait impls per file and in total,
# plus code lines, so the ratio can be tracked over time.
set -euo pipefail
cd "$(dirname "$0")/../kernel/src"
printf "%-36s %6s %6s %6s\n" FILE LINES UNSAFE PER-KLOC
total_l=0; total_u=0
while IFS= read -r f; do
  l=$(grep -cv '^\s*\(//\|$\)' "$f" || true)
  u=$( (grep -o 'unsafe \(fn\|impl\|extern\|{\)' "$f" || true) | wc -l | tr -d ' ')
  total_l=$((total_l + l)); total_u=$((total_u + u))
  if [ "$u" -gt 0 ]; then printf "%-36s %6d %6d %6.1f\n" "$f" "$l" "$u" "$(echo "$u*1000/$l" | bc -l)"; fi
done < <(find . -name '*.rs' | sort)
printf "%-36s %6d %6d %6.1f\n" TOTAL "$total_l" "$total_u" "$(echo "$total_u*1000/$total_l" | bc -l)"
