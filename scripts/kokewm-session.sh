#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs kokeWM as the user's whole session from GDM (J-5225; docs/daily-use.md), as installed
# in either of two ways: the development install's kokewm-dev.desktop runs
# <prefix>/current/bin/kokewm-session, which scripts/install-session.sh installs as
# bin/kokewm-session of each version it installs; a package's kokewm.desktop runs
# /usr/bin/kokewm-session, which scripts/system-install.sh installs. Usage:
#   kokewm-session            runs the session until kokewm ends
#   kokewm-session --print    prints the version, the log, the Vulkan driver and the
#                             command; starts no session and writes nothing
#
# It runs as installed (from the repository it has no bin/kokewm beside it). It is U4's
# daily-use run (scripts/u4-session.sh) without a VT, its pre-checks, a prompt or a test
# record.
# GDM runs it inside the user's logind session (XDG_SESSION_TYPE=wayland, on a VT GDM
# picks), with the systemd user manager and the session bus already there, and its
# standard streams in the journal. The version is the directory above this file's bin/ (a
# version directory of the prefix, or a package's /usr), its build ID the one its policy
# host's BUILD names (both have it). The `current` link is resolved at the start: a later
# install or a rollback does not change a running session (a package's update replaces the
# files under it: log in again after one). Its kokewm runs under its own reaper
# (`--reap-leftovers`), which ends what kokewm leaves when it ends (TERM, KILL 2 s later), on
# the TTY backend with:
#  - the user's configuration, state and cache directories as kokewm resolves them
#    ($XDG_CONFIG_HOME/kokewm, $XDG_STATE_HOME/kokewm, $XDG_CACHE_HOME/kokewm, else under
#    ~/.config, ~/.local/state and ~/.cache), named by --config-dir, --state-dir and
#    --cache-dir (of them this script writes only the state's logs/);
#  - the version's data and library directories (--data-dir, --lib-dir: the skel and the C#
#    policy host, Koke.Policy.Launcher, as the acceptance ran them from scripts/stage.sh);
#  - the census check, the log at info (KOKEWM_LOG overrides it), the default handling of
#    INT and QUIT, the desktop's variables removed, the login's session bus, the Vulkan
#    driver of kokewm's GPU alone (`kokewm --vulkan-driver`: the Arc's ANV, an AMD GPU's
#    RADV; a VK_DRIVER_FILES or VK_ICD_FILENAMES of the session's is kept instead; neither
#    when kokewm names none, and the loader loads every installed driver) without implicit
#    layers (kokewm's own; its children get kokewm's allowlist), and the version's bin/
#    first in PATH (kokectl of the same build) unless PATH has it already, as it has a
#    package's /usr/bin: the user's order then stays as it is.
# What config.toml starts is kokewm's: fcitx5 through [ime], the [[startup]] programs, the
# import of the session's variables into the user's service managers ([session]
# import_environment), which kokewm puts back at its end.
#
# Each session writes $state/logs/session-<YYYYmmdd-HHMMSS>-<pid>.log (mode 0600; logs/ is
# 0700), and logs/latest.log points at the newest; the newest ten are kept. It holds this
# script's lines (prefixed kokewm-session:; the version, the ways out by this script's PID,
# the Vulkan driver by name, the command (with its PATH when it puts bin/ first; a variable it
# keeps from the session's environment is not in it), the session's type, desktop and VT,
# exit codes, and the variables it put back by name only: never the session's content or the
# rest of its environment), kokewm's --check-config, kokewm's own log (kokeWM's rules: no window titles, app_ids or typed text)
# and what the programs kokewm starts write on their standard streams, and the reaper's
# report. A kokewm that did not end cleanly leaves the session's variables imported: this
# script puts each back as the systemd user manager had it before the session (the session
# bus's activation environment cannot unset one; systemd's activated services take
# systemd's).
#
# A TERM, INT or HUP (GDM or systemd ending the session) is passed on to kokewm as a TERM,
# and the script waits for its end; it exits as kokewm did.
set -euo pipefail
self=$(realpath "${BASH_SOURCE[0]}")
readonly SELF=$self
ROOT=$(dirname "$(dirname "$SELF")")
readonly ROOT
readonly KOKEWM=$ROOT/bin/kokewm
readonly LOG_FILTER=${KOKEWM_LOG:-info}
readonly LOGS_KEPT=10
# The lines of kokewm-portals.conf that came after the first ones, whose portals only work in
# kokeWM with the backend they name: the global shortcuts (ADR-037), and the remote desktop, the
# input capture and their clipboard (ADR-042). (The same list is in scripts/install-session.sh.)
readonly PORTAL_LINES=(
  org.freedesktop.impl.portal.GlobalShortcuts=kokewm
  org.freedesktop.impl.portal.RemoteDesktop=gnome
  org.freedesktop.impl.portal.InputCapture=gnome
  org.freedesktop.impl.portal.Clipboard=gnome
)
# The session's variables kokewm imports into the user's service managers at its start and
# puts back at its end (app::launch's SESSION_KEYS; a test holds this list to it).
readonly IMPORTED='^(WAYLAND_DISPLAY|DISPLAY|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|XCURSOR_THEME|XCURSOR_SIZE|XMODIFIERS|QT_IM_MODULES)='
readonly USAGE='usage: kokewm-session [--print]'

die() {
  echo "kokewm-session: $*" >&2
  exit 2
}

# The XDG base directory named by the variable $1, as kokewm takes it (app::dirs): the
# variable when it is an absolute path, else $HOME/$2.
base_dir() {
  local value=${!1:-}
  [[ $value == /* ]] || value=$HOME/$2
  echo "$value"
}

# The configuration, state and cache directories, as kokewm resolves them without flags.
config_dir_of() {
  echo "$(base_dir XDG_CONFIG_HOME .config)/kokewm"
}

state_dir_of() {
  echo "$(base_dir XDG_STATE_HOME .local/state)/kokewm"
}

cache_dir_of() {
  echo "$(base_dir XDG_CACHE_HOME .cache)/kokewm"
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

# The Vulkan driver kokewm loads: by name into vk_line, its variable into vk_env (none when
# the session's own is kept or the loader chooses), and env's options that drop an empty
# one into vk_unset. A VK_DRIVER_FILES or VK_ICD_FILENAMES of the session's is kept (the
# loader takes VK_DRIVER_FILES first, so neither is set over the other); an empty one counts
# as unset and is dropped, as the loader reads it as a list of no drivers. Else the driver
# kokewm names for the GPU its TTY backend opens: a line of what it found, then the
# manifest's path when it chose one (judgment-log 143.4 and 143.7).
vulkan_driver() {
  local kept=() answer=() var
  vk_env=()
  vk_unset=()
  for var in VK_DRIVER_FILES VK_ICD_FILENAMES; do
    if [[ -n ${!var:-} ]]; then
      kept+=("$var")
    elif [[ -v $var ]]; then
      vk_unset+=(-u "$var")
    fi
  done
  if ((${#kept[@]})); then
    vk_line="from the environment (${kept[*]})"
    return 0
  fi
  mapfile -t answer < <("$KOKEWM" --vulkan-driver </dev/null 2>/dev/null || :)
  vk_line=${answer[0]:-left to the loader: kokewm --vulkan-driver did not answer}
  [[ ${answer[1]:-} != /* ]] || vk_env=(VK_DRIVER_FILES="${answer[1]}")
}

# The full command of a session whose reaper reports to $1, into cmd, and its Vulkan driver
# (vulkan_driver).
command_of() {
  local report=$1 bus run_env path=()
  bus=$(session_bus)
  vulkan_driver
  # The version's bin/ goes first unless it is an element of PATH already (as it is, or with
  # a / after it).
  if [[ :$PATH: != *":$ROOT/bin:"* && :$PATH: != *":$ROOT/bin/:"* ]]; then
    path=(PATH="$ROOT/bin:$PATH")
  fi
  # bash starts its background job with INT and QUIT ignored, and kokewm's programs would
  # keep QUIT ignored (kokewm resets INT, TERM and PIPE only). env's options come before the
  # first NAME=VALUE (an -u after one would be taken for the command).
  run_env=(-u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY "${vk_unset[@]}"
    '--default-signal=INT,QUIT' RUST_BACKTRACE=1 NO_COLOR=1 "${path[@]}"
    VK_LOADER_LAYERS_DISABLE='~implicit~' "${vk_env[@]}"
    KOKEWM_LOG="$LOG_FILTER")
  [[ -z $bus ]] || run_env+=(DBUS_SESSION_BUS_ADDRESS="$bus")
  cmd=("$KOKEWM" --reap-leftovers "$report" -- env "${run_env[@]}"
    "$KOKEWM" --backend tty --config-dir "$(config_dir_of)" --state-dir "$(state_dir_of)"
    --cache-dir "$(cache_dir_of)" --data-dir "$ROOT/share/kokewm" --lib-dir "$ROOT/lib/kokewm"
    --census-check)
}

# The version: its build ID, as its policy host's BUILD names it (a version of
# scripts/install-session.sh's and a package both have it), and its directory.
version() {
  echo "version $(cat "$ROOT/lib/kokewm/policy/BUILD" 2>/dev/null || echo unknown) ($ROOT)"
}

# What is worth knowing before the session, a line each: what the user's files lack or
# hold that changes what kokeWM can do. Without a kokewm-portals.conf at the user's path
# (checked whole, as the installer does) or in portal_config_dirs, the note gives the command
# that installs the one the version ships (scripts/install-session.sh installs it when it
# finds none), else the repository's.
notes() {
  local config portals how
  config=$(config_dir_of)/config.toml
  portals=$(base_dir XDG_CONFIG_HOME .config)/xdg-desktop-portal/kokewm-portals.conf
  local shipped=$ROOT/share/xdg-desktop-portal/kokewm-portals.conf
  if [[ ! -f $portals ]] && ! portals_configured; then
    local picks="no kokewm-portals.conf in xdg-desktop-portal's configuration directories: it"
    picks+=" picks its backends by another portals configuration or its defaults"
    if [[ -f $shipped ]]; then
      how="install -D -m 644 $(printf %q "$shipped") $(printf %q "$portals")"
      echo "note: $picks ($how, or install again with scripts/install-session.sh;" \
        "docs/daily-use.md)"
    else
      how="install -D -m 644 data/kokewm-portals.conf $(printf %q "$portals")"
      echo "note: $picks (in the repository: $how; docs/daily-use.md)"
    fi
  fi
  local lacking
  mapfile -t lacking < <(portal_lines_lacking)
  if ((${#lacking[@]} > 0)); then
    echo "note: ${lacking[0]} names no backend for some of what kokeWM serves, so what" \
      "applications ask may not work: add under [preferred] and log in again" \
      "(docs/daily-use.md): ${lacking[*]:1}"
  fi
  if [[ -f $config ]] && policy_host_named "$config"; then
    echo "note: $config names a [policy] host: it runs instead of this version's policy host"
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

# The kokewm-portals.conf xdg-desktop-portal reads, and each of PORTAL_LINES whose portal it
# names no backend for, a line each: its default answers for those then, and what applications
# ask of them does not reach kokeWM. Nothing when it lacks none. (The same function is in
# scripts/install-session.sh and scripts/kokewm-session.sh.)
portal_lines_lacking() {
  local dir line key lacking=()
  while IFS= read -r dir; do
    [[ -f $dir/kokewm-portals.conf ]] || continue
    for line in "${PORTAL_LINES[@]}"; do
      key=${line%%=*}
      grep -q "^[[:space:]]*${key//./\\.}[[:space:]]*=" -- "$dir/kokewm-portals.conf" ||
        lacking+=("$line")
    done
    ((${#lacking[@]} == 0)) || printf '%s\n' "$dir/kokewm-portals.conf" "${lacking[@]}"
    return 0
  done < <(portal_config_dirs)
}

# Whether the TOML file $1 sets `host` in its [policy] table (enough for a note).
policy_host_named() {
  awk '
    /^[[:space:]]*\[/ { header = $0; sub(/#.*/, "", header); gsub(/[[:space:]]/, "", header); table = header; next }
    table == "[policy]" && /^[[:space:]]*host[[:space:]]*=/ { found = 1; exit }
    END { exit !found }' "$1" 2>/dev/null
}

# Keeps the newest $2 - 1 session logs in the directory $1, for a new one beside them.
rotate_logs() {
  local dir=$1 keep=$2 logs LC_ALL=C
  shopt -s nullglob
  logs=("$dir"/session-*.log)
  shopt -u nullglob
  local excess=$((${#logs[@]} - (keep - 1)))
  ((excess > 0)) || return 0
  rm -f -- "${logs[@]:0:excess}"
}

# The variables kokewm imports, as the user's systemd manager has them now, a line each as
# systemd shows them; fails when the manager does not tell.
manager_imports() {
  local all
  all=$(timeout 5 systemctl --user show-environment 2>/dev/null) || return 1
  { grep -E "$IMPORTED" <<<"$all" || :; } | LC_ALL=C sort
}

# The value of a line of systemd's show-environment, its quoting undone: a plain value, or
# one in $'...' (C escapes). Fails for anything else.
unquoted_value() {
  local value=${1#*=} inner
  if [[ $value == "\$'"*"'" ]]; then
    inner=${value:2:${#value}-3}
    printf '%b' "${inner//\\\'/\'}"
  elif [[ $value != *[\'\"\\\$\`[:space:]]* ]]; then
    printf '%s' "$value"
  else
    return 1
  fi
}

# Puts the imported variables back as in the lines $1 (before the session) from the lines
# $2 (after it); says which on standard output, by name only.
restore_imports() {
  local before=$1 after=$2 line key value names=() failed=()
  declare -A earlier=()
  while IFS= read -r line; do
    [[ -n $line ]] && earlier[${line%%=*}]=$line
  done <<<"$before"
  while IFS= read -r line; do
    [[ -n $line ]] || continue
    key=${line%%=*}
    if [[ -z ${earlier[$key]:-} ]]; then
      timeout 5 systemctl --user unset-environment "$key" && names+=("$key") || failed+=("$key")
    elif [[ ${earlier[$key]} != "$line" ]]; then
      if value=$(unquoted_value "${earlier[$key]}") &&
        timeout 5 systemctl --user set-environment "$key=$value"; then
        names+=("$key")
      else
        failed+=("$key")
      fi
    fi
  done <<<"$after"
  for key in "${!earlier[@]}"; do
    grep -q -E "^$key=" <<<"$after" && continue
    if value=$(unquoted_value "${earlier[$key]}") &&
      timeout 5 systemctl --user set-environment "$key=$value"; then
      names+=("$key")
    else
      failed+=("$key")
    fi
  done
  ((${#names[@]} == 0)) ||
    echo "put back in the systemd user manager: $(printf '%s\n' "${names[@]}" | LC_ALL=C sort | paste -sd ' ' -)"
  ((${#failed[@]} == 0)) ||
    echo "could not put back in the systemd user manager: $(printf '%s\n' "${failed[@]}" | LC_ALL=C sort | paste -sd ' ' -) (log out of every session to clear them)"
}

# Opens the session's log in $1 (made 0700), after the rotation: its path into log; on any
# failure the journal (standard error) takes the session's lines instead.
open_log() {
  local dir=$1 path
  path=$dir/session-$(date +%Y%m%d-%H%M%S)-$$.log
  if (umask 077 && mkdir -p -- "$dir") && chmod 700 -- "$dir" &&
    rotate_logs "$dir" "$LOGS_KEPT" && (umask 077 && : >"$path") &&
    ln -sfn -- "$(basename "$path")" "$dir/latest.log.new" &&
    mv -Tf -- "$dir/latest.log.new" "$dir/latest.log"; then
    log=$path
  else
    echo "kokewm-session: cannot write the session's log in $dir; it goes to the journal" >&2
    log=/dev/stderr
  fi
}

# Writes a line of this script's to the session's log. Nothing of the logging stops the
# session.
say() {
  printf 'kokewm-session: %s\n' "$*" >>"$log" 2>/dev/null || :
}

# Runs the session; sets rc.
run() {
  local logs report child='' started before after imports_known=true caught=false status line
  logs=$(state_dir_of)/logs
  open_log "$logs"
  # kokewm's reaper writes its report before it starts anything, and ends at once when it
  # cannot: without the log's directory, the report goes to the runtime directory.
  report=$logs/.leftovers-$$
  if [[ $log == /dev/stderr ]]; then
    report=/dev/null
    if [[ -d ${XDG_RUNTIME_DIR:-} ]]; then
      report=$(mktemp -p "$XDG_RUNTIME_DIR" kokewm-leftovers.XXXXXX 2>/dev/null) ||
        report=/dev/null
    fi
  fi
  command_of "$report"
  started=$(date +%s)
  say "start $(date --iso-8601=seconds)"
  say "$(version)"
  # The ways out of a session that hangs, from another VT: by this script's PID, not by
  # name (pkill -x kokewm would reach other kokewm processes and never the reaper).
  say "stop: kill -TERM $$ (kokewm gets the TERM); if it stays 10 s," \
    "pkill -USR1 -P $$ -x kokewm-reap (the reaper KILLs kokewm and ends what it left)"
  say "session: XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset}" \
    "XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-unset} XDG_VTNR=${XDG_VTNR:-unset}"
  notes | while IFS= read -r line; do say "$line"; done || :
  say "vulkan driver: $vk_line"
  printf -v line '%q ' "${cmd[@]}"
  say "command: ${line% }"
  "$KOKEWM" --check-config --config-dir "$(config_dir_of)" </dev/null 2>&1 |
    while IFS= read -r line; do say "check-config: $line"; done || :
  before=$(manager_imports) || imports_known=false
  $imports_known || say "the systemd user manager's environment cannot be read: nothing" \
    "puts back what kokewm imports if it does not"

  trap 'caught=true; kill -TERM "$child" 2>/dev/null || :' TERM INT HUP
  "${cmd[@]}" </dev/null >>"$log" 2>&1 &
  child=$!
  # A trapped signal ends a wait early (above 128); the next wait gives kokewm's status, or
  # 127 when the one before already had it.
  rc=
  while :; do
    status=0
    wait "$child" || status=$?
    ((status == 127)) && [[ -n $rc ]] && break
    rc=$status
    $caught || break
    caught=false
  done
  trap - TERM INT HUP
  say "kokewm exited with $rc at $(date --iso-8601=seconds), after $(($(date +%s) - started)) s"

  if [[ -s $report ]]; then
    while IFS= read -r line; do say "leftover: $line"; done <"$report" || :
  fi
  [[ $report == /dev/null ]] || rm -f -- "$report" || :
  if $imports_known && after=$(manager_imports) && [[ $after != "$before" ]]; then
    restore_imports "$before" "$after" | while IFS= read -r line; do say "$line"; done || :
  fi
}

main() {
  local print=false line
  case $# in
    0) ;;
    1) [[ $1 == --print ]] || die "$USAGE"
      print=true ;;
    *) die "$USAGE" ;;
  esac
  if $print; then
    local logs
    logs=$(state_dir_of)/logs
    command_of "$logs/.leftovers-PID"
    version
    echo "log: $logs/session-YYYYmmdd-HHMMSS-PID.log (the newest $LOGS_KEPT kept; latest.log points at it)"
    notes
    echo "vulkan driver: $vk_line"
    printf -v line '%q ' "${cmd[@]}"
    echo "command: ${line% }"
    return 0
  fi
  cd "$HOME" 2>/dev/null || cd /
  rc=0
  run
  return "$rc"
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  main "$@"
fi
