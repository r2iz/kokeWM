#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Prints the FLAKE facts of failing stages in a loop dir: verdict, commits, fences, peeks,
# the clock alignment with sway -d, and the panic message.
d=$1
for r in $(grep -l "FAIL \[" "$d"/run-*.log); do
  i=$(basename "$r" .log | cut -d- -f2)
  echo "=== $r"
  grep -a "panicked" -A2 "$r" | tail -n 2 | cut -c1-400
  for s in "$d"/art-$i/*/*/ "$d"/art-$i/*/; do
    [ -f "$s/captures.txt" ] || continue
    grep -q FAIL "$s/captures.txt" || continue
    echo "--- $s"
    cut -c1-300 "$s/captures.txt"
    grep -a "FLAKE commit" "$s/kokewm.log" | sed -E 's/.*FLAKE commit (id=HostBufferId\([0-9]\)) (age=[0-9]).*damage=\[[^{]*\{ x: ([0-9]+), y: ([0-9]+), width: ([0-9]+), height: ([0-9]+).*(reached_before=[a-z]+) (reached_after=[a-z]+) (resv_read_pending=[^ ]+).*/\1 \2 dmg=\3,\4,\5x\6 \7 \8 \9/'
    cat "$s/flake-thread.log" 2>/dev/null
    grep -a "FLAKE fence\|FLAKE peek" "$s/kokewm.log" | cut -c1-200
    python3 ~/git/kokeWM/target/tmp-flake/align.py "$s"
  done
done
