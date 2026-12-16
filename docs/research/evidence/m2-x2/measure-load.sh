#!/usr/bin/env bash
# Spike X2: round trips while every CPU is busy (one nice-0 busy loop per CPU, in the same cgroup).
set -euo pipefail
export LC_ALL=C
D=~/git/kokeWM/target/m2-x2/bin/x2-driver
APP=~/git/kokeWM/target/m2-x2/cs/Koke.Policy.Host/bin/Release/net10.0/Koke.Policy.Host
hogs=()
cleanup() { for p in "${hogs[@]}"; do kill "$p" 2>/dev/null || true; done; wait 2>/dev/null || true; }
trap cleanup EXIT
for _ in $(seq "$(nproc)"); do
  timeout 60 sh -c 'while :; do :; done' &
  hogs+=($!)
done
echo "== $(nproc) busy loops: ${hogs[*]}"; uptime
$D rtt --scenario manage --rounds 10000 --prime 3 -- $APP --warmup
$D rtt --scenario manage --rounds 1000 --gap-us 10000 --prime 3 -- $APP --warmup
$D startup --runs 10 -- $APP --warmup
uptime
