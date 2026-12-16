#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Scratch loop for the flake experiment. Usage: run.sh N FILTER OUTDIR
# Extra env (KOKEWM_FLAKE_*) is inherited. Keeps artifacts of every run's pattern test
# (captures.txt always; everything for failures).
set -u
n=$1; filter=$2; out=$3
mkdir -p "$out"
cd ~/git/kokeWM/target/wt-flake
pass=0; fail=0
export KOKEWM_FLAKE_CAPTURE_LOG="$out/captures.log"
for i in $(seq 1 "$n"); do
  log="$out/run-$i.log"
  rm -rf target/e2e-artifacts/*"$filter"*
  start=$(date +%s.%N)
  ${KOKEWM_FLAKE_PREFIX:-} flock ~/git/kokeWM/target/locks/build.lock env CARGO_TARGET_DIR=~/git/kokeWM/target/worker-flake CARGO_BUILD_JOBS=4 TMPDIR=~/git/kokeWM/target/tmp-flake scripts/check-gpu.sh -p kokewm --no-fail-fast "$filter" >"$log" 2>&1
  rc=$?
  end=$(date +%s.%N)
  mkdir -p "$out/art-$i"
  cp -r target/e2e-artifacts/*"$filter"* "$out/art-$i/" 2>/dev/null
  if [ $rc -eq 0 ]; then pass=$((pass+1)); else fail=$((fail+1)); fi
  printf 'iter %s rc=%s %.1fs pass=%s fail=%s\n' "$i" "$rc" "$(echo "$end - $start" | bc)" "$pass" "$fail" >> "$out/summary.txt"
done
echo "done pass=$pass fail=$fail" >> "$out/summary.txt"
