#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs kokeWM as the user's whole session for U4, the trial of daily use (M2 plan 7.7;
# decision 10 (a): Wayfire logged out, kokeWM alone on the login's session bus, with its
# environment imported into the user's service managers). The user runs it from a VT login,
# never from a desktop or over ssh. Usage:
#   scripts/u4-session.sh [--dry-run] --build session|release
# One session per call, until kokeWM ends (no time limit).
#
# The subject is target/tty-subject/<build>/kokewm, built beforehand from the repository
# root, the session build as for the TTY sessions (tty-run.sh's header: optimized, with the
# overflow checks and debug assertions kept), the release one (without them) with --release
# instead of --profile session, each with its kokectl, and the C# policy's host published
# beside them from the same tree (scripts/policy-host.sh):
#   id=$(scripts/tty-run.sh --build-id) &&
#     KOKEWM_BUILD_ID=$id CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked \
#       --profile session|--release -p kokewm -p kokectl &&
#     echo "$id" >target/tty-subject/BUILD &&
#     scripts/policy-host.sh publish
# A subject that is not the build of the tree as it is now is only noted: its log names the
# build it is.
#
# kokewm reads the user's own configuration directory, $XDG_CONFIG_HOME/kokewm (else
# ~/.config/kokewm): config.toml, made from the U4 drafts, and outputs.toml (kokewm writes it
# from its defaults at its start when there is none, and `kokectl output ... --save` rewrites
# it). This script only reads it. kokewm gets it by name (--config-dir), and so the user's
# state and cache directories too, $XDG_STATE_HOME/kokewm (else ~/.local/state/kokewm) and
# $XDG_CACHE_HOME/kokewm (else ~/.cache/kokewm): with --config-dir alone it would keep no
# state and no cache (m3-plan 4.6). This script neither reads nor writes them. What
# config.toml starts is kokewm's: the policy host of [policy] host (the C# host as
# published to target/tty-subject/policy/, whose section `scripts/policy-host.sh section`
# prints, and the pre-checks too while config.toml names none; without one, kokeWM's
# built-in policy), fcitx5 through [ime], the [[startup]] programs.
#
# kokewm logs at info (KOKEWM_LOG overrides it), without --stats, so that a day's log stays
# small; kokeWM itself logs a census line every 15 minutes and at its exit (the curve that
# stands for an 8-hour soak, plan 3.41). The programs kokeWM starts write to its log too.
#
# Each run writes target/u4-runs/<YYYYmmdd-HHMMSS>/ (target/u4-runs/latest points at the
# newest): this script, cmd.txt, env.txt (the variables that can matter to kokewm), start.txt,
# config/ (config.toml and outputs.toml as kokewm read them at its start), check-config.txt,
# imported-before.txt and imported-after.txt (the variables kokewm imports, as the user's
# systemd manager had them before and after the run: a crash leaves them imported, and the
# summary then says how to put them back; no imported-after.txt when the manager could not
# be read after the run, and no start when it could not be read before), stdout.log,
# kokewm.log, kokewm.pid, notes.txt (for the user's notes during the day), exit-code,
# kernel.log, coredumps.txt (since the start), census.txt (a row per census line),
# cleanup.txt and summary.txt. A run that was not started has not-started.txt instead of
# logs. kokewm runs under the subject's reaper (`--reap-leftovers`; M2's Codex review R-03),
# which adopts what kokewm leaves (clients that outlive it) and ends it by the processes'
# identity when kokewm has ended: TERM, KILL 2 s later; cleanup.txt is its report.
#
# --dry-run starts nothing and writes nothing: it prints the pre-checks, the command, the
# run's directory and the ways out, and exits with 1 if a pre-check failed (a real run would
# refuse to start).
#
# Sourced (the e2e tests), it defines its functions and runs nothing.
set -uo pipefail
self=$(realpath "${BASH_SOURCE[0]}")
readonly SELF=$self
cd "$(dirname "$SELF")/.." || exit 2

readonly SUBJECTS=target/tty-subject
readonly BUILD_FILE=$SUBJECTS/BUILD
# The C# default policy's host as the sessions take it (M2 W7): POLICY_HOST_DIR,
# POLICY_HOST_DLL and policy_host_section.
# shellcheck source=scripts/policy-host.sh
source scripts/policy-host.sh || exit 2
readonly RUNS_DIR=target/u4-runs
readonly LOG_FILTER=${KOKEWM_LOG:-info}
# Run by sh -c: writes its pid, which the exec keeps, to the file $0, then runs the command.
# shellcheck disable=SC2016
readonly WRITE_PID_AND_EXEC='echo "$$" >"$0" && exec "$@"'
# The variables env.txt keeps: a login's environment may hold private values.
readonly ENV_KEPT='^(HOME|PATH|USER|LANG|LC_[A-Z_]+|TERM|NO_COLOR|XDG_[A-Z_]+|XCURSOR_[A-Z_]+|WAYLAND_[A-Z_]+|DISPLAY|DBUS_SESSION_BUS_ADDRESS|VK_[A-Z_]+|MESA_[A-Z_]+|ANV_[A-Z_]+|INTEL_[A-Z_]+|KOKEWM_[A-Z_]+|RUST_[A-Z_]+)='
# The lines that tell how the session stopped (app::stop, app::tty, app::actions, app::ipc::shell).
readonly ENDINGS='exiting on a binding|exiting on kokectl'\''s request|exiting on a signal|the session failed'
# The session's variables kokewm imports into the user's service managers at its start and
# puts back at its exit (app::env_import): a crash leaves them imported.
readonly IMPORTED='^(WAYLAND_DISPLAY|DISPLAY|XDG_CURRENT_DESKTOP|XCURSOR_THEME|XCURSOR_SIZE|XMODIFIERS|QT_IM_MODULES)='

# A Ctrl+C (on this VT after Alt+SysRq+R, or of the login) reaches kokewm too, which ends on
# it; the script waits for that. Ctrl+Z would stop the script with kokewm running on, and
# Ctrl+\ would end it without its summary: both are ignored (kokewm inherits it).
interrupted=false
trap 'interrupted=true' INT TERM HUP
trap '' TSTP QUIT

die() {
  echo "u4-session: $*" >&2
  exit 2
}

# The configuration directory kokewm reads without --config-dir. A base directory that is
# not an absolute path counts for nothing, as for kokewm.
config_dir_of() {
  local base=${XDG_CONFIG_HOME:-}
  [[ $base == /* ]] || base=$HOME/.config
  echo "$base/kokewm"
}

# The state and cache directories kokewm uses without --config-dir.
state_dir_of() {
  local base=${XDG_STATE_HOME:-}
  [[ $base == /* ]] || base=$HOME/.local/state
  echo "$base/kokewm"
}

cache_dir_of() {
  local base=${XDG_CACHE_HOME:-}
  [[ $base == /* ]] || base=$HOME/.cache
  echo "$base/kokewm"
}

# The session bus of the login: DBUS_SESSION_BUS_ADDRESS, or the user manager's socket in
# the runtime directory; nothing without either.
session_bus() {
  if [[ -n ${DBUS_SESSION_BUS_ADDRESS:-} ]]; then
    echo "$DBUS_SESSION_BUS_ADDRESS"
  elif [[ -n ${XDG_RUNTIME_DIR:-} && -S $XDG_RUNTIME_DIR/bus ]]; then
    echo "unix:path=$XDG_RUNTIME_DIR/bus"
  fi
}

# The environment (for env) and the full command of a run in directory $1, into run_env and
# cmd. kokewm writes its pid to kokewm.pid. It runs in the foreground: a Ctrl+C reaches it.
command_of() {
  local dir=$1
  local vk_driver=${VK_DRIVER_FILES:-}
  [[ -n $vk_driver ]] || vk_driver=$("$subject" --vulkan-driver 2>/dev/null | sed -n '2p' || true)
  run_env=(-u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY RUST_BACKTRACE=1 NO_COLOR=1
    DBUS_SESSION_BUS_ADDRESS="$bus"
    VK_LOADER_LAYERS_DISABLE='~implicit~'
    KOKEWM_LOG="$LOG_FILTER")
  [[ -z $vk_driver ]] || run_env+=(VK_DRIVER_FILES="$vk_driver")
  cmd=(env "${run_env[@]}"
    sh -c "$WRITE_PID_AND_EXEC" "$dir/kokewm.pid"
    "$subject" --backend tty --config-dir "$config_dir" --state-dir "$(state_dir_of)"
    --cache-dir "$(cache_dir_of)" --census-check)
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

# Reports what is fine either way, but worth knowing.
note() {
  echo "  note  $*"
}

# The pids of the user's processes named exactly $1, space-separated.
running() {
  pgrep -u "$(id -u)" -x "$1" | paste -sd ' ' -
}

# The raw value of key $3 in the table [$2] of the TOML file $1 (the text after `=` on its
# line, without a comment or blanks after it; a comment right after true or false too), or
# nothing: enough for the notes on the user's config.toml, which the subject's
# --check-config reads properly.
toml_value() {
  awk -v table="[$2]" -v key="$3" '
    /^[[:space:]]*\[/ { header = $0; sub(/#.*/, "", header); gsub(/[[:space:]]/, "", header); current = header; next }
    current == table {
      line = $0
      sub(/^[[:space:]]+/, "", line)
      if (index(line, key) != 1) next
      rest = substr(line, length(key) + 1)
      if (rest !~ /^[[:space:]]*=/) next
      sub(/^[[:space:]]*=[[:space:]]*/, "", rest)
      if (rest ~ /^(true|false)[[:space:]]*#/) sub(/[[:space:]]*#.*$/, "", rest)
      sub(/[[:space:]]+#.*$/, "", rest)
      sub(/[[:space:]]+$/, "", rest)
      print rest
      exit
    }' "$1" 2>/dev/null
}

# The strings of a TOML array of strings $1 (an argument vector), one per line.
toml_strings() {
  grep -o '"[^"]*"' <<<"$1" | sed 's/^"//; s/"$//'
}

# The pre-checks of a run of the subject with the configuration directory.
# shellcheck disable=SC2319 # each report $? reports the condition just before it
precheck() {
  local terminal var pids built config=$config_dir/config.toml
  echo "pre-checks:"
  terminal=$(tty 2>/dev/null) || terminal='not a terminal'
  [[ $terminal =~ ^/dev/tty[0-9]+$ ]]
  report $? "on a VT (tty: $terminal)"
  [[ ${XDG_SESSION_TYPE:-} == tty ]]
  report $? "a TTY login (XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset})"
  for var in WAYLAND_DISPLAY DISPLAY SSH_CONNECTION; do
    [[ -z ${!var:-} ]]
    report $? "$var is not set"
  done
  pids=$(running wayfire)
  [[ -z $pids ]]
  report $? "no Wayfire runs (decision 10 (a): log out of Wayfire first)${pids:+ (running: $pids)}"
  pids=$(running kokewm)
  [[ -z $pids ]]
  report $? "no kokewm runs${pids:+ (running: $pids)}"
  pids=$(running fcitx5)
  [[ -z $pids ]]
  report $? "no fcitx5 runs (kokeWM starts its own through [ime])${pids:+ (running: $pids)}"
  pids=$(pgrep -u "$(id -u)" -f '^/usr/lib/xdg-desktop-portal' | paste -sd ' ' -)
  [[ -z $pids ]] || note "portals run from before (pids $pids), with the environment of the" \
    "session they started in: systemctl --user stop 'xdg-desktop-portal*' (D-Bus starts them" \
    "again for kokeWM)"
  [[ -n ${XDG_RUNTIME_DIR:-} && -d ${XDG_RUNTIME_DIR:-} ]]
  report $? "the runtime directory is there (XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-unset})"
  [[ -n $bus ]]
  report $? "the login's session bus is there (${bus:-neither DBUS_SESSION_BUS_ADDRESS nor \$XDG_RUNTIME_DIR/bus})"
  [[ -x $subject ]]
  report $? "the subject $subject is built"
  if [[ -x $subject ]]; then
    built=$(cat "$BUILD_FILE" 2>/dev/null) || built=none
    if [[ $built == "$tree_id" ]] && grep -q -a -F -- "$tree_id" "$subject" 2>/dev/null; then
      echo "  ok    it is the build of the source tree as it is now ($tree_id)"
    else
      note "it is not the build of the source tree as it is now ($BUILD_FILE: $built, tree:" \
        "$tree_id); its log names the build it is"
    fi
    grep -q -a -F -- '--reap-leftovers' "$subject" 2>/dev/null
    report $? "the subject has the reaper of what kokewm leaves (--reap-leftovers; builds of M3-0 on)"
  fi
  if [[ -f $config ]]; then
    echo "  ok    the configuration $config is there"
  else
    report 1 "the configuration $config is there (install the U4 drafts there first)"
  fi
  if [[ -x $subject && -f $config ]]; then
    "$subject" --check-config --config-dir "$config_dir" </dev/null >/dev/null 2>&1
    report $? "kokewm --check-config takes $config_dir"
  fi
  if [[ -f $config_dir/outputs.toml ]]; then
    echo "  ok    the monitors' profiles $config_dir/outputs.toml are there"
  else
    note "no $config_dir/outputs.toml: kokewm writes one from its defaults at its start"
  fi
  [[ -f $config ]] && precheck_config "$config" "${built:-none}"
  local portals=${XDG_CONFIG_HOME:-}
  [[ $portals == /* ]] || portals=$HOME/.config
  portals+=/xdg-desktop-portal/kokewm-portals.conf
  # The user's path is checked whole, as the installer does: a newline in it splits the lines
  # of portal_config_dirs.
  if [[ -f $portals ]] || portals_configured; then
    echo "  ok    a kokewm-portals.conf is in xdg-desktop-portal's configuration directories"
  else
    note "no kokewm-portals.conf in xdg-desktop-portal's configuration directories:" \
      "scripts/install-session.sh installs one, or by hand: install -D -m 644" \
      "data/kokewm-portals.conf $(printf %q "$portals")"
  fi
}

# The directories xdg-desktop-portal (1.22) reads its configuration from by the XDG
# variables a session has, a line each, in its order: the user's configuration directory,
# each of XDG_CONFIG_DIRS (/etc/xdg when unset or empty), its own /etc/xdg-desktop-portal,
# the user's data directory, each of XDG_DATA_DIRS (/usr/local/share and /usr/share when
# unset or empty), its own /usr/share/xdg-desktop-portal. A relative directory counts for
# nothing, as for kokewm's own directories. Its development override XDG_DESKTOP_PORTAL_DIR
# (named in its binary) is not followed. The tests' seam KOKEWM_PORTAL_OWN_DIRS, when not
# empty, gives its own two in their places, `:` between them: the first the /etc one's, the
# second the /usr/share one's (a missing, empty or relative one gives nothing, and one after
# the second counts for nothing), so that a package's kokewm-portals.conf there hides nothing
# from the tests. (The same function is in scripts/install-session.sh,
# scripts/kokewm-session.sh, which is installed alone, and scripts/u4-session.sh.)
portal_config_dirs() {
  local base dir dirs own
  IFS=: read -r -a own \
    <<<"${KOKEWM_PORTAL_OWN_DIRS:-/etc/xdg-desktop-portal:/usr/share/xdg-desktop-portal}"
  base=${XDG_CONFIG_HOME:-}
  [[ $base == /* ]] || base=$HOME/.config
  echo "$base/xdg-desktop-portal"
  IFS=: read -r -a dirs <<<"${XDG_CONFIG_DIRS:-/etc/xdg}"
  for dir in "${dirs[@]}"; do
    [[ $dir != /* ]] || echo "${dir%/}/xdg-desktop-portal"
  done
  [[ ${own[0]-} != /* ]] || echo "${own[0]}"
  base=${XDG_DATA_HOME:-}
  [[ $base == /* ]] || base=$HOME/.local/share
  echo "$base/xdg-desktop-portal"
  IFS=: read -r -a dirs <<<"${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
  for dir in "${dirs[@]}"; do
    [[ $dir != /* ]] || echo "${dir%/}/xdg-desktop-portal"
  done
  [[ ${own[1]-} != /* ]] || echo "${own[1]}"
}

# Whether a kokewm-portals.conf is in one of portal_config_dirs.
portals_configured() {
  local dir
  while IFS= read -r dir; do
    [[ ! -f $dir/kokewm-portals.conf ]] || return 0
  done < <(portal_config_dirs)
  return 1
}

# The notes on what the configuration $1 starts with the subject of build $2: the policy
# host (the C# host published from the subject's tree, or one of another tree, whose
# contract may differ), the input method, X, and the import of the environment.
precheck_config() {
  local config=$1 build=$2 host arg missing=() program section published
  published=$(realpath -m -- "$POLICY_HOST_DIR/$POLICY_HOST_DLL")
  host=$(toml_value "$config" policy host)
  if [[ -z $host ]]; then
    note "no [policy] host: kokeWM's built-in policy places the windows (no workspaces)"
    if section=$(policy_host_section "$POLICY_HOST_DIR" "$build"); then
      note "the C# host is published for the subject's build; config.toml takes it with:"
      grep -v '^#' <<<"$section" | sed 's/^/          /'
    fi
  else
    while IFS= read -r arg; do
      [[ $arg != */* || -e $arg ]] || missing+=("$arg")
    done < <(toml_strings "$host")
    program=$(toml_strings "$host" | head -n 1)
    if ((${#missing[@]})); then
      note "the policy host ${missing[0]} is not there: kokeWM falls back to its built-in policy"
    elif ! command -v "$program" >/dev/null; then
      note "the policy host's program $program is not installed: kokeWM falls back to its built-in policy"
    else
      echo "  ok    the policy host is there ([policy] host: $(toml_strings "$host" | grep / | paste -sd ' ' -))"
      if grep -q -x -F -- "$published" < <(toml_strings "$host") &&
        ! policy_host_section "$POLICY_HOST_DIR" "$build" >/dev/null; then
        note "the C# host in $POLICY_HOST_DIR is not published from the subject's build ($build):" \
          "its contract may differ from kokeWM's (scripts/policy-host.sh publish)"
      fi
    fi
  fi
  if [[ $(toml_value "$config" ime enabled) == false ]]; then
    note "no input method ([ime] enabled = false)"
  else
    program=$(toml_strings "$(toml_value "$config" ime command)" | head -n 1)
    program=${program:-fcitx5}
    if command -v "$program" >/dev/null; then
      echo "  ok    the input method $program is installed ([ime])"
    else
      note "the input method $program is not installed: kokeWM runs without one"
    fi
  fi
  if [[ $(toml_value "$config" xwayland enabled) == false ]]; then
    note "no X clients ([xwayland] enabled = false)"
  elif command -v xwayland-satellite >/dev/null; then
    echo "  ok    xwayland-satellite is installed (X clients, [xwayland])"
  else
    note "xwayland-satellite is not installed: X clients cannot connect"
  fi
  if [[ $(toml_value "$config" session import_environment) == false ]]; then
    note "the configuration does not import the session's environment: what systemd and D-Bus" \
      "start (the portals) does not reach kokeWM ([session] import_environment = false)"
  else
    echo "  ok    the configuration imports the session's environment ([session] import_environment)"
  fi
}

# The VT to go to from this one.
other_vt() {
  if [[ ${XDG_VTNR:-} == 2 ]]; then echo 3; else echo 2; fi
}

# The ways out of the session, for the user, before it starts.
ways_out() {
  local vt
  vt=$(other_vt)
  echo "   Ways out, in order:"
  echo "   1. Mod+Shift+E twice within 2 s: kokeWM ends, and every program in it."
  echo "   2. Ctrl+Alt+F$vt shows VT $vt: log in there; pkill -TERM -x kokewm ends kokeWM."
  echo "   3. If Ctrl+Alt+F$vt does nothing within 2 s, kokeWM hangs: Alt+SysRq+R, then Ctrl+C at"
  echo "      once (type nothing else after Alt+SysRq+R: the keys reach this VT too); or"
  echo "      Alt+SysRq+R, Ctrl+Alt+F$vt, log in, pkill -TERM -x kokewm (-KILL after 10 s)."
  echo "   If kokeWM crashes, every program in it ends with it, terminals too: save your work"
  echo "   often. The summary lists the core dumps (coredumpctl info kokewm)."
  echo "   Back to Wayfire: when this script has ended, log out of this VT and start Wayfire as"
  echo "   you usually do."
}

# What the session is, for the user and the dry run, with its directory $1.
describe() {
  local dir=$1
  echo
  echo "== U4: kokeWM as your whole session ($build build), with your configuration"
  echo "   $config_dir; until you end it"
  echo "   directory: $dir ($RUNS_DIR/latest points at it)"
  echo "   notes: echo \"\$(date +%H:%M) what you saw\" >>$PWD/$RUNS_DIR/latest/notes.txt"
  echo "   The three monitors go dark for a few seconds at its start (a modeset each)."
}

# Drops what was typed on this VT and not read yet (after an Alt+SysRq+R the keys typed
# into kokewm reach the VT too), so that it starts nothing.
flush_input() {
  [[ -t 0 ]] || return 0
  while read -r -s -t 0.05 -n 1024 _; do :; done
}

# Writes the variables kokewm imports, as the user's systemd manager has them now, to the
# file $1 (empty: the manager has none of them). Fails, writing nothing, when the manager
# does not tell its environment.
manager_snapshot() {
  local all
  all=$(systemctl --user show-environment 2>/dev/null) || return 1
  { grep -E "$IMPORTED" <<<"$all" || :; } | sort >"$1"
}

# What puts the imported variables back as in the file $1 (before the run) from the file $2
# (after it), a command a line. Each line of the files is as systemd shows it, a name and a
# value it quotes for the shell when needed (KEY=$'a;b'): a command takes it as it is.
restore_commands() {
  awk -F= '
    NR == FNR { before[$1] = $0; next }
    { after[$1] = $0 }
    END {
      for (key in after) if (!(key in before)) print "systemctl --user unset-environment " key
      for (key in before) if (before[key] != after[key]) print "systemctl --user set-environment " before[key]
    }' "$1" "$2" | sort
}

# The census lines of kokewm's log $1 as a table: the time (UTC, as the log), why, the
# line's number, the seconds since the start, the resident memory, the open files, and the
# clients, surfaces and toplevels of the census.
census_table() {
  awk '
    BEGIN { print "time at n uptime_s rss_kib fds clients surfaces toplevels" }
    / census at=/ {
      delete f
      delete kind
      for (i = 1; i <= NF; i++) {
        eq = index($i, "=")
        if (eq) f[substr($i, 1, eq - 1)] = substr($i, eq + 1)
      }
      n = split(f["kinds"], kinds, ",")
      for (i = 1; i <= n; i++) {
        split(kinds[i], pair, ":")
        split(pair[2], tally, "/")
        kind[pair[1]] = tally[1]
      }
      printf "%s %s %s %s %s %s %d %d %d\n", substr($1, 12, 8), f["at"], f["n"], f["uptime_s"],
        f["rss_kib"], f["fds"], kind["clients"], kind["surfaces"], kind["toplevels"]
    }' "$1" 2>/dev/null
}

# The summary of the run in $1 that ended with exit code $2.
summarize() {
  local dir=$1 rc=$2 log=$1/kokewm.log
  echo "u4 ($build): exit code $rc"
  local ending
  if ending=$(grep -m1 -o -E "$ENDINGS" "$log" 2>/dev/null); then
    echo "how it ended: $ending"
  elif ((rc > 128)); then
    echo "how it ended: no line tells; exit code $rc is signal $((rc - 128)) (a crash? see coredumps.txt)"
  else
    echo "how it ended: no line tells"
  fi
  local build_line
  build_line=$(grep -m1 -o 'kokewm starting build=[^ ]*' "$log" 2>/dev/null)
  echo "build: ${build_line#kokewm starting build=}"
  local lines intervals exits uptime
  lines=$(grep -c ' census at=' "$log" 2>/dev/null)
  intervals=$(grep -c ' census at=interval ' "$log" 2>/dev/null)
  exits=$(grep -c ' census at=exit ' "$log" 2>/dev/null)
  uptime=$(grep ' census at=' "$log" 2>/dev/null | tail -n 1 | grep -o 'uptime_s=[0-9]*' | cut -d= -f2)
  uptime=${uptime:-0}
  if ((uptime >= 3600)); then
    uptime="$((uptime / 3600)) h $(printf %02d $((uptime % 3600 / 60))) min"
  else
    uptime="$((uptime / 60)) min"
  fi
  echo "census lines: $lines ($intervals every 15 minutes, $exits at the exit), over $uptime"
  [[ ! -s $dir/census.txt ]] || sed 's/^/  /' "$dir/census.txt" | head -n 3
  ((lines <= 2)) || sed 's/^/  /' "$dir/census.txt" | tail -n 1
  grep -m1 -o 'exit status=.*' "$log" 2>/dev/null || echo "no exit line"
  echo "WARN lines: $(grep -c -E '^[^ ]+ +WARN ' "$log" 2>/dev/null), ERROR lines:" \
    "$(grep -c -E '^[^ ]+ +ERROR ' "$log" 2>/dev/null)"
  grep -m5 -E '^[^ ]+ +ERROR ' "$log" 2>/dev/null | cut -c1-200
  echo "clients started: $(grep -c ' started client ' "$log" 2>/dev/null)"
  grep -o -E '(service|program) exited pid=[0-9]+ .*|gave up .*' "$log" 2>/dev/null | head -n 10
  if [[ ! -s $dir/coredumps.txt ]] || grep -q 'No coredumps found' "$dir/coredumps.txt"; then
    echo "core dumps since the start: none"
  else
    echo "core dumps since the start (coredumpctl info PID tells more):"
    sed 's/^/  /' "$dir/coredumps.txt"
  fi
  echo "notes: $(grep -c -v '^#' "$dir/notes.txt" 2>/dev/null) lines"
  [[ ! -s $dir/cleanup.txt ]] || echo "leftover clients were ended (cleanup.txt)"
  if [[ ! -e $dir/imported-after.txt ]]; then
    echo "WARNING: systemd's environment could not be read after the run; before Wayfire,"
    echo "compare systemctl --user show-environment with imported-before.txt (or log out of"
    echo "every session)"
  elif ! cmp -s "$dir/imported-before.txt" "$dir/imported-after.txt"; then
    echo "WARNING: the session's variables kokewm imported are still in systemd's environment"
    echo "(it did not end cleanly). Before Wayfire, put them back (or log out of every session):"
    restore_commands "$dir/imported-before.txt" "$dir/imported-after.txt" | sed 's/^/  /'
  fi
}

# Runs the session in a new directory; sets rc.
run() {
  local stamp dir
  stamp=$(date +%Y%m%d-%H%M%S)
  dir=$RUNS_DIR/$stamp
  command_of "$PWD/$dir"
  describe "$dir"
  ways_out
  flush_input
  # Ctrl+C here ends the script at once: nothing is set up yet.
  trap - INT
  if ! read -r -p "   Press Enter to start (Ctrl+C stops here). "; then
    interrupted=true
  fi
  trap 'interrupted=true' INT
  if $interrupted; then
    rc=130
    return
  fi

  mkdir -p "$dir/config" || die "cannot create $dir"
  cp "$SELF" "$dir/"
  ln -sfn "$stamp" "$RUNS_DIR/latest"
  printf '%q ' "${cmd[@]}" >"$dir/cmd.txt"
  echo >>"$dir/cmd.txt"
  env "${run_env[@]}" env | grep -E "$ENV_KEPT" | sort >"$dir/env.txt"
  local start_epoch
  start_epoch=$(date +%s)
  {
    echo "start: $(date --iso-8601=seconds) epoch=$start_epoch"
    echo "tree: $tree_id"
    echo "build: $build ($subject)"
    echo "configuration: $config_dir"
  } >"$dir/start.txt"
  cp "$config_dir"/*.toml "$dir/config/" 2>/dev/null
  echo "# Notes of this U4 run, a line each: echo \"\$(date +%H:%M) what you saw\" >>$PWD/$RUNS_DIR/latest/notes.txt" \
    >"$dir/notes.txt"

  rc=0
  local why=
  if ! manager_snapshot "$dir/imported-before.txt"; then
    rc=1 why="the systemd user manager's environment cannot be read (systemctl --user show-environment): nothing could tell what kokewm's import changed"
  fi
  if ((rc == 0)) && ! "$subject" --check-config --config-dir "$config_dir" </dev/null \
    >"$dir/check-config.txt" 2>&1; then
    rc=1 why="the subject refuses the configuration (see check-config.txt)"
  fi
  if ((rc == 0)) && $interrupted; then
    rc=130 why='interrupted before the start'
  fi
  if ((rc == 0)); then
    echo "   started at $(date +%H:%M:%S)"
    # The subject's reaper (R-03) ends by their identity what kokewm leaves (cleanup.txt).
    "$subject" --reap-leftovers "$dir/cleanup.txt" -- "${cmd[@]}" </dev/null \
      >"$dir/stdout.log" 2>"$dir/kokewm.log" || rc=$?
    # What was typed while it ran (after an Alt+SysRq+R) is dropped.
    flush_input
  else
    echo "not started: $why" | tee "$dir/not-started.txt"
  fi
  echo "$rc" >"$dir/exit-code"
  manager_snapshot "$dir/imported-after.txt" || rm -f "$dir/imported-after.txt"
  journalctl -k --since "@$start_epoch" --no-pager -o short-monotonic >"$dir/kernel.log" 2>&1
  coredumpctl list --since "@$start_epoch" --no-pager >"$dir/coredumps.txt" 2>&1
  census_table "$dir/kokewm.log" >"$dir/census.txt"
  {
    if [[ -e $dir/not-started.txt ]]; then
      echo "u4 ($build): not started"
      cat "$dir/not-started.txt"
    else
      summarize "$dir" "$rc"
    fi
  } >"$dir/summary.txt" 2>&1
  sync
  echo
  cat "$dir/summary.txt"
}

main() {
  local dry=false usage='usage: scripts/u4-session.sh [--dry-run] --build session|release'
  build=
  while (($#)); do
    case $1 in
      --dry-run)
        dry=true
        shift ;;
      --build)
        [[ ${2:-} =~ ^(session|release)$ ]] || die "$usage"
        build=$2
        shift 2 ;;
      *) die "$usage" ;;
    esac
  done
  [[ -n $build ]] || die "$usage"
  subject=$SUBJECTS/$build/kokewm
  config_dir=$(config_dir_of)
  bus=$(session_bus)

  tree_id=$(scripts/tty-run.sh --build-id) || die "cannot compute the build ID"
  precheck

  if $dry; then
    local dir=$RUNS_DIR/YYYYmmdd-HHMMSS
    command_of "$PWD/$dir"
    describe "$dir"
    echo "   command: $(printf '%q ' "${cmd[@]}")"
    ways_out
    echo
    if ((failed_checks)); then
      echo "dry run: $failed_checks pre-checks failed; a real run would not start"
      return 1
    fi
    echo "dry run: the pre-checks passed"
    return 0
  fi

  ((failed_checks == 0)) || die "$failed_checks pre-checks failed; nothing was started"
  run
  flush_input
  echo
  if ((rc != 0)); then
    echo "kokewm exited with $rc; send the agent the directory $RUNS_DIR/latest (or its"
    echo "summary.txt and census.txt) and your notes."
    return 1
  fi
  echo "done; send the agent the directory $RUNS_DIR/latest (or its summary.txt and"
  echo "census.txt) and your notes."
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  main "$@"
fi
