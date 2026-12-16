#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# A read-only fingerprint of the user's desktop session, one fact per line, sorted, taken
# before and after GPU tests, e2e and spikes (docs/design/m2-plan.md, 5 章 and 6.5): a
# difference means that a test may have reached the desktop, and work stops there.
#   scripts/desktop-fingerprint.sh [OPTIONS]                 print the fingerprint
#   scripts/desktop-fingerprint.sh [OPTIONS] --compare FILE  print what changed since the
#       fingerprint in FILE; exit 0 if nothing did, 1 if something did
#   Either exits 2, printing nothing on standard output, when a fact cannot be read (or
#       FILE cannot be compared): no baseline or comparison is made from part of the desktop.
#       A bus or a manager that does not answer, or answers out of form, is such a fact; the
#       reason goes to standard error.
#   scripts/desktop-fingerprint.sh [OPTIONS] --dry-run       print what it would read and
#       ask, and run nothing
# OPTIONS:
#   --root DIR: a recorded desktop (DIR/proc, DIR/tmp, DIR/run/user/<uid>, DIR/home) in
#       place of this machine's; the tests' fixtures
#   --test-runtimes DIR: the absolute directory under which kokeWM's tests keep their runtime
#       directories, in place of the main checkout's target/ (the parent of
#       `git rev-parse --git-common-dir`, so that a run from a worktree, itself under target/,
#       covers the other worktrees too); for the tests' fixtures, which record another machine
# The facts:
#   bus fcitx5-owner PID|none           the owner of org.fcitx.Fcitx5 on the session bus
#   bus owner NAME PID|none             the owners of the names of screen sharing (m3-plan
#       6.4): GNOME's Mutter and Shell faces, which kokeWM takes in M3, and the gnome and wlr
#       portal backends
#   env NAME=VALUE / env-hash SHA256    the systemd user manager's environment: the watched
#       variables, and a hash of all of it
#   listen PATH      listening sockets in /tmp/.X11-unix (abstract ones too), and those of
#       /run/user/<uid> that a stray test could create: compositors' wayland-N, kokeWM's
#       kokewm*, the bus (not the per-window sockets of the user's own applications)
#   process COMM PID     fcitx5, Xwayland, xwayland-satellite, PipeWire, WirePlumber and the
#       portals, but those of kokeWM's tests: a process whose XDG_RUNTIME_DIR is under the
#       tests' runtime directories (--test-runtimes; the private daemons of concurrent e2e
#       and testkit runs) is left out, and standard error says how many were. On this
#       machine both paths are compared as the system resolves them (realpath -e: a process
#       whose path goes through a symlink under target/ that points out of it stays), on a
#       recorded desktop by name alone. Any other stays, also one of another runtime directory than
#       /run/user/<uid> (a real desktop process started apart), one whose environment cannot
#       be read, one whose XDG_RUNTIME_DIR does not resolve, and one whose XDG_RUNTIME_DIR is
#       relative (the guard does not guess)
#   x11 entry NAME / x11 lock NAME      what /tmp/.X11-unix holds, and the X lock files
#   config ~/.config/kokewm present|absent
# It only reads: files under /proc, /tmp and HOME (the socket table until two reads of it
# agree; of a listed process its name, the portals' command line and its environment's
# XDG_RUNTIME_DIR), on this machine the symlinks on the way to those directories and to the
# tests' runtime directories, where the repository's git directory is (without
# --test-runtimes),
# questions to the session bus itself (NameHasOwner, and GetConnectionUnixProcessID for an
# owned name: the bus answers them, no service starts), and the manager's show-environment.
# It writes nothing. The bus and the manager are always the user's (/run/user/<uid>),
# whatever this shell's environment names.
set -euo pipefail
shopt -s inherit_errexit

usage() {
  echo "usage: scripts/desktop-fingerprint.sh [--root DIR] [--test-runtimes DIR]" \
    "[--dry-run | --compare FILE]" >&2
  exit 2
}

root=
test_runtimes=
test_runtimes_given=false
dry_run=false
compare=
while (($#)); do
  case $1 in
    --root) (($# >= 2)) || usage; root=$2; shift 2 ;;
    --test-runtimes)
      (($# >= 2)) || usage; test_runtimes=$2; test_runtimes_given=true; shift 2 ;;
    --dry-run) dry_run=true; shift ;;
    --compare) (($# >= 2)) || usage; compare=$2; shift 2 ;;
    *) usage ;;
  esac
done

uid=$(id -u)
# The tests' runtime directories, without `.`, `..` or a trailing slash: the main checkout's
# target/ unless given.
if ! $test_runtimes_given; then
  if ! common=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --path-format=absolute \
    --git-common-dir 2>/dev/null) || [[ $common != /* ]]; then
    echo "desktop-fingerprint: cannot find the repository's target/ (git rev-parse" \
      "--git-common-dir); give --test-runtimes" >&2
    exit 2
  fi
  test_runtimes=$(realpath -m -- "$common/..")/target
fi
given=$test_runtimes
# A path as this run resolves it: on this machine as the system does (symlinks, then `..`;
# a path that does not resolve fails), on a recorded desktop (--root) by name alone (its
# paths are not this machine's).
resolve() {
  if [[ -n $root ]]; then
    realpath -m -s -- "$1"
  else
    realpath -e -- "$1" 2>/dev/null
  fi
}
if [[ $test_runtimes == /* ]] && ! test_runtimes=$(resolve "$test_runtimes"); then
  echo "desktop-fingerprint: the tests' runtime directories do not resolve: $given" >&2
  exit 2
fi
test_runtimes=${test_runtimes%/}
if [[ $test_runtimes != /?* ]]; then
  echo "desktop-fingerprint: --test-runtimes needs an absolute directory other than /:" \
    "$given" >&2
  exit 2
fi
# Paths as the system names them (/proc/net/unix holds these), and where this run reads.
runtime_name=/run/user/$uid
x11_name=/tmp/.X11-unix
proc=$root/proc
tmp=$root/tmp
runtime=$root$runtime_name
home=$HOME
[[ -n $root ]] && home=$root/home
bus=unix:path=$runtime/bus

# The variables of the manager's environment that a session's clients follow.
watched=(WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_SESSION_DESKTOP
  XMODIFIERS GTK_IM_MODULE QT_IM_MODULE QT_IM_MODULES SDL_IM_MODULE XCURSOR_THEME XCURSOR_SIZE)
bus_call=(busctl --user --no-pager --timeout=5 call org.freedesktop.DBus /org/freedesktop/DBus
  org.freedesktop.DBus)
show_environment=(systemctl --user --no-pager show-environment)
# The names of screen sharing (m3-plan 6.4).
screen_sharing=(org.gnome.Mutter.ScreenCast org.gnome.Mutter.DisplayConfig
  org.gnome.Shell.Introspect org.gnome.Shell.Screenshot
  org.freedesktop.impl.portal.desktop.gnome org.freedesktop.impl.portal.desktop.wlr)

# Runs a question on the user's bus and manager.
ask() {
  DBUS_SESSION_BUS_ADDRESS=$bus XDG_RUNTIME_DIR=$runtime timeout 10 "$@"
}

# The bus's and the manager's facts fail, saying why, when either does not answer or answers
# out of form (also when a name changes owners between the two questions: run again).
# The owner of the name $1: its pid, or none.
owner_of() {
  local name=$1 has pid
  if ! has=$(ask "${bus_call[@]}" NameHasOwner s "$name" 2>/dev/null); then
    echo "desktop-fingerprint: the session bus ($bus) does not answer" >&2
    return 1
  fi
  case $has in
    "b false") echo none ;;
    "b true")
      if ! pid=$(ask "${bus_call[@]}" GetConnectionUnixProcessID s "$name" 2>/dev/null) ||
        [[ ! $pid =~ ^u\ [0-9]+$ ]]; then
        echo "desktop-fingerprint: the session bus ($bus) gives no pid for $name" >&2
        return 1
      fi
      echo "${pid#u }"
      ;;
    *)
      echo "desktop-fingerprint: the session bus ($bus) answers NameHasOwner with: $has" >&2
      return 1
      ;;
  esac
}

bus_owners() {
  local owner name
  owner=$(owner_of org.fcitx.Fcitx5) || return 1
  echo "bus fcitx5-owner $owner"
  for name in "${screen_sharing[@]}"; do
    owner=$(owner_of "$name") || return 1
    echo "bus owner $name $owner"
  done
}

manager_env() {
  local env name line
  if ! env=$(ask "${show_environment[@]}" 2>/dev/null); then
    echo "desktop-fingerprint: the systemd user manager ($runtime) does not answer" >&2
    return 1
  fi
  for name in "${watched[@]}"; do
    while IFS= read -r line; do
      [[ $line == "$name="* ]] && echo "env $line"
    done <<<"$env"
  done
  echo "env-hash $(LC_ALL=C sort <<<"$env" | sha256sum | cut -d' ' -f1)"
}

# /proc/net/unix: Num RefCount Protocol Flags Type St Inode Path. __SO_ACCEPTCON (0x10000)
# in Flags marks a listening socket. The kernel builds the table anew for each read() of it,
# so a table that changes during the read can lose a line: a socket closing ahead of the
# reader shifts the rest. Bash's `read` from the file made that likely (it seeks back after
# each line, and the kernel walks the table again to that byte offset: on this desktop, more
# than half of such reads held a broken line), and a baseline once missed a socket that had
# been listening for days. So the table is read in one pass of page-sized reads, and read
# again until two reads in a row agree: TABLE_READS reads that never do fail the fact.
readonly TABLE_READS=5

# The listening sockets of standard input, one line of /proc/net/unix each.
listening_in() {
  local _num _refs _protocol flags _type _state _inode path
  while read -r _num _refs _protocol flags _type _state _inode path; do
    [[ -n $path && $flags =~ ^[0-9A-Fa-f]+$ ]] || continue
    ((16#$flags & 0x10000)) || continue
    case $path in
      "$x11_name"/* | "@$x11_name"/*) echo "listen $path" ;;
      "$runtime_name"/wayland-[0-9]* | "$runtime_name"/kokewm* | "$runtime_name"/bus | \
        "$runtime_name"/pipewire-*)
        [[ ${path#"$runtime_name"/} == */* ]] || echo "listen $path"
        ;;
    esac
  done
}

# The listening sockets of one read of the table, sorted.
listening_once() {
  local table
  table=$(<"$proc/net/unix") || return 1
  printf '%s\n' "$table" | listening_in | LC_ALL=C sort -u
}

listening() {
  local previous current reads=1
  previous=$(listening_once) || return 1
  while ((reads < TABLE_READS)); do
    current=$(listening_once) || return 1
    reads=$((reads + 1))
    if [[ $current == "$previous" ]]; then
      [[ -z $current ]] || printf '%s\n' "$current"
      return 0
    fi
    previous=$current
  done
  echo "desktop-fingerprint: the listening sockets of $proc/net/unix differ in each of" \
    "$TABLE_READS reads in a row" >&2
  return 1
}

x11_files() {
  local file
  for file in "$tmp/.X11-unix"/* "$tmp/.X11-unix"/.*; do
    [[ -e $file && ${file##*/} != . && ${file##*/} != .. ]] && echo "x11 entry ${file##*/}"
  done
  for file in "$tmp"/.X*-lock; do
    [[ -e $file ]] && echo "x11 lock ${file##*/}"
  done
  return 0
}

# The XDG_RUNTIME_DIR of process $1's environment (NUL-separated, as /proc gives it): its
# value, "-" when it has none, and a failure when the environment cannot be read.
runtime_dir_of() {
  local environ=$proc/$1/environ var dir=-
  [[ -r $environ ]] || return 1
  while IFS= read -r -d '' var || [[ -n $var ]]; do
    if [[ $var == XDG_RUNTIME_DIR=* ]]; then
      dir=${var#XDG_RUNTIME_DIR=}
    fi
  done 2>/dev/null <"$environ"
  echo "$dir"
}

processes() {
  local file comm pid argv0 name dir left_out=() each joined=
  for file in "$proc"/[0-9]*/comm; do
    { read -r comm <"$file"; } 2>/dev/null || continue
    pid=${file%/comm}
    pid=${pid##*/}
    case $comm in
      fcitx5 | Xwayland | xwayland-satell* | pipewire | pipewire-pulse | wireplumber)
        name=$comm ;;
      xdg-desktop-por*)
        # The first word of the command line (NUL-separated), without its directory.
        argv0=$(tr '\0' '\n' <"${file%/comm}/cmdline" 2>/dev/null | head -n 1) || argv0=
        argv0=${argv0##*/}
        name=${argv0:-$comm} ;;
      *) continue ;;
    esac
    # A test's: XDG_RUNTIME_DIR absolute and, resolved (resolve; Codex's R2-02), under the
    # tests' runtime directories. One that does not resolve stays.
    if dir=$(runtime_dir_of "$pid") && [[ $dir == /* ]] &&
      dir=$(resolve "$dir") && [[ $dir == "$test_runtimes"/?* ]]; then
      left_out+=("$name $pid")
      continue
    fi
    echo "process $name $pid"
  done
  for each in "${left_out[@]}"; do
    joined+="${joined:+, }$each"
  done
  echo "desktop-fingerprint: left out ${#left_out[@]} processes of the tests' runtime" \
    "directories under $test_runtimes/${joined:+: $joined}" >&2
  return 0
}

config() {
  if [[ -e $home/.config/kokewm ]]; then
    echo "config ~/.config/kokewm present"
  else
    echo "config ~/.config/kokewm absent"
  fi
}

# Fails when a fact fails: the chain does not rely on errexit, which bash ignores in the
# substitution that the caller tests.
fingerprint() {
  { bus_owners && manager_env && listening && x11_files && processes && config; } |
    LC_ALL=C sort -u
}

if $dry_run; then
  for name in org.fcitx.Fcitx5 "${screen_sharing[@]}"; do
    echo "would run: ${bus_call[*]} NameHasOwner s $name"
    echo "would run: ${bus_call[*]} GetConnectionUnixProcessID s $name (when owned)"
  done
  echo "would run: ${show_environment[*]}"
  echo "  with DBUS_SESSION_BUS_ADDRESS=$bus XDG_RUNTIME_DIR=$runtime"
  echo "would read: $proc/net/unix (until two reads agree, at most $TABLE_READS)"
  echo "would read: $proc/*/comm (and the portals' $proc/*/cmdline)"
  echo "would read: $proc/*/environ of those processes (their XDG_RUNTIME_DIR)"
  echo "would leave out: the processes whose XDG_RUNTIME_DIR is under $test_runtimes/"
  echo "would read: $tmp/.X11-unix"
  echo "would read: $tmp/.X*-lock"
  echo "would read: $home/.config/kokewm"
  exit 0
fi

if ! current=$(fingerprint); then
  echo "desktop-fingerprint: cannot read the desktop" >&2
  exit 2
fi

if [[ -n $compare ]]; then
  status=0
  diff --old-line-format='-%L' --new-line-format='+%L' --unchanged-line-format='' \
    "$compare" - <<<"$current" || status=$?
  case $status in
    0) echo "desktop-fingerprint: unchanged" >&2 ;;
    1) echo "desktop-fingerprint: the desktop changed; stop and ask" >&2 ;;
    *) echo "desktop-fingerprint: cannot compare with $compare" >&2; status=2 ;;
  esac
  exit "$status"
fi

printf '%s\n' "$current"
