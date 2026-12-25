#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Interactive single-output test. Never run from unattended CI.
set -euo pipefail
[[ ${1:-} == --fullscreen && $# == 1 ]] || { echo "usage: $0 --fullscreen" >&2; exit 2; }
for command in mpv kokectl timeout awk; do command -v "$command" >/dev/null; done
outputs=$(kokectl outputs)
[[ $outputs != *$'\n'* && $outputs =~ ^([^:]+):\ ([0-9]+x[0-9]+)@ ]] ||
  { echo 'This test requires one active output.' >&2; exit 2; }
output=${BASH_REMATCH[1]}
size=${BASH_REMATCH[2]}
status() { kokectl output status | awk -v name="$output:" '$1==name {found=1;next} found && $1=="vrr:" {print; exit}'; }
previous=$(status | awk '{print $2}')
case $previous in off|on-demand|always) ;; *) echo 'Cannot determine original VRR mode.' >&2; exit 2;; esac
player=
restore() {
  if [[ -n $player ]]; then kill "$player" 2>/dev/null || true; wait "$player" || true; fi
  kokectl output "$output" vrr "$previous" || { echo "Restore $output VRR to $previous" >&2; exit 1; }
}
trap restore EXIT
trap 'exit 130' INT TERM HUP
sample() {
  kokectl debug vrr | awk -v name="$output:" '
    /^[^ ]/ {active=($1==name)}
    active && /counters:/ {
      for(i=1;i<=NF;i++){
        split($i,a,"=")
        if(a[1]=="fresh_frames") f=a[2]
        if(a[1]=="direct_scanout") d=a[2]
      }
      if(f~/^[0-9]+$/ && d~/^[0-9]+$/) print f,d
    }'
}
timeout 18 mpv --no-config --no-audio --no-osc --no-osd-bar --really-quiet --fullscreen \
  --vo=gpu-next --gpu-api=vulkan --gpu-context=waylandvk --length=16 \
  "av://lavfi:testsrc2=size=$size:rate=90" &
player=$!
sleep 2
passed=1
direct=0
for mode in off always on-demand; do
  kill -0 "$player"
  kokectl output "$output" vrr "$mode"
  sleep 1
  actual=$(status)
  echo "$actual"
  expected=on
  if [[ $mode == off ]]; then expected=off; fi
  if [[ $actual != *"applied: $expected,"* ]]; then passed=0; fi
  read -r f0 d0 < <(sample)
  sleep 2
  kill -0 "$player"
  read -r f1 d1 < <(sample)
  ((f1 > f0 && d1 >= d0)) || { echo 'No new frames or counter reset' >&2; exit 1; }
  echo "$mode fresh=$((f1-f0)) direct=$((d1-d0))"
  direct=$((direct+d1-d0))
  kokectl debug vrr | awk '/cadence \(estimated\)/'
done
((passed)) || { echo 'VRR mode did not apply' >&2; exit 1; }
((direct)) || { echo 'No primary scanout. Check plane selection and queued planes traces.' >&2; exit 1; }
