#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs a command in its own memory-capped cgroup (no swap), so that a runaway build or test
# is killed alone instead of taking the desktop down with the kernel's OOM killer:
#   scripts/capped.sh [--mem SIZE] [--timeout DURATION] [--unit NAME] -- COMMAND [ARGS...]
# SIZE is a systemd size (default 32G); DURATION is a timeout(1) duration (default: none).
# NAME names the scope (NAME.scope), so that the command and everything it starts, also what
# leaves its process group, can be stopped whole: `systemctl --user stop NAME.scope`.
# Nested calls run the command directly: the outer cap already holds (KOKEWM_CAPPED); a call
# with a NAME makes its scope all the same (the name is what the caller stops).
# Without a systemd user manager (a package's build in a chroot or a container, or under
# `sudo -u`) the command runs uncapped, with a warning and KOKEWM_CAPPED=none, so that a
# script that caps itself runs its body instead of calling this again (only whether
# KOKEWM_CAPPED is set counts); a call with a NAME is refused then (exit 75): its caller
# stops the command by the scope, which would not be there (CP-M4-R1 S4-1).
# The command runs with oom_score_adj 1000 (choom), so that when memory runs out anyway the
# kernel's OOM killer takes it before the desktop or a kokeWM session of the user's (M2 plan
# 5: U4).
set -euo pipefail

usage() {
  echo "usage: scripts/capped.sh [--mem SIZE] [--timeout DURATION] [--unit NAME] -- COMMAND..." >&2
  exit 2
}
mem=32G
limit=
unit=
while (($#)); do
  case $1 in
    --mem) mem=$2; shift 2 ;;
    --timeout) limit=$2; shift 2 ;;
    --unit)
      (($# > 1)) && [[ $2 =~ ^[A-Za-z0-9_.:-]+$ ]] || usage
      unit=$2; shift 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done
(($#)) || usage

timed=("$@")
[[ -n $limit ]] && timed=(timeout --kill-after=30s "$limit" "$@")
! command -v choom >/dev/null || timed=(choom -n 1000 -- "${timed[@]}")

if [[ -n ${KOKEWM_CAPPED:-} && -z $unit ]]; then
  exec "${timed[@]}"
fi
if ! systemd-run --user --scope --quiet true 2>/dev/null; then
  if [[ -n $unit ]]; then
    echo "capped: no systemd user manager: refuses to run without the scope $unit.scope," \
      "by which its caller stops the command" >&2
    exit 75
  fi
  echo "capped: no systemd user manager; running without a memory cap" >&2
  exec env KOKEWM_CAPPED=none "${timed[@]}"
fi
scope=(--scope --quiet --expand-environment=no)
[[ -z $unit ]] || scope+=(--unit="$unit")
exec systemd-run --user "${scope[@]}" -p MemoryMax="$mem" -p MemorySwapMax=0 \
  -- env KOKEWM_CAPPED="$mem" "${timed[@]}"
