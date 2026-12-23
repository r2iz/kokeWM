#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Sum a bounded interval of KOKEWM_LOG=info,koke_gpu::transfers=trace.
# Input is a plain, non-ANSI log of one session on stdin.
set -euo pipefail
if [[ ! ${1:-} =~ ^[0-9]+([.][0-9]+)?$ ]] || ! awk -v s="$1" 'BEGIN {exit !(s > 0)}'; then
  echo "usage: $0 elapsed-seconds < interval.log" >&2
  exit 2
fi
LC_ALL=C awk -v seconds="$1" '
  /GPU submission/ {
    up = down = -1
    for (i=1; i<=NF; i++) {
      if ($i ~ /^upload_bytes=[0-9]+$/) up = substr($i,14) + 0
      if ($i ~ /^readback_bytes=[0-9]+$/) down = substr($i,16) + 0
    }
    if (up >= 0 && down >= 0) {
      submissions++
      upload += up
      readback += down
    }
  }
  END {
    if (!submissions) { print "no transfer records" > "/dev/stderr"; exit 1 }
    printf "%d submissions, %.3f seconds\n", submissions, seconds
    printf "upload %.0f bytes (%.3f MB/s)\n", upload, upload / seconds / 1000000
    printf "readback %.0f bytes (%.3f MB/s)\n", readback, readback / seconds / 1000000
  }'
