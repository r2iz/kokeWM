#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# drm.debug for the runs of scripts/tty-run.sh that ask for the kernel's KMS lines (m5b-plan
# 4.9, H2; S10's s10-144): the one part of those runs that runs as root. tty-run.sh never
# runs sudo; the user starts this on the VT before it, as the line that
# `scripts/tty-run.sh --drm-debug-guard VALUE` prints:
#   mkdir -p -- /abs/RUNS && sudo -b /abs/scripts/drm-debug-guard.sh VALUE /abs/HOLD >/abs/LOG 2>&1
# (each path quoted for the shell). LOG is opened by the user's shell, not by root. The guard:
#   1. reads drm.debug (/sys/module/drm/parameters/debug, which root alone may read) and
#      keeps the value it found;
#   2. waits for HOLD, which tty-run.sh writes with its PID right before such a run
#      (KOKEWM_DRM_DEBUG_WAIT s at most, 7200 unless given; then it ends having changed
#      nothing); a HOLD whose PID is gone (left by a KILLed tty-run.sh) is waited past;
#   3. sets drm.debug to VALUE;
#   4. sets the value it found back as soon as HOLD is gone (tty-run.sh removes it after the
#      run and in its EXIT trap: an end, a Ctrl+C, an abnormal end), the PID in it has ended
#      (a KILL of tty-run.sh, which runs no trap), or the guard is itself ended by INT, TERM
#      or HUP; then it ends. One run per start.
# Each step is a line on standard output:
#   guard pid=N value=V hold=PATH
#   saved V
#   waiting for the hold
#   held pid=N
#   set V read=R
#   released why=hold-removed|holder-ended|signal
#   restored V read=R
#   untouched why=no-hold|unreadable
# Exit status: 0 when drm.debug reads back as found (or was never changed), 1 when it does
# not (the line to type then: echo FOUND | sudo tee /sys/module/drm/parameters/debug), 2 for
# a usage error. The tests run it as their own user on a file standing for drm.debug
# (KOKEWM_DRM_DEBUG_PARAM), which it refuses as root.
set -u

readonly PARAM_DEFAULT=/sys/module/drm/parameters/debug
readonly POLL=0.2
readonly NUMBER='^(0x[0-9a-fA-F]{1,8}|[0-9]{1,10})$'

usage() {
  echo "usage: drm-debug-guard.sh VALUE HOLD (VALUE: drm.debug's categories, 0x4 or 4;" \
    "HOLD: an absolute path)" >&2
  exit 2
}

(($# == 2)) || usage
value=$1 hold=$2
[[ $value =~ $NUMBER ]] || usage
[[ $hold == /* ]] || usage
param=$PARAM_DEFAULT
if [[ -n ${KOKEWM_DRM_DEBUG_PARAM:-} ]]; then
  if ((EUID == 0)); then
    echo "drm-debug-guard: refuses KOKEWM_DRM_DEBUG_PARAM as root" >&2
    exit 2
  fi
  param=$KOKEWM_DRM_DEBUG_PARAM
fi
hold_wait=${KOKEWM_DRM_DEBUG_WAIT:-7200}
[[ $hold_wait =~ ^[0-9]{1,6}$ ]] || usage

read_param() {
  local read
  read=$(head -c 64 "$param" 2>/dev/null | tr -d '[:space:]')
  [[ $read =~ $NUMBER ]] || return 1
  echo "$read"
}

echo "guard pid=$$ value=$value hold=$hold"
if ! saved=$(read_param); then
  echo "untouched why=unreadable"
  exit 1
fi
echo "saved $saved"

# Sets $saved back once, and ends with whether it reads back so.
restore() {
  local read
  trap '' INT TERM HUP
  printf '%s\n' "$saved" >"$param" 2>/dev/null
  read=$(read_param) || read='?'
  echo "restored $saved read=$read"
  [[ $read != '?' ]] && (($read == $saved))
  exit
}

echo "waiting for the hold"
trap 'echo "untouched why=signal"; exit 0' INT TERM HUP
deadline=$((SECONDS + hold_wait))
# A hold counts once it names a process that is there: one left by a KILLed tty-run.sh (or
# one without a PID) is waited past until tty-run.sh writes its own over it.
holder=
until [[ -f $hold ]] &&
  holder=$(head -c 16 "$hold" 2>/dev/null | tr -d '[:space:]') &&
  [[ $holder =~ ^[0-9]{1,10}$ ]] && kill -0 "$holder" 2>/dev/null; do
  if ((SECONDS >= deadline)); then
    echo "untouched why=no-hold"
    exit 0
  fi
  sleep "$POLL"
done
echo "held pid=$holder"
trap 'echo "released why=signal"; restore' INT TERM HUP
if ! printf '%s\n' "$value" >"$param" 2>/dev/null; then
  echo "set $value read=?"
  restore
fi
read=$(read_param) || read='?'
echo "set $value read=$read"
while :; do
  if [[ ! -e $hold ]]; then
    echo "released why=hold-removed"
    break
  fi
  if ! kill -0 "$holder" 2>/dev/null; then
    echo "released why=holder-ended"
    break
  fi
  sleep "$POLL" &
  wait $!
done
restore
