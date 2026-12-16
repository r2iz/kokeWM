#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The heavy runs of S8's gate (m4-plan 2.1 の 5 and 9, 6.3, 7.0): on kokewm's headless backend
# the 3-output load (`headless_effects::headless_effects_budget_3out`, two phases of SECS
# seconds, with the effects at their defaults and with none) and the effects' soak
# (`headless_effects::headless_effects_soak`, HOURS hours, 8 by default), and the full e2e
# (`scripts/check-gpu.sh --tier full`). The load and the soak are #[ignore]d e2e tests in no
# tier: this script alone runs them, through scripts/check-gpu.sh, and only with the user's
# permission at a time the user chose (the soak: a night; it holds the e2e lock and a GPU
# slot for its hours). The full tier is the standing gate before the user's sessions (m3-plan
# 3 の 43), which needs no approval.
#   scripts/effects-run.sh [--dry-run] load [--secs SECS] --approved
#   scripts/effects-run.sh [--dry-run] soak [--hours HOURS] --approved
#   scripts/effects-run.sh [--dry-run] e2e
# --approved says that the user allowed this run (the script never asks); a load or a soak
#   without it is refused. --dry-run needs no approval: it prints the pre-checks' verdicts,
#   the commands a run would run and where it would keep its record, and starts and writes
#   nothing.
# Pre-checks (a run stops at the first that fails, with 75 for one that a later time can
# pass): target/locks/no-gpu is absent (the user's VR, stream or call); no kokewm or
# kokewm-reap of the user's session runs (one from target/tty-subject/, also under a
# session worktree target/session-*/, or from outside the repository); /home has 40 GB free;
# systemd's user manager answers (the run's scope).
# The GPU run is check-gpu.sh in scripts/capped.sh's scope kokewm-effects-<record's name>
# (its cgroup holds every process the run starts, also kokewm, which leaves the test's process
# group; capped.sh refuses to run it without the scope). SIGINT, SIGTERM or SIGHUP to this script stops the run whole: it notes the signal
# in the record (stopped.txt), stops the scope (`systemctl --user stop NAME.scope`) and waits
# for the run's end. Nothing else is stopped, and nothing by name.
# A run keeps its record in target/effects-runs/<kind>-<UTC time>-<8 random characters>/ of
# the main checkout, its own also for a second run of the kind started within the same second
# (mktemp; CP-M4-R1 S4-5): started.txt (the UTC time it started), parameters.txt (what the
# run was asked for, a key=value a line: kind, and the load's
# load_phase_secs or the soak's soak_hours), build-id (the source tree's build ID,
# scripts/tty-run.sh --build-id, which S8's runs must share: m4-plan 7.0) and
# held-packages.txt (the packages S8 holds back, 12 の 17) taken before it, the desktop's
# fingerprint before and its comparison after (scripts/desktop-fingerprint.sh; a difference
# that no test runtime under target/ owns stops the work there), check-gpu.sh's output, the
# test's artifacts in artifacts/ (the load's and the soak's verdict, stats and samples), and
# result, how it ended: passed, failed (status N), stopped (SIGNAME) or fingerprint changed.
# The test writes its artifacts into the record, not into the checkout's shared
# target/e2e-artifacts/, which another run's start would empty under it (CP-M5a-1 C1-1):
# the run gives it KOKEWM_E2E_ARTIFACTS_ROOT=<record>/e2e-artifacts, and the end moves the
# test's directory there to artifacts/.
# tty-run.sh's S8 pre-checks take the newest record of each kind that passed on their build
# and ran as long as S8 asks (its parameters.txt: phases of at least 120 s, at least 8 hours);
# a shorter run is kept as one, for a trial, and S8 does not count it.
# The comparison, the move of the artifacts and the result are made once, when the script
# ends, also after a stop. Exit: 0 when the run passed and the desktop is as it was, 1 when
# the run failed, 3 when the fingerprint changed, 128 + the signal's number when a signal
# stopped the run (and the desktop is as it was), 2 on a usage error.
set -euo pipefail
cd "$(dirname "$0")/.."

readonly MIN_FREE_GB=40
# The length S8's gate asks for (m4-plan 7.0), the runs' defaults; tty-run.sh's s8_run_length
# holds the records to the same.
readonly GATE_LOAD_SECS=120
readonly GATE_SOAK_HOURS=8
readonly LOAD_TEST=headless_effects::headless_effects_budget_3out
readonly SOAK_TEST=headless_effects::headless_effects_soak

usage() {
  echo "usage: scripts/effects-run.sh [--dry-run] load [--secs SECS] --approved" >&2
  echo "       scripts/effects-run.sh [--dry-run] soak [--hours HOURS] --approved" >&2
  echo "       scripts/effects-run.sh [--dry-run] e2e" >&2
  exit 2
}

dry_run=false
approved=false
kind=
secs=$GATE_LOAD_SECS
hours=$GATE_SOAK_HOURS
while (($#)); do
  case $1 in
    --dry-run) dry_run=true; shift ;;
    --approved) approved=true; shift ;;
    load | soak | e2e)
      [[ -z $kind ]] || usage
      kind=$1; shift ;;
    --secs | --hours)
      (($# > 1)) || usage
      [[ $2 =~ ^[1-9][0-9]{0,5}$ ]] || { echo "effects-run: $1 takes a whole number above 0, not '$2'" >&2; exit 2; }
      if [[ $1 == --secs ]]; then secs=$2; else hours=$2; fi
      shift 2 ;;
    *) echo "effects-run: unknown argument '$1'" >&2; usage ;;
  esac
done
[[ -n $kind ]] || usage
secs_given=false hours_given=false
[[ $secs == "$GATE_LOAD_SECS" ]] || secs_given=true
[[ $hours == "$GATE_SOAK_HOURS" ]] || hours_given=true
if { [[ $kind != load ]] && $secs_given; } || { [[ $kind != soak ]] && $hours_given; }; then
  echo "effects-run: --secs is the load's, --hours the soak's" >&2
  exit 2
fi
if [[ $kind != e2e ]] && ! $dry_run && ! $approved; then
  echo "effects-run: the $kind runs only with the user's permission: add --approved once the" \
    "user allowed it (--dry-run shows what it would do)" >&2
  exit 2
fi

lock_dir=$(realpath -m "$(git rev-parse --path-format=absolute --git-common-dir)/../target/locks")
main_target=$(dirname "$lock_dir")
case $kind in
  load)
    test=$LOAD_TEST
    env_set=(KOKEWM_EFFECTS_LOAD_SECS="$secs")
    parameters=(kind=load "load_phase_secs=$secs")
    about="the 3-output load, two phases of $secs s" ;;
  soak)
    test=$SOAK_TEST
    env_set=(KOKEWM_EFFECTS_SOAK_HOURS="$hours")
    parameters=(kind=soak "soak_hours=$hours")
    about="the effects' soak, $hours h" ;;
  e2e)
    test=
    env_set=()
    parameters=(kind=e2e)
    about="the full e2e (the tier full of scripts/check-gpu.sh)" ;;
esac
if [[ $kind == e2e ]]; then
  check=(scripts/check-gpu.sh --tier full)
else
  check=(scripts/check-gpu.sh -p kokewm --run-ignored only -E "test(=$test)" --no-capture)
fi
stamp=$(date -u +%Y%m%dT%H%M%SZ)
# The record's name ends in mktemp's 8 characters once the run makes it; the scope is named
# after it. Until then (and in a dry run) they stand as XXXXXXXX.
record_template="$main_target/effects-runs/$kind-$stamp-XXXXXXXX"
named_after() { # RECORD: the run's scope, GPU command and test's artifacts for its record
  unit="kokewm-effects-${1##*/}"
  local env=("${env_set[@]}")
  artifacts=
  if [[ -n $test ]]; then
    env+=(KOKEWM_E2E_ARTIFACTS_ROOT="$1/e2e-artifacts")
    artifacts="$1/e2e-artifacts/${test#*::}"
  fi
  gpu_command=(scripts/capped.sh --mem 32G --unit "$unit" -- env "${env[@]}" "${check[@]}")
}
named_after "$record_template"

# The pre-checks: each prints its verdict; the first that fails stops a run (not a dry run).
failed=0
verdict() { # STATUS MESSAGE: 0 passed, 75 refused for now, 1 refused
  if (($1 == 0)); then
    echo "effects-run: ok: $2"
  else
    echo "effects-run: refused: $2" >&2
    if ((failed == 0)); then
      failed=$1
    fi
  fi
}
if [[ -e $lock_dir/no-gpu ]]; then
  verdict 75 "$lock_dir/no-gpu is there (the user's VR, stream or call)"
else
  verdict 0 "no $lock_dir/no-gpu"
fi
# The user's session: a kokewm or kokewm-reap whose program is the frozen subject's (also
# that of the S7a worktree) or outside the repository. The e2e's and the gates' own run from
# target/ elsewhere and are left alone.
# KOKEWM_EFFECTS_RUN_PROC stands for /proc in the script's tests (an empty directory: no
# session), which run it in a repository of their own with stand-ins for the GPU run.
proc_root=${KOKEWM_EFFECTS_RUN_PROC:-/proc}
users=()
for status in "$proc_root"/[0-9]*/status; do
  pid=${status#"$proc_root"/}
  pid=${pid%/status}
  name=$(sed -n 's/^Name:\t//p' "$status" 2>/dev/null) || continue
  [[ $name == kokewm || $name == kokewm-reap ]] || continue
  exe=$(readlink "$proc_root/$pid/exe" 2>/dev/null) || exe=unknown
  case $exe in
    "$main_target"/tty-subject/* | "$main_target"/session-*/target/tty-subject/*) users+=("$pid:$exe") ;;
    "$main_target"/*) ;;
    *) users+=("$pid:$exe") ;;
  esac
done
if ((${#users[@]})); then
  verdict 75 "the user's kokeWM session runs (${users[*]})"
else
  verdict 0 "no kokewm of the user's session"
fi
free_gb=$(df --output=avail -BG /home | tail -n 1 | tr -dc '0-9')
if ((free_gb < MIN_FREE_GB)); then
  verdict 75 "/home has ${free_gb} GB free, below $MIN_FREE_GB GB"
else
  verdict 0 "/home has ${free_gb} GB free"
fi
# Without systemd's user manager capped.sh would run the GPU run without its scope, and a
# stop could leave kokewm and the tests behind.
if systemd-run --user --scope --quiet true 2>/dev/null; then
  verdict 0 "systemd's user manager answers (the run's scope $unit.scope)"
else
  verdict 75 "systemd's user manager does not answer: the run would have no scope to stop"
fi

record=$record_template
echo "effects-run: $about${test:+ ($test)}"
echo "effects-run: record: $record"
if { [[ $kind == load ]] && ((secs < GATE_LOAD_SECS)); } ||
  { [[ $kind == soak ]] && ((hours < GATE_SOAK_HOURS)); }; then
  echo "effects-run: note: shorter than S8's gate asks (phases of $GATE_LOAD_SECS s," \
    "$GATE_SOAK_HOURS hours): a trial, which S8's pre-checks do not count"
fi
echo "effects-run: 1) mktemp -d $record_template; the UTC time > $record/started.txt;" \
  "${parameters[*]} > $record/parameters.txt;" \
  "scripts/tty-run.sh --build-id > $record/build-id;" \
  "scripts/tty-run.sh --held-packages > $record/held-packages.txt"
echo "effects-run: 2) scripts/desktop-fingerprint.sh > $record/fingerprint-before.txt"
echo "effects-run: 3) ${gpu_command[*]} > $record/check-gpu.log"
echo "effects-run:    on SIGINT, SIGTERM or SIGHUP: systemctl --user stop $unit.scope"
echo "effects-run: 4) scripts/desktop-fingerprint.sh --compare $record/fingerprint-before.txt" \
  "> $record/fingerprint-after.txt"
[[ -z $artifacts ]] || echo "effects-run: 5) mv $artifacts $record/artifacts"
echo "effects-run: then how it ended (passed, failed (status N), stopped (SIGNAME), fingerprint changed)" \
  "> $record/result"
if $dry_run; then
  echo "effects-run: dry run: nothing started, nothing written"
  exit 0
fi
((failed == 0)) || exit "$failed"

mkdir -p "${record_template%/*}"
record=$(mktemp -d "$record_template") || {
  echo "effects-run: cannot make the record $record_template" >&2
  exit 1
}
named_after "$record"
date -u +%Y-%m-%dT%H:%M:%SZ >"$record/started.txt"
printf '%s\n' "${parameters[@]}" >"$record/parameters.txt"
scripts/tty-run.sh --build-id >"$record/build-id"
scripts/tty-run.sh --held-packages >"$record/held-packages.txt"
if ! scripts/desktop-fingerprint.sh >"$record/fingerprint-before.txt" 2>"$record/fingerprint-before.err"; then
  echo "effects-run: the desktop's fingerprint cannot be taken: nothing ran ($record)" >&2
  exit 75
fi
# The end, once (the EXIT trap, also after a stop): the fingerprint's comparison, the move of
# the artifacts and the verdict. A signal that comes now is not acted on.
status=0
stopped=
finish() {
  trap '' INT TERM HUP
  trap - EXIT
  local changed=0
  scripts/desktop-fingerprint.sh --compare "$record/fingerprint-before.txt" \
    >"$record/fingerprint-after.txt" 2>"$record/fingerprint-after.err" || changed=$?
  if [[ -n $artifacts && -d $artifacts ]]; then
    mv "$artifacts" "$record/artifacts" || true
    rmdir "${artifacts%/*}" 2>/dev/null || true
  fi
  if ((changed != 0)); then
    echo "fingerprint changed" >"$record/result"
    echo "effects-run: the desktop's fingerprint changed (or could not be compared): see" \
      "$record/fingerprint-after.txt; stop and attribute it" >&2
    exit 3
  fi
  if [[ -n $stopped ]]; then
    echo "stopped (SIG$stopped)" >"$record/result"
    echo "effects-run: SIG$stopped stopped the $kind: see $record" >&2
    exit $((128 + $(kill -l "$stopped")))
  fi
  if ((status != 0)); then
    echo "failed (status $status)" >"$record/result"
    echo "effects-run: the $kind failed ($status): see $record" >&2
    exit 1
  fi
  echo passed >"$record/result"
  echo "effects-run: the $kind passed: see $record"
  exit 0
}
gpu_pid=
# A stop: noted, then the scope stopped; the main process too, by its PID, for a signal that
# comes before systemd made the scope.
stop_run() { # SIGNAL
  [[ -z $stopped ]] || return 0
  stopped=$1
  echo "SIG$1 at $(date -u +%Y-%m-%dT%H:%M:%SZ): stopping $unit.scope" >"$record/stopped.txt"
  echo "effects-run: SIG$1: stopping the $kind ($unit.scope)" >&2
  systemctl --user stop "$unit.scope" 2>>"$record/stopped.txt" || true
  if [[ -n $gpu_pid ]]; then
    kill -TERM "$gpu_pid" 2>/dev/null || true
  fi
}
trap finish EXIT
trap 'stop_run INT' INT
trap 'stop_run TERM' TERM
trap 'stop_run HUP' HUP
# In the background, so that a signal is acted on at once (bash runs a trap only after the
# foreground command ends); the wait ends at a signal, and the loop waits on for the run.
# A signal before the start (no PID yet to stop) leaves nothing to start.
[[ -z $stopped ]] || exit 0
"${gpu_command[@]}" >"$record/check-gpu.log" 2>&1 &
gpu_pid=$!
if [[ -n $stopped ]]; then
  kill -TERM "$gpu_pid" 2>/dev/null || true
fi
while :; do
  code=0
  wait "$gpu_pid" || code=$?
  if ! kill -0 "$gpu_pid" 2>/dev/null; then
    status=$code
    break
  fi
done
if [[ -n $stopped ]]; then
  # What the scope still holds when the stop came before systemd made it.
  systemctl --user stop "$unit.scope" 2>>"$record/stopped.txt" || true
fi
