#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Read-only snapshots of a live session. NVIDIA figures are device-wide.
set -euo pipefail
samples=${1:-1}
[[ $samples =~ ^[1-9][0-9]*$ ]] || { echo "usage: $0 [positive sample count]" >&2; exit 2; }
kokectl outputs
kokectl output status
# Report the first NVIDIA KMS device separately from Vulkan capabilities.
if command -v modetest >/dev/null && planes=$(modetest -M nvidia-drm -p); then
  printf '%s\n' "$planes" | awk '
    /NVIDIA_BLOCK_LINEAR_2D/ {
      for (i = 2; i <= NF; i++) {
        if ($i ~ /COMPRESSION=[0-5]/) {
          split($i, fields, "COMPRESSION=")
          seen[$1, substr(fields[2], 1, 1)] = 1
        }
      }
    }
    END {
      for (pair in seen) {
        split(pair, keys, SUBSEP)
        print "NVIDIA KMS", keys[1], "compression=" keys[2]
      }
    }' | sort
fi
for ((i=0; i<samples; i++)); do
  if ((i)); then sleep 1; fi
  date --iso-8601=ns
  nvidia-smi --query-gpu=pci.bus_id,driver_version,memory.used,utilization.memory,utilization.gpu --format=csv
  kokectl debug census | awk '$1 ~ /^gpu[.]/ {print}'
  kokectl debug vrr | awk '/^[^ ]|counters:|cadence /'
  kokectl debug frames | awk '/^[^ ]|^  (starts:|cost classes:|total |render to submit|submit to DRM|abs flip target|flip interval)/'
done
