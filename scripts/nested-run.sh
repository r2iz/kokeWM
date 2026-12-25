#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs kokewm nested in the user's Wayland desktop (Wayfire) for the user's sessions U1 (M1a
# stage 5) and U3 (M2 plan 7.1), with Vulkan validation (fatal), the census check and the
# stats. The user runs it from a terminal of the desktop. Usage:
#   scripts/nested-run.sh [--dry-run] [--interactive] [--modifiers all|linear|tiled|ccs]
# One run per call; --modifiers restricts the host buffers' modifiers (default all). The
# run ends when the user closes the kokeWM window (the normal end), with kokeWM's exit
# binding (Mod+Shift+E twice within 2 s), by itself after its limit, or on Ctrl+C in its
# terminal (TERM to kokewm; a second Ctrl+C kills it). While it runs, each Enter in its
# terminal notes the time in steps.log, with what was typed before it: a note per operation
# (a drag, a resize, a minimize) as it starts. What is left typed at the end (without Enter, or after kokewm
# has ended) goes to steps.log as comments, not to the shell.
#
# U1 (without --interactive): foot, gtk4-demo, vkcube and weston-simple-dmabuf-feedback on
# kokeWM, for U1_LIMIT s at most. weston-simple-dmabuf-feedback asks for fullscreen and
# ends by itself after about 3 s: it covers kokeWM's window, starting anew FEEDBACK_RUNS
# times (about half a minute), then is gone for good and the three other clients show.
#
# U3 (--interactive): kokeWM to use with the keyboard and the mouse, for U3_LIMIT s at
# most, with its state and cache in the run's directory (state/, cache/; m3-plan 7.4, U5)
# and a configuration of the session's own there (config/: the
# user's jp keyboard, Mod through the desktop's shortcuts inhibitor, appendix A's default
# bindings, the default cursor, neither input method nor X) whose [[startup]] starts foot,
# gtk4-demo, firefox (a throwaway profile, ff/, on the test page page.html) and thunar.
# kokewm reads config.toml again each time it is saved, so that a binding added during the
# run takes effect. Before kokewm starts, the subject checks the file (--check-config).
#
# --dry-run starts nothing (kokewm, the bus, clients), writes nothing and connects to no
# host: it prints the pre-checks, the command, the files a U3 run writes and the session
# snapshot the run compares before and after, and exits with 1 if a pre-check failed (a
# real run would refuse to start).
#
# The subject is the TTY sessions' target/tty-subject/session/kokewm, built beforehand as
# tty-run.sh's header says: one build of the candidate tree serves both sessions, and the
# pre-checks refuse it unless it is the build of the source tree as it is now
# (scripts/tty-run.sh --build-id).
#
# kokewm reaches the desktop through WAYLAND_DISPLAY as an absolute path, and runs with a
# runtime directory (its wayland-N socket) and a session bus of its own (no service
# directories), so that its clients start no portal or gvfs in the user's real session.
#
# Each run writes target/nested-runs/<YYYYmmdd-HHMMSS>-<modifiers>/ (U3:
# <YYYYmmdd-HHMMSS>-u3-<modifiers>/): this script, cmd.txt, env.txt (the variables that can
# matter to kokewm, its clients and the drivers), start.txt, stdout.log, kokewm.log (with
# the clients' output), kokewm.pid, stats.log, steps.log, dbus.log, rt/ (the runtime
# directory), session-before.txt and session-after.txt, cleanup.txt, exit-code and
# summary.txt; a U3 run also config/config.toml, check-config.txt, ff/ (the profile, with
# user.js) and page.html. kokewm runs under the subject's reaper (`--reap-leftovers`; M2's
# Codex review R-03), which adopts what kokewm leaves (clients that outlive it) and ends it
# by the processes' identity when kokewm has ended: TERM, KILL 2 s later; cleanup.txt is its
# report. start.txt and each line of steps.log give the time both as
# kokewm.log shows it (UTC) and in CLOCK_MONOTONIC, the clock of stats.log.
#
# Sourced (the e2e tests), it defines its functions and runs nothing.
set -uo pipefail
self=$(realpath "${BASH_SOURCE[0]}")
readonly SELF=$self
cd "$(dirname "$SELF")/.." || exit 2

readonly SUBJECT=target/tty-subject/session/kokewm
readonly BUILD_FILE=target/tty-subject/BUILD
readonly RUNS_DIR=target/nested-runs
readonly LOG_FILTER=${KOKEWM_LOG:-debug}
# kokewm's --exit-after, by session; timeout sends TERM KOKEWM_GRACE s later, then KILL
# after KOKEWM_KILL_AFTER s.
readonly U1_LIMIT=1200
readonly U3_LIMIT=2400
readonly KOKEWM_GRACE=30
readonly KOKEWM_KILL_AFTER=15
# weston-simple-dmabuf-feedback runs this many times in a row, which leaves the other half
# of a one-minute stage of U1 to the clients it covers; the first failure ends the loop,
# reported in kokewm.log ("nested-run: ...").
readonly FEEDBACK_RUNS=10
# shellcheck disable=SC2016 # expanded by the client's sh
readonly FEEDBACK_LOOP='for i in $(seq '$FEEDBACK_RUNS'); do weston-simple-dmabuf-feedback || { s=$?; echo "nested-run: weston-simple-dmabuf-feedback run $i exited with $s" >&2; exit "$s"; }; done; echo "nested-run: weston-simple-dmabuf-feedback ran '$FEEDBACK_RUNS' times" >&2'
# foot runs sh -c, not the user's shell, whose rc files could reach the real session (the
# gpg-agent, tmux) through fixed paths. kokewm passes clients no VK_ variable.
readonly U1_CLIENTS=(--run "foot --config=/dev/null sh -c 'echo foot on kokeWM; exec sleep 3600'"
  --run 'GTK_A11Y=none gtk4-demo' --run 'VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland'
  --run "$FEEDBACK_LOOP")
readonly U1_PROGRAMS=(foot gtk4-demo vkcube weston-simple-dmabuf-feedback dbus-daemon perl)
# U3's clients are the [[startup]] entries of its config.toml (session_config).
readonly U3_PROGRAMS=(foot gtk4-demo firefox thunar dbus-daemon perl)
# The files of a U3 run's directory that its session reads, each with the function that
# prints it from the directory: kokeWM's configuration, the prefs of Firefox's throwaway
# profile, and the page Firefox opens.
readonly SESSION_FILES=(config/config.toml:session_config ff/user.js:firefox_prefs
  page.html:test_page)
# Run by sh -c: writes its pid, which the exec keeps, to the file $0, then runs the command.
# shellcheck disable=SC2016
readonly WRITE_PID_AND_EXEC='echo "$$" >"$0" && exec "$@"'
# sun_path is 108 bytes with its NUL; the runtime directory holds the bus, the wayland-N
# socket and kokewm's IPC socket, kokewm-wayland-N.sock (1 <= N <= 32).
readonly MAX_RUNTIME_DIR_LEN=84
# How many times, about once a second, the run looks in kokewm's log for the Mod it chose.
readonly MOD_LOOKS=30
# The session bus of the e2e (crates/kokewm/tests/e2e/sway.rs, BUS_CONFIG) and tty-run.sh:
# the standard session bus policy without service directories. ADDRESS is replaced by the
# bus address.
readonly BUS_CONFIG='<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>ADDRESS</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>'
# The expected warnings of a nested run (tty-run.sh's ALLOWED, whose other entry is the
# TTY's): calloop's WARN when a source is removed in the dispatch that had its event, and
# Smithay's drm-master WARN once at the start (the explicit sync's import device, F4, opens
# the render node with DrmDeviceFd, which tries SET_MASTER).
readonly ALLOWED=' WARN .*(calloop(::[a-z_]+)*: Received an event for non-existent source|smithay::backend::drm::device::fd: Unable to become drm master, assuming unprivileged mode$)'
# The lines that tell how the session stopped (app::stop, app::nested, app::actions, app::ipc::shell).
readonly ENDINGS='the host closed the window|exiting on a binding|exiting on kokectl'\''s request|exiting after the requested time|exiting on a signal|every client is gone|lost the host|the session failed'
# The variables env.txt keeps: the desktop terminal's environment may hold private values.
readonly ENV_KEPT='^(HOME|PATH|USER|LANG|LC_[A-Z_]+|TERM|NO_COLOR|XDG_[A-Z_]+|XCURSOR_[A-Z_]+|WAYLAND_[A-Z_]+|DISPLAY|DBUS_SESSION_BUS_ADDRESS|VK_[A-Z_]+|MESA_[A-Z_]+|ANV_[A-Z_]+|INTEL_[A-Z_]+|KOKEWM_[A-Z_]+|RUST_[A-Z_]+)='

# The session, U3 (--interactive) or U1, and its limit; main sets them.
interactive=false
limit=$U1_LIMIT

# A Ctrl+C ends kokewm, and a second one kills it. TERM and HUP only end it: closing the
# terminal sends HUP twice, and timeout kills a kokewm that hangs (KOKEWM_KILL_AFTER).
interrupts=0 hangups=0
trap 'interrupts=$((interrupts + 1))' INT
trap 'hangups=$((hangups + 1))' TERM HUP
# Ctrl+Z would stop the script with kokewm running on, and Ctrl+\ would end it without its
# cleanup: both are ignored (kokewm and its clients inherit it).
trap '' TSTP QUIT

die() {
  echo "nested-run: $*" >&2
  exit 2
}

# The desktop's Wayland socket as an absolute path (WAYLAND_DISPLAY may name it in
# XDG_RUNTIME_DIR), or nothing if WAYLAND_DISPLAY is unset.
host_socket() {
  local display=${WAYLAND_DISPLAY:-}
  [[ -n $display ]] || return 0
  if [[ $display == /* ]]; then
    echo "$display"
  else
    echo "${XDG_RUNTIME_DIR:-}/$display"
  fi
}

# The environment (for env) and the full command of the run with host buffer modifiers $2
# in directory $1, into run_env and cmd. kokewm writes its pid to kokewm.pid. timeout runs
# it in a process group of its own, so that only this script gets the terminal's signals.
# U1 gives kokewm its clients; U3 its configuration, which starts them.
command_of() {
  local dir=$1 modifiers=$2 rt=$1/rt session=("${U1_CLIENTS[@]}")
  ! $interactive ||
    session=(--config-dir "$dir/config" --state-dir "$dir/state" --cache-dir "$dir/cache")
  local vk_driver=${VK_DRIVER_FILES:-}
  [[ -n $vk_driver ]] || vk_driver=$("$SUBJECT" --vulkan-driver 2>/dev/null | sed -n '2p' || true)
  run_env=(-u DISPLAY -u WAYLAND_SOCKET WAYLAND_DISPLAY="$host" RUST_BACKTRACE=1 NO_COLOR=1
    XDG_RUNTIME_DIR="$rt" DBUS_SESSION_BUS_ADDRESS="unix:path=$rt/bus"
    VK_LOADER_LAYERS_DISABLE='~implicit~'
    KOKEWM_LOG="$LOG_FILTER")
  [[ -z $vk_driver ]] || run_env+=(VK_DRIVER_FILES="$vk_driver")
  cmd=(env "${run_env[@]}"
    timeout --signal=TERM --kill-after="${KOKEWM_KILL_AFTER}s" "$((limit + KOKEWM_GRACE))s"
    sh -c "$WRITE_PID_AND_EXEC" "$dir/kokewm.pid"
    "$SUBJECT" --backend nested --modifiers "$modifiers" --validation fatal --census-check
    --stats "$dir/stats.log" --exit-after "${limit}s" "${session[@]}")
}

# What the run with host buffer modifiers $1 is called, in headings and summaries.
title() {
  if $interactive; then
    echo "nested --interactive --modifiers $1"
  else
    echo "nested --modifiers $1"
  fi
}

# The run directory's name after its time, for host buffer modifiers $1.
run_name() {
  if $interactive; then
    echo "u3-$1"
  else
    echo "$1"
  fi
}

failed_checks=0
# Reports a pre-check whose condition ended with status $1.
report() {
  local status=$1 what=$2
  if ((status == 0)); then
    echo "  ok    $what"
  else
    echo "  FAIL  $what"
    failed_checks=$((failed_checks + 1))
  fi
}

# The pre-checks of a run with host buffer modifiers $1.
precheck() {
  local built program missing=() programs=("${U1_PROGRAMS[@]}") rt
  ! $interactive || programs=("${U3_PROGRAMS[@]}")
  rt=$PWD/$RUNS_DIR/$(date +%Y%m%d-%H%M%S)-$(run_name "$1")/rt
  echo "pre-checks:"
  built=$(cat "$BUILD_FILE" 2>/dev/null) || built=none
  [[ -x $SUBJECT ]]
  report $? "the subject $SUBJECT is built"
  [[ $built == "$tree_id" ]]
  report $? "it is the source tree's build ($BUILD_FILE: $built, tree: $tree_id)"
  grep -q -a -F -- "$tree_id" "$SUBJECT" 2>/dev/null
  report $? "the subject embeds that build ID (a failed rebuild left an older one)"
  [[ -S $host ]]
  report $? "WAYLAND_DISPLAY names the desktop's Wayland socket (${host:-unset})"
  for program in "${programs[@]}"; do
    command -v "$program" >/dev/null || missing+=("$program")
  done
  ((${#missing[@]} == 0))
  report $? "${programs[*]} are installed${missing[*]:+ (missing: ${missing[*]})}"
  ((${#rt} <= MAX_RUNTIME_DIR_LEN))
  report $? "the runtime directory is short enough for kokewm's sockets (${#rt} of at most $MAX_RUNTIME_DIR_LEN bytes)"
}

# The config.toml of the U3 run in directory $1 (plan 1.3, appendix A): the user's keyboard,
# Mod through the desktop's shortcuts inhibitor, the default bindings as kokewm has them
# built in, the default cursor, neither input method (U3b's) nor X (S5's), and the clients.
session_config() {
  local dir=$1
  cat <<EOF
# kokeWM's configuration for this U3 run (scripts/nested-run.sh --interactive). kokeWM
# reads it again each time it is saved: add a binding (or remove the "# " before the Mod+T
# line below), save, and try it. A file kokeWM cannot use is not applied: the current
# configuration stays, and kokewm.log tells why.

[input.keyboard]
layout = "jp"
model = "pc105"
repeat = { delay_ms = 400, rate_hz = 40 }

[bindings]
# Super while the desktop passes its shortcuts to kokeWM's window, else Alt.
mod = "auto"
# Appendix A's defaults, as kokeWM has them built in: a line here replaces the default of
# its keys, and "none" removes it. The built-in policy adds Mod+Q and Alt+F4 (close),
# Mod+Up and Mod+Down (maximize, restore), Alt+Mod+F (fullscreen), Alt+Tab and
# Alt+Shift+Tab (cycle); kokeWM itself, Mod+left drag (move) and Mod+right drag (resize).
"Mod+Shift+E" = "exit"
"Mod+Return" = { spawn = ["alacritty"] }
"Mod+R" = { spawn = ["wofi", "--show", "drun"] }
"Mod+Shift+Return" = { spawn = ["wofi", "--show", "run"] }
"Mod+F" = { spawn = ["dolphin"] }
# The lock binding works while locked too: a locker that died leaves the session locked
# under a dark red cover, which only a new locker takes over (a refused one just exits).
"Mod+Shift+Escape" = { spawn = ["swaylock"], when_locked = true }
"XF86AudioRaiseVolume" = { spawn = ["amixer", "set", "Master", "5%+"], repeat = true }
"XF86AudioLowerVolume" = { spawn = ["amixer", "set", "Master", "5%-"], repeat = true }
"XF86AudioMute" = { spawn = ["amixer", "set", "Master", "toggle"] }
"XF86MonBrightnessUp" = { spawn = ["light", "-A", "5"], repeat = true }
"XF86MonBrightnessDown" = { spawn = ["light", "-U", "5"], repeat = true }
# "Mod+T" = { spawn = ["foot", "--config=/dev/null", "sh"] }

[cursor]
theme = "default"
size = 24

# Neither the input method (U3b's: the user's fcitx5 and its dictionary stay untouched)
# nor X clients (S5's).
[ime]
enabled = false

[xwayland]
enabled = false

# The clients. foot runs sh, not the user's shell, whose rc files could reach the real
# session; Firefox runs a throwaway profile in this run's directory.
[[startup]]
command = ["foot", "--config=/dev/null", "sh"]

[[startup]]
command = ["env", "GTK_A11Y=none", "gtk4-demo"]

[[startup]]
command = ["firefox", "--no-remote", "--profile", "$dir/ff", "$dir/page.html"]

[[startup]]
command = ["thunar", "$dir"]
EOF
}

# The user.js of the throwaway Firefox profile of a U3 run.
firefox_prefs() {
  cat <<'EOF'
// The throwaway profile of a U3 run (scripts/nested-run.sh --interactive): Firefox offers
// neither to become the default browser nor its onboarding, which would change or read the
// user's real desktop (the default browser, the other browsers' data to import).
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
EOF
}

# The page Firefox opens in a U3 run: somewhere to type, a menu, and something to drag.
test_page() {
  cat <<'EOF'
<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8"><title>kokeWM U3</title></head>
<body>
<h1>kokeWM U3</h1>
<p>Type with the jp layout (@ [ ] : _ and Shift+2):</p>
<p><textarea rows="6" cols="60"></textarea></p>
<p>A menu: <select><option>one</option><option>two</option><option>three</option></select></p>
<p>Drag <a href="page.html">this link</a> or some selected text to foot or gtk4-demo;
drop a file from thunar here.</p>
</body>
</html>
EOF
}

# Writes the session's files into the U3 run's directory $1.
write_session() {
  local dir=$1 entry file
  for entry in "${SESSION_FILES[@]}"; do
    file=$dir/${entry%%:*}
    mkdir -p "$(dirname "$file")" && "${entry#*:}" "$dir" >"$file" || return 1
  done
}

# Shows the session's files of the U3 run's directory $1, each after its path.
show_session() {
  local dir=$1 entry
  for entry in "${SESSION_FILES[@]}"; do
    echo "   ${dir#"$PWD"/}/${entry%%:*}:"
    "${entry#*:}" "$dir" | sed 's/^/   | /'
  done
}

# The key kokewm took as Mod (Super or Alt), from its log $1: nothing before it says.
mod_of() {
  grep -m1 -o 'the Mod key of the nested mode mod_key=[A-Za-z]*' "$1" 2>/dev/null |
    sed 's/.*=//'
}

# The time now, as kokewm.log shows it (UTC) and in CLOCK_MONOTONIC seconds (the clock of
# stats.log, there in nanoseconds), then the words given.
stamp() {
  perl -MPOSIX=strftime -MTime::HiRes=clock_gettime,CLOCK_REALTIME,CLOCK_MONOTONIC -e '
    my ($real, $mono) = (clock_gettime(CLOCK_REALTIME), clock_gettime(CLOCK_MONOTONIC));
    printf "%s.%06dZ mono=%.6f%s\n", strftime("%Y-%m-%dT%H:%M:%S", gmtime($real)),
      ($real - int($real)) * 1e6, $mono, join("", map { " $_" } @ARGV);' -- "$@"
}

# What kokewm's clients must not change in the user's session: the document portal and
# gvfs mounts, and the portal and gvfs processes (as tty-run.sh).
snapshot_session() {
  local uid rt mount
  uid=$(id -u)
  rt=/run/user/$uid
  # One mountpoint per findmnt: given two paths, findmnt looks for one mount matching both.
  for mount in "$rt/doc" "$rt/gvfs"; do
    findmnt -n -o TARGET,SOURCE,FSTYPE --mountpoint "$mount" || echo "$mount: not mounted"
  done
  # By executable, so that the diff names it (a command line merely naming them does not count).
  echo "portal and gvfs processes:"
  pgrep -a -u "$uid" -f '^/usr/lib/(xdg-desktop-portal|gvfsd)' | awk '{ print $2 }' | sort | uniq -c
}

start_bus() {
  local rt=$1 dir=$2
  local config=${BUS_CONFIG//ADDRESS/unix:path=$rt/bus}
  printf '%s\n' "$config" >"$rt/bus.conf"
  env -u DBUS_SESSION_BUS_ADDRESS dbus-daemon --config-file="$rt/bus.conf" --nofork \
    --nopidfile </dev/null >"$dir/dbus.log" 2>&1 &
  bus_pid=$!
  local i
  for ((i = 0; i < 50; i++)); do
    [[ -S $rt/bus ]] && return 0
    sleep 0.1
  done
  return 1
}

stop_bus() {
  [[ -n ${bus_pid:-} ]] || return 0
  kill -TERM "$bus_pid" 2>/dev/null
  wait "$bus_pid" 2>/dev/null
  bus_pid=
}

# Reads what was typed on the terminal and not read yet, a whole line or a part, so that it
# starts nothing: neither the run at its prompt nor, once the script has ended, a command in
# the user's shell. With a file $1, keeps each piece there as a comment line.
take_typed_ahead() {
  local keep=${1:-} text status kept=0
  [[ -t 0 ]] || return 0
  while :; do
    read -r -s -t 0.05 -n 1024 text
    status=$?
    if [[ -n $keep && -n $text ]]; then
      echo "# left typed at the end, not a step: $text" >>"$keep"
      kept=$((kept + 1))
    fi
    ((status == 0)) || break
  done
  if ((kept)); then
    echo "   what was left typed at the end is in ${keep#"$PWD"/} (not as a step), not in your shell"
  fi
}

# Notes a step in the file $1 at each line typed in the terminal (the line is the note),
# until the run $2 (timeout, leading kokewm's process group) has ended; tells the Mod once
# kokewm's log $3 says it. A Ctrl+C, TERM or HUP ends kokewm with TERM through timeout; a
# Ctrl+C after that sends KILL to the group.
note_steps() {
  local log=$1 pid=$2 kokewm_log=$3 note status ended=false kill_after=0 reading=true steps=0
  local mod looks=0
  while kill -0 "$pid" 2>/dev/null; do
    if ((looks < MOD_LOOKS)); then
      looks=$((looks + 1))
      mod=$(mod_of "$kokewm_log")
      if [[ -n $mod ]]; then
        echo "   kokeWM's Mod: $mod"
        looks=$MOD_LOOKS
      fi
    fi
    if ! $ended && ((interrupts + hangups)); then
      echo "   ending kokewm (TERM); Ctrl+C again kills it"
      kill -TERM "$pid" 2>/dev/null
      ended=true kill_after=$interrupts
    elif $ended && ((interrupts > kill_after)); then
      echo "   killing kokewm"
      # The reaper KILLs timeout's process group, kokewm with it, and stays to end the rest.
      kill -USR1 "$pid" 2>/dev/null
      kill_after=$interrupts
    fi
    if $reading; then
      read -r -t 1 note
      status=$?
      if ((status == 0)); then
        stamp "$note" >>"$log"
        steps=$((steps + 1))
        echo "   noted step $steps: ${note:-(no note)}"
      elif ((status <= 128)); then
        # The end of the input: no more steps.
        reading=false
      fi
    else
      sleep 1
    fi
  done
}

# The summary of the run in $1 with modifiers $2 and exit code $3.
summarize() {
  local dir=$1 modifiers=$2 rc=$3 log=$1/kokewm.log
  echo "$(title "$modifiers"): exit code $rc"
  local ending
  ending=$(grep -m1 -o -E "$ENDINGS" "$log" 2>/dev/null) || ending='no line tells'
  echo "how it ended: $ending"
  if [[ $ending == 'exiting on a signal' ]]; then
    echo "WARNING: kokewm ended on a signal (Ctrl+C, pkill or the time limit), not by closing its window"
  fi
  local mod
  mod=$(mod_of "$log")
  echo "kokeWM's Mod: ${mod:-not logged}; the host passed its shortcuts to kokeWM's window" \
    "$(grep -c 'the host leaves its shortcuts to the window' "$log" 2>/dev/null) times and" \
    "took them back $(grep -c 'the host takes its shortcuts again' "$log" 2>/dev/null) times"
  if $interactive; then
    echo "configuration reloads: $(grep -c ': configuration reloaded' "$log" 2>/dev/null)" \
      "applied, $(grep -c 'the configuration is not reloaded' "$log" 2>/dev/null) refused" \
      "(the current one stayed)"
  fi
  local build
  build=$(grep -m1 -o 'kokewm starting build=[^ ]*' "$log" 2>/dev/null)
  if [[ ${build#kokewm starting build=} != "$tree_id" ]]; then
    echo "WARNING: kokewm logged ${build:-no build}, not the tree's build $tree_id"
  fi
  local line
  for line in 'host buffer format ' ' exit status='; do
    grep -m1 -F -e "$line" "$log" 2>/dev/null || echo "no line with '$line'"
  done
  local unexpected
  unexpected=$(grep -E '^[^ ]+ +(WARN|ERROR) ' "$log" 2>/dev/null | grep -v -E "$ALLOWED")
  echo "WARN and ERROR lines outside the allowlist: $(grep -c . <<<"$unexpected")" \
    "(allowed WARN: $(grep -c -E "$ALLOWED" "$log" 2>/dev/null))"
  [[ -z $unexpected ]] || head -n 5 <<<"$unexpected"
  if [[ -r $dir/stats.log ]]; then
    awk '
      {
        delete f
        for (i = 1; i <= NF; i++) {
          eq = index($i, "=")
          f[substr($i, 1, eq - 1)] = substr($i, eq + 1)
        }
        outcome[f["outcome"]]++
        if ("ack" in f) acks++
        if (f["in_flight"] + 0 > max_in_flight) max_in_flight = f["in_flight"] + 0
        if ("host_commit" in f) {
          if (f["host_commit"] + 0 != commits + 1) unordered++
          commits = f["host_commit"] + 0
        }
      }
      END {
        printf "stats: %d lines; submitted %d, skipped %d, exhausted %d, bufferless %d; acks %d; largest in_flight %d\n",
          NR, outcome["submitted"], outcome["skipped"], outcome["exhausted"], outcome["bufferless"],
          acks, max_in_flight
        printf "host commits: %d (lines whose host_commit does not follow the previous one: %d)\n",
          commits, unordered
      }' "$dir/stats.log"
  else
    echo "no stats"
  fi
  # A configure is answered by the commit that acks its serial; one that a later configure
  # replaced before kokewm answered is acked with it (xdg-shell), not on its own.
  awk -v log_file="$log" '
    FILENAME == log_file && / host configure / {
      for (i = 1; i <= NF; i++) if ($i ~ /^serial=/) configured[substr($i, 8)] = 1
      next
    }
    FILENAME == log_file && / host window geometry changed / {
      delete f
      for (i = 1; i <= NF; i++) {
        eq = index($i, "=")
        if (eq) f[substr($i, 1, eq - 1)] = substr($i, eq + 1)
      }
      changes++
      dw = f["buffer_width"] - f["width"] * f["scale"]
      dh = f["buffer_height"] - f["height"] * f["scale"]
      if (dw > 0.5001 || dw < -0.5001 || dh > 0.5001 || dh < -0.5001) off++
      next
    }
    FILENAME != log_file {
      for (i = 1; i <= NF; i++) if ($i ~ /^ack=/) acked[substr($i, 5)] = 1
    }
    END {
      for (s in configured) {
        n++
        if (s in acked) answered++
      }
      printf "configures: %d, acked by a commit of their own: %d\n", n, answered
      printf "geometry changes: %d; buffer size not round(logical size x scale): %d\n", changes, off
    }' "$log" "$dir/stats.log" 2>/dev/null
  # The --run clients (U1), the [[startup]] services (U3) and the programs of bindings.
  echo "clients started: $(grep -c ' started client ' "$log" 2>/dev/null)"
  grep -o -E '(client|service|program) exited pid=[0-9]+ .*|^nested-run: .*' "$log" 2>/dev/null
  echo "steps noted: $(grep -c -v '^#' "$dir/steps.log" 2>/dev/null)"
}

# Runs kokewm with the host buffer modifiers $1; sets rc.
run() {
  local modifiers=$1 stamp dir
  stamp=$(date +%Y%m%d-%H%M%S)
  dir=$PWD/$RUNS_DIR/$stamp-$(run_name "$modifiers")
  local rt=$dir/rt
  ((${#rt} <= MAX_RUNTIME_DIR_LEN)) || die "the runtime directory $rt is too long for sockets"
  command_of "$dir" "$modifiers"
  echo
  if $interactive; then
    echo "== $(title "$modifiers"): kokeWM's window on the desktop, to use with the"
    echo "   keyboard and the mouse, with foot, gtk4-demo, firefox (a throwaway profile) and thunar"
    echo "   directory: ${dir#"$PWD"/}"
    echo "   While kokeWM's window has the focus, the desktop passes it all its shortcuts and Mod"
    echo "   is Super; click another window to get the desktop's shortcuts back."
    echo "   kokeWM reads ${dir#"$PWD"/}/config/config.toml again each time it is saved."
    echo "   The run ends when you close the kokeWM window or press Mod+Shift+E in it twice"
    echo "   within 2 s, or by itself after $((limit / 60)) minutes."
  else
    echo "== $(title "$modifiers"): kokeWM's window on the desktop, with foot, gtk4-demo,"
    echo "   vkcube and weston-simple-dmabuf-feedback"
    echo "   directory: ${dir#"$PWD"/}"
    echo "   weston-simple-dmabuf-feedback fills kokeWM's window and hides the others: it ends and"
    echo "   starts again every few seconds, $FEEDBACK_RUNS times (about $((FEEDBACK_RUNS * 3)) s), then is gone for good"
    echo "   (by design, not a crash) and foot, gtk4-demo and vkcube show."
    echo "   The run ends when you close the kokeWM window, or by itself after $((limit / 60)) minutes."
  fi
  echo "   While it runs, press Enter here at each operation, after a note if you like"
  echo "   (\"drag to DP-2\"): the time goes to steps.log. Ctrl+C here ends kokewm."
  # Keys typed before must not start the run (on a terminal; a pipe's lines are meant).
  take_typed_ahead
  # Ctrl+C here ends the script at once: nothing is set up yet.
  trap - INT
  if ! read -r -p "   Press Enter to start (Ctrl+C stops here). "; then
    interrupts=$((interrupts + 1))
  fi
  trap 'interrupts=$((interrupts + 1))' INT
  if ((interrupts + hangups)); then
    rc=130
    return
  fi

  mkdir -p "$dir" || die "cannot create $dir"
  mkdir -m 0700 "$rt" || die "cannot create $rt"
  cp "$SELF" "$dir/"
  ! $interactive || write_session "$dir" || die "cannot write the session's files in $dir"
  printf '%q ' "${cmd[@]}" >"$dir/cmd.txt"
  echo >>"$dir/cmd.txt"
  env "${run_env[@]}" env | grep -E "$ENV_KEPT" | sort >"$dir/env.txt"
  {
    echo "start: $(date --iso-8601=seconds)"
    echo "clocks: $(stamp)"
    echo "tree: $tree_id"
    echo "host: $host"
    echo "modifiers: $modifiers"
  } >"$dir/start.txt"
  echo "# UTC time as in kokewm.log, CLOCK_MONOTONIC s as in stats.log (ns there), note" \
    >"$dir/steps.log"
  snapshot_session >"$dir/session-before.txt"

  rc=0
  local why=
  # kokewm would start with its built-in defaults, without the clients, from a file it
  # refuses.
  if $interactive && ! "$SUBJECT" --check-config --config-dir "$dir/config" </dev/null \
    >"$dir/check-config.txt" 2>&1; then
    rc=1 why="the subject refuses the session's config.toml (see check-config.txt)"
  fi
  if ((rc == 0)) && ! start_bus "$rt" "$dir"; then
    rc=1 why="the session bus did not start (see dbus.log)"
  fi
  if ((rc == 0 && interrupts + hangups)); then
    rc=130 why='interrupted before the start'
  fi
  if ((rc == 0)); then
    # The subject's reaper (R-03) runs the command, passes TERM on to it, KILLs its process
    # group on USR1, and ends by their identity what kokewm leaves (cleanup.txt).
    "$SUBJECT" --reap-leftovers "$dir/cleanup.txt" -- "${cmd[@]}" </dev/null \
      >"$dir/stdout.log" 2>"$dir/kokewm.log" &
    local pid=$!
    echo "   started at $(date +%H:%M:%S)"
    if $interactive; then
      echo "   kokeWM reads $dir/config/config.toml again each time it is saved"
    fi
    note_steps "$dir/steps.log" "$pid" "$dir/kokewm.log"
    # The wait returns early on a trapped signal while the child is not reaped yet.
    while :; do
      wait "$pid"
      rc=$?
      kill -0 "$pid" 2>/dev/null || break
    done
  else
    echo "not started: $why" | tee "$dir/not-started.txt"
  fi
  echo "$rc" >"$dir/exit-code"
  stop_bus
  snapshot_session >"$dir/session-after.txt"
  {
    if [[ -e $dir/not-started.txt ]]; then
      echo "$(title "$modifiers"): not started"
      cat "$dir/not-started.txt"
    else
      summarize "$dir" "$modifiers" "$rc"
    fi
    if ! cmp -s "$dir/session-before.txt" "$dir/session-after.txt"; then
      echo "WARNING: the session's mounts or portal/gvfs processes changed:"
      diff "$dir/session-before.txt" "$dir/session-after.txt"
    fi
    if [[ -s $dir/cleanup.txt ]]; then
      echo "leftover clients were ended (cleanup.txt)"
    fi
  } >"$dir/summary.txt" 2>&1
  echo
  cat "$dir/summary.txt"
  take_typed_ahead "$dir/steps.log"
}

main() {
  local dry=false modifiers=all
  local usage='usage: scripts/nested-run.sh [--dry-run] [--interactive] [--modifiers all|linear|tiled|ccs]'
  while (($#)); do
    case $1 in
      --dry-run)
        dry=true
        shift ;;
      --interactive)
        interactive=true limit=$U3_LIMIT
        shift ;;
      --modifiers)
        [[ ${2:-} =~ ^(all|linear|tiled|ccs)$ ]] || die "$usage"
        modifiers=$2
        shift 2 ;;
      *) die "$usage" ;;
    esac
  done

  tree_id=$(scripts/tty-run.sh --build-id) || die "cannot compute the build ID"
  host=$(host_socket)
  precheck "$modifiers"

  if $dry; then
    local dir
    dir=$RUNS_DIR/YYYYmmdd-HHMMSS-$(run_name "$modifiers")
    command_of "$PWD/$dir" "$modifiers"
    echo
    echo "== $(title "$modifiers")"
    echo "   directory: $dir (with rt/, kokewm's runtime directory and session bus)"
    if $interactive; then
      echo "   ends when the kokeWM window is closed or Mod+Shift+E is pressed in it twice, or by" \
        "itself within $((limit + KOKEWM_GRACE + KOKEWM_KILL_AFTER)) s"
    else
      echo "   ends when the kokeWM window is closed, or by itself within" \
        "$((limit + KOKEWM_GRACE + KOKEWM_KILL_AFTER)) s"
    fi
    echo "   command: $(printf '%q ' "${cmd[@]}")"
    if $interactive; then
      echo "   clients ([[startup]] of config.toml): foot (sh), gtk4-demo, firefox (a throwaway" \
        "profile in ff/, on page.html) and thunar"
      echo "   kokeWM reads $dir/config/config.toml again each time it is saved"
      echo "   the run writes these files, then the subject checks config.toml (--check-config):"
      show_session "$PWD/$dir"
    fi
    echo
    echo "the session snapshot the run compares before and after:"
    snapshot_session | sed 's/^/   /'
    echo
    if ((failed_checks)); then
      echo "dry run: $failed_checks pre-checks failed; a real run would not start"
      return 1
    fi
    echo "dry run: the pre-checks passed"
    return 0
  fi

  ((failed_checks == 0)) || die "$failed_checks pre-checks failed; nothing was started"
  run "$modifiers"
  echo
  if ((rc != 0)); then
    echo "kokewm exited with $rc; tell the agent the directory under $RUNS_DIR."
    return 1
  fi
  echo "done; tell the agent the directory under $RUNS_DIR and what you saw."
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  main "$@"
fi
