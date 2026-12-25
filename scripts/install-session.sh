#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds kokeWM from a commit and installs it for GDM's kokeWM entry (J-5225;
# docs/daily-use.md), into a prefix of the user's own. Usage:
#   scripts/install-session.sh [--prefix DIR] [--commit REV] [--build-dir DIR] [--no-lock]
#                              [--offline] [--dry-run]
#       builds REV (default HEAD), installs kokewm-portals.conf if none is installed yet,
#       and makes it the current version; links kokewm.portal where xdg-desktop-portal looks
#       in the user's data directory, unless something is there
#   scripts/install-session.sh [--prefix DIR] --rollback [--dry-run]
#       makes the previous version current again (and the current one previous)
#   scripts/install-session.sh [--prefix DIR] --list
#       lists the installed versions
# --offline passes --offline to cargo and skips online NuGet restore (requires cached deps).
# --dry-run builds, writes and switches nothing, and prints what the call would do.
#
# The prefix (default ~/.local/opt/kokewm) holds:
#   versions/<ID>/   a version, named by its build ID (scripts/tty-run.sh --build-id of a
#                    clean tree of the commit): bin/kokewm, bin/kokectl, bin/kokewm-session
#                    (the launcher, scripts/kokewm-session.sh of the same commit),
#                    share/kokewm/ and lib/kokewm/ (the data directory with the skel and the
#                    library directory with the C# policy host) and
#                    share/xdg-desktop-portal/portals/kokewm.portal, as scripts/stage.sh
#                    stages them from the same tree, BUILD, COMMIT, CURRENT_SINCE
#   current          a relative link to the version GDM starts, switched by a rename (a
#                    running session keeps the version it started with)
#   previous         the version current pointed at before, for --rollback
#   .switch          while current and previous are switched (two renames), the call
#                    (install or rollback) and the two IDs: a call that stops between the
#                    renames leaves it, and the next install or rollback first finishes that
#                    switch, or drops the record with a warning when one of its versions is
#                    not complete; a rollback that finishes a rollback's goes back no further;
#                    --list and --dry-run say what that call will do with it
#   share/wayland-sessions/kokewm-dev.desktop
#                    GDM's entry "kokeWM (dev)", from data/session/kokewm.desktop.in with the
#                    absolute path of current/bin/kokewm-session; the user copies it once to
#                    /usr/local/share/wayland-sessions/ with the sudo line this script ends
#                    with, beside a package's kokewm.desktop in /usr/share/wayland-sessions/.
#                    While that place holds this install's entry from before it moved there
#                    (its Exec runs this prefix's launcher), a sudo line that removes it comes
#                    first, unless a package owns that file (pacman -Qqo): then the script
#                    says to reinstall the package instead.
# The newest three versions (by when each was last made current) stay, and current,
# previous and any version a running process was started from; the others are removed,
# each renamed to versions/.<ID>.removing first and then deleted, so that a removal that
# stops half-way leaves no versions/<ID> (the next install deletes what is left).
# A version counts as installed only when it is complete: its BUILD and its policy host's
# BUILD name its ID, bin/kokewm, bin/kokectl and bin/kokewm-session are executable files,
# and share/kokewm/skel is there; an incomplete one is built again (and replaced only once
# that build is done, so a failed build leaves it as it was) and is no rollback target.
#
# The build runs in a worktree of its own, BUILD-DIR/tree (default
# target/install-session/tree), detached at the commit and cleaned first (anything else at
# that path, a worktree on a branch or another repository, is refused), with a Cargo
# target directory of its own, BUILD-DIR/cargo (one install's build at a time in a
# BUILD-DIR, whatever the prefix): the session profile with the build ID, as
# for the TTY sessions (Cargo.toml: optimized, with the overflow checks and debug
# assertions kept), without sccache, under scripts/capped.sh, and under the build lock
# that the agents' builds take, target/locks/build.lock of the main checkout (also when
# the script runs from a linked worktree; --no-lock when the caller holds it). An install
# that builds takes that lock before the prefix's own, so that it never holds the prefix
# while it waits for the build lock (a --no-lock caller holding it may wait for the prefix).
# The repository's own changes never reach it. A version that is there already is not built
# again: only current is switched.
set -euo pipefail
self=$(realpath "${BASH_SOURCE[0]}")
readonly SELF=$self
REPO=$(dirname "$(dirname "$SELF")")
readonly REPO
readonly TEMPLATE=$REPO/data/session/kokewm.desktop.in
readonly LAUNCHER=scripts/kokewm-session.sh
readonly PORTALS_SRC=data/kokewm-portals.conf
readonly PORTALS_REL=share/xdg-desktop-portal/kokewm-portals.conf
readonly BACKEND_SRC=data/kokewm.portal
readonly BACKEND_REL=share/xdg-desktop-portal/portals/kokewm.portal
# The lines of kokewm-portals.conf that came after the first ones, whose portals only work in
# kokeWM with the backend they name: the global shortcuts (ADR-037), and the remote desktop, the
# input capture and their clipboard (ADR-042). (The same list is in scripts/kokewm-session.sh.)
readonly PORTAL_LINES=(
  org.freedesktop.impl.portal.GlobalShortcuts=kokewm
  org.freedesktop.impl.portal.RemoteDesktop=gnome
  org.freedesktop.impl.portal.InputCapture=gnome
  org.freedesktop.impl.portal.Clipboard=gnome
)
readonly DOTNET_PROJECT=policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj
readonly SYSTEM_ENTRY=/usr/local/share/wayland-sessions/kokewm-dev.desktop
readonly OLD_SYSTEM_ENTRY=/usr/share/wayland-sessions/kokewm.desktop
readonly ENTRY=share/wayland-sessions/kokewm-dev.desktop
# The entry's name and comment (sed's replacement: neither may hold & | or \).
readonly ENTRY_NAME='kokeWM (dev)'
readonly ENTRY_COMMENT='kokeWM, a floating Wayland compositor (the development install of scripts/install-session.sh)'
readonly KEEP=3
readonly BUILD_MEMORY=16G
readonly BUILD_TIMEOUT=2h
readonly USAGE='usage: scripts/install-session.sh [--prefix DIR] [--commit REV] [--build-dir DIR] [--no-lock] [--offline] [--dry-run]
       scripts/install-session.sh [--prefix DIR] --rollback [--dry-run]
       scripts/install-session.sh [--prefix DIR] --list'

die() {
  echo "install-session: $*" >&2
  exit 2
}

fail() {
  echo "install-session: $*" >&2
  exit 1
}

# The build ID of a clean tree of the commit $1, as scripts/tty-run.sh --build-id makes it:
# the commit, then the hashes of no changes and of no untracked files.
clean_build_id() {
  local none
  none=$(printf '' | sha256sum | cut -c1-12)
  echo "${1:0:12}-$none-$none"
}

# GDM's entry for the launcher at the absolute path $1.
desktop_entry() {
  sed -e "s|@NAME@|$ENTRY_NAME|g" -e "s|@COMMENT@|$ENTRY_COMMENT|g" -e "s|@LAUNCHER@|$1|g" \
    "$TEMPLATE"
}

# The version the link $1 points at (versions/<ID>), or nothing.
version_at() {
  local target
  target=$(readlink -- "$1" 2>/dev/null) || return 0
  echo "${target#versions/}"
}

# Points the link $1 at versions/$2 by a rename, so that it is never missing.
point() {
  ln -sfn -- "versions/$2" "$1.new" && mv -Tf -- "$1.new" "$1"
}

# Points current at the version $2 and previous at the version $3 (left as it is when $3 is
# empty) by two renames, for the call $1 (install or rollback). The switch is recorded in
# .switch first ("$1:$2:$3", by a rename) and the record goes once both links are written,
# so that a call that stops between the renames leaves it to the next install or rollback
# (finish_switch).
switch_links() {
  local call=$1 to=$2 from=$3
  printf '%s:%s:%s\n' "$call" "$to" "$from" >"$prefix/.switch.new"
  mv -f -- "$prefix/.switch.new" "$prefix/.switch"
  date +%s%N >"$prefix/versions/$to/CURRENT_SINCE"
  if ! point "$prefix/current" "$to" ||
    { [[ -n $from ]] && ! point "$prefix/previous" "$from"; }; then
    fail "the switch to $to stopped half-way; it is recorded in $prefix/.switch, and the" \
      "next install or rollback finishes it"
  fi
  rm -f -- "$prefix/.switch"
}

# Makes the version $2 current in the prefix, the one before it previous, for the call $1
# (install or rollback).
make_current() {
  local call=$1 id=$2 was
  was=$(version_at "$prefix/current")
  [[ $was != "$id" ]] || return 0
  switch_links "$call" "$id" "$was"
}

# Whether the switch of the call $1 to the version $2 from the version $3 (none when empty)
# can be finished: the call is an install or a rollback, and the versions are complete.
switch_finishable() {
  [[ $1 == install || $1 == rollback ]] && [[ -n $2 ]] && complete "$2" &&
    { [[ -z $3 ]] || complete "$3"; }
}

# Finishes the switch a call left half-done (recorded in .switch) when it can be;
# otherwise drops the record with a warning and leaves the links as they are. An install or
# a rollback calls it under the prefix's lock, before it reads the links.
finish_switch() {
  local call='' to='' from=''
  [[ -f $prefix/.switch ]] || return 0
  IFS=: read -r call to from <"$prefix/.switch" || true
  if switch_finishable "$call" "$to" "$from"; then
    echo "finishing the switch a call left half-done: current $to, previous ${from:-unchanged}"
    switch_links "$call" "$to" "$from"
  else
    echo "install-session: WARN: dropping the switch left half-done in $prefix/.switch" \
      "(current ${to:-none}, previous ${from:-none}): not both versions are complete;" \
      "current and previous stay as they are" >&2
    rm -f -- "$prefix/.switch"
  fi
}

# Whether the switch left half-done in .switch is a rollback's that finish_switch finishes:
# a rollback asked again then goes back no further than that one went.
rollback_left_half_done() {
  local call='' to='' from=''
  [[ -f $prefix/.switch ]] || return 1
  IFS=: read -r call to from <"$prefix/.switch" || true
  [[ $call == rollback ]] && switch_finishable "$call" "$to" "$from"
}

# Says what the next install or rollback does first with a switch left half-done
# (finish_switch), if one is recorded: for --list and the dry runs.
say_recorded_switch() {
  local call='' to='' from=''
  [[ -f $prefix/.switch ]] || return 0
  IFS=: read -r call to from <"$prefix/.switch" || true
  if switch_finishable "$call" "$to" "$from"; then
    echo "a switch left half-done is recorded in $prefix/.switch: the next install or" \
      "rollback first points current at versions/$to${from:+ and previous at versions/$from}"
    if [[ $call == rollback ]]; then
      echo "it is a rollback's: a rollback asked again goes back no further"
    fi
  else
    echo "a switch left half-done is recorded in $prefix/.switch (current ${to:-none}," \
      "previous ${from:-none}): not both versions are complete, so the next install or" \
      "rollback drops the record"
  fi
}

# The versions current and previous point at, as "CURRENT:PREVIOUS" (each maybe empty),
# once a switch left half-done is finished as finish_switch would finish it (previous stays
# as it is when the record names none).
links_after_switch() {
  local call='' to='' from=''
  [[ ! -f $prefix/.switch ]] || IFS=: read -r call to from <"$prefix/.switch" || true
  if switch_finishable "$call" "$to" "$from"; then
    echo "$to:${from:-$(version_at "$prefix/previous")}"
  else
    echo "$(version_at "$prefix/current"):$(version_at "$prefix/previous")"
  fi
}

# Whether the version $1 is complete (the rule in the header).
complete() {
  local dir=$prefix/versions/$1 bin
  [[ $(cat "$dir/BUILD" 2>/dev/null) == "$1" ]] || return 1
  [[ $(cat "$dir/lib/kokewm/policy/BUILD" 2>/dev/null) == "$1" ]] || return 1
  [[ -d $dir/share/kokewm/skel ]] || return 1
  for bin in kokewm kokectl kokewm-session; do
    [[ -f $dir/bin/$bin && -x $dir/bin/$bin ]] || return 1
  done
}

# Removes the version $1: renamed out of versions/<ID> first, then deleted.
retire() {
  local gone=${prefix:?}/versions/.$1.removing
  rm -rf -- "$gone"
  mv -T -- "$prefix/versions/$1" "$gone"
  rm -rf -- "$gone"
}

# Whether a process of the user's was started from the directory $1.
in_use() {
  local exe dir
  dir=$(realpath -- "$1")
  for exe in /proc/[0-9]*/exe; do
    [[ $(readlink -- "$exe" 2>/dev/null) == "$dir"/* ]] && return 0
  done
  return 1
}

# The versions to remove: all but the newest $KEEP, current, previous and those in use.
prunable() {
  local current previous dir n=0
  current=$(version_at "$prefix/current")
  previous=$(version_at "$prefix/previous")
  shopt -s nullglob
  for dir in "$prefix"/versions/*/; do
    dir=${dir%/}
    echo "$(cat "$dir/CURRENT_SINCE" 2>/dev/null || echo 0) ${dir##*/}"
  done | sort -rn | while read -r _ id; do
    n=$((n + 1))
    ((n > KEEP)) || continue
    [[ $id != "$current" && $id != "$previous" ]] || continue
    in_use "$prefix/versions/$id" || echo "$id"
  done
}

# Whether the directory $1 is the installer's own build tree: a linked worktree of this
# repository, detached (a worktree on a branch, or another repository, is someone's work).
own_tree() {
  local common
  [[ -f $1/.git ]] || return 1
  common=$(git -C "$1" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || return 1
  [[ $common == "$(git -C "$REPO" rev-parse --path-format=absolute --git-common-dir)" ]] || return 1
  ! git -C "$1" symbolic-ref --quiet HEAD >/dev/null
}

# The worktree $1 detached at the commit $2, as the commit has it and nothing else.
prepare_tree() {
  local tree=$1 commit=$2
  git -C "$REPO" worktree prune
  if [[ -e $tree ]] && ! own_tree "$tree"; then
    fail "$tree is there but is not this script's detached worktree of $REPO; remove it first"
  fi
  if [[ -e $tree/.git ]]; then
    git -C "$tree" checkout --quiet --detach --force "$commit"
    git -C "$tree" clean -ffdxq
  else
    mkdir -p -- "$(dirname "$tree")"
    git -C "$REPO" worktree add --quiet --detach "$tree" "$commit"
  fi
}

# Takes the build lock for the build steps (fd 7), unless this call holds it already (or
# its caller does: --no-lock); says so first when it is held (an agent's build or test),
# which can take long. The file is the main checkout's, found through git's common
# directory, as the agents' builds take it.
take_build_lock() {
  local common file
  ! $build_locked || return 0
  common=$(git -C "$REPO" rev-parse --path-format=absolute --git-common-dir)
  file=$(realpath -m -- "$common/../target/locks/build.lock")
  mkdir -p -- "$(dirname "$file")"
  exec 7>"$file"
  flock -n 7 ||
    echo "waiting for $file: another build or test holds it (Ctrl+C stops the install;" \
      "the installed versions stay as they are)"
  flock 7
  build_locked=true
}

# Drops the variables through which a restore would take NuGet feeds or fallback folders
# of its own: MSBuild's RestoreSources, RestoreAdditionalProjectSources,
# RestoreFallbackFolders, RestoreAdditionalProjectFallbackFolders and
# RestoreAdditionalProjectFallbackFoldersExcludes, by any case (its property names ignore
# case; matched in the C locale, where no I lowers to a dotless i), and NuGet's
# NUGET_FALLBACK_PACKAGES. A restore then takes its feeds from policy/nuget.config and its
# command line alone; NUGET_PACKAGES (where the local cache is) stays. (The same function
# is in scripts/policy-host.sh.)
drop_nuget_feeds() {
  local LC_ALL=C name
  for name in $(compgen -e); do
    case ${name,,} in
      restoresources | restoreadditionalprojectsources | restorefallbackfolders | \
        restoreadditionalprojectfallbackfolders | restoreadditionalprojectfallbackfoldersexcludes)
        unset "$name"
        ;;
    esac
  done
  unset NUGET_FALLBACK_PACKAGES
}

# Whether the offline restore's output $1 says only that packages are missing from the
# local NuGet cache: its errors are NU1101 and NU1102 (no such package, no such version in
# the empty feed) and no other, an error without a code ("error :") included.
only_packages_missing() {
  local codes
  codes=$(grep -o -E '\berror [A-Z]+[0-9]+' -- "$1" | sort -u) || return 1
  ! grep -q -v -x -E 'error NU110[12]' <<<"$codes" &&
    ! grep -q -E '(^|[^A-Za-z])error( :|:)' -- "$1"
}

# Ensures the .NET packages scripts/stage.sh needs (Koke.Policy.Launcher) are in the local
# NuGet cache: an offline restore (an empty feed) first, its output kept in
# BUILD-DIR/restore-offline.log; then, only when it failed as dotnet fails (exit 1) and its
# output says packages are missing, and --offline was not given, an online one, strictly
# locked against packages.lock.json through policy/nuget.config. Any other end of the
# offline restore (another error, or 124 or 137 from the cap's timeout and kill) ends the
# install, naming its log. Both run capped, under the build lock the install holds.
ensure_dotnet_packages() {
  local tree=$1 id=$2 empty=$build_dir/empty-feed log=$build_dir/restore-offline.log status=0
  ! $offline || return 0
  [[ -f $tree/$DOTNET_PROJECT ]] || return 0
  mkdir -p -- "$empty"
  (cd "$tree" && drop_nuget_feeds &&
    "$REPO/scripts/capped.sh" --mem "$BUILD_MEMORY" --timeout "$BUILD_TIMEOUT" -- \
    env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
    TMPDIR="$build_dir/tmp" \
    DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1 \
    MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0 \
    dotnet restore "$DOTNET_PROJECT" --source "$empty" --configfile policy/nuget.config \
      --locked-mode --disable-build-servers) >"$log" 2>&1 7>&- 8>&- 9>&- || status=$?
  ((status)) || return 0
  ((status == 1)) && only_packages_missing "$log" ||
    fail "restoring the .NET dependencies of $id from the local NuGet cache failed," \
      "not for a missing package (exit $status): see $log"
  echo "restoring .NET dependencies (dotnet restore --locked-mode)"
  (cd "$tree" && drop_nuget_feeds &&
    "$REPO/scripts/capped.sh" --mem "$BUILD_MEMORY" --timeout "$BUILD_TIMEOUT" -- \
    env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
    TMPDIR="$build_dir/tmp" \
    DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1 \
    MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0 \
    dotnet restore "$DOTNET_PROJECT" --configfile policy/nuget.config \
      --locked-mode --disable-build-servers) 7>&- 8>&- 9>&- ||
    fail "restoring the .NET dependencies of $id failed"
}

# The build of the commit $2 with the ID $1, installed as the version directory $3.
build_version() {
  local id=$1 commit=$2 out=$3 tree=$build_dir/tree cargo=$build_dir/cargo tree_id
  local partial cargo_flags=(--locked --profile session -p kokewm -p kokectl)
  ! $offline || cargo_flags=(--offline "${cargo_flags[@]}")
  partial=$(dirname "$out")/.$id.partial
  # One build at a time in a build directory, whatever the prefix (the build children run
  # without the locks' fds, git and what it runs, such as the repository's hooks, too).
  mkdir -p -- "$build_dir"
  exec 9>"$build_dir/.build.lock"
  flock 9
  prepare_tree "$tree" "$commit" 7>&- 8>&- 9>&-
  tree_id=$(cd "$tree" && scripts/tty-run.sh --build-id 7>&- 8>&- 9>&-)
  [[ $tree_id == "$id" ]] || fail "the worktree's build ID is $tree_id, not $id"
  mkdir -p -- "$build_dir/tmp"
  echo "building $id in $tree"
  (cd "$tree" && "$REPO/scripts/capped.sh" --mem "$BUILD_MEMORY" --timeout "$BUILD_TIMEOUT" -- \
    env -u RUSTC_WRAPPER -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
    TMPDIR="$build_dir/tmp" KOKEWM_BUILD_ID="$id" CARGO_TARGET_DIR="$cargo" \
    cargo build "${cargo_flags[@]}") 7>&- 8>&- 9>&- ||
    fail "the build of $id failed"
  ensure_dotnet_packages "$tree" "$id"
  (cd "$tree" && scripts/stage.sh target/install-stage) 7>&- 8>&- 9>&- ||
    fail "staging the data and the policy host of $id failed"
  local stage=$tree/target/install-stage/usr
  [[ $(cat "$stage/lib/kokewm/policy/BUILD" 2>/dev/null) == "$id" ]] ||
    fail "the staged policy host is not of $id"
  grep -q -a -F -- "$id" "$cargo/session/kokewm" || fail "the built kokewm does not name $id"
  rm -rf -- "$partial"
  mkdir -p -- "$partial/bin" "$partial/share" "$partial/lib"
  install -m 755 -- "$cargo/session/kokewm" "$cargo/session/kokectl" "$partial/bin/"
  install -m 755 -- "$tree/$LAUNCHER" "$partial/bin/kokewm-session"
  cp -R -- "$stage/share/kokewm" "$partial/share/kokewm"
  cp -R -- "$stage/lib/kokewm" "$partial/lib/kokewm"
  if [[ -f $tree/$PORTALS_SRC ]]; then
    install -D -m 644 -- "$tree/$PORTALS_SRC" "$partial/$PORTALS_REL"
  fi
  # A commit from before ADR-037 has none.
  if [[ -f $stage/$BACKEND_REL ]]; then
    install -D -m 644 -- "$stage/$BACKEND_REL" "$partial/$BACKEND_REL"
  fi
  echo "$commit" >"$partial/COMMIT"
  echo "$id" >"$partial/BUILD"
  # An incomplete version of the ID (maybe current, maybe running) goes only now, once its
  # replacement is built: a build that fails leaves it where current points.
  if [[ -e $out || -L $out ]]; then
    echo "replacing the incomplete $out"
    retire "$id"
  fi
  mv -T -- "$partial" "$out"
  exec 9>&-
}

# The user's xdg-desktop-portal configuration path for kokeWM.
portals_config_path() {
  local base=${XDG_CONFIG_HOME:-}
  [[ $base == /* ]] || base=$HOME/.config
  echo "$base/xdg-desktop-portal/kokewm-portals.conf"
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

# Whether the sample is to be installed: no kokewm-portals.conf in portal_config_dirs, and
# nothing at all (not even a link to nothing) at the user's path, which is checked whole
# whatever a line of portal_config_dirs makes of it.
portals_wanted() {
  local dst
  dst=$(portals_config_path)
  [[ ! -e $dst && ! -L $dst ]] && ! portals_configured
}

# Installs the version $2's kokewm-portals.conf (else data/kokewm-portals.conf of the commit
# $1) at the user's path when portals_wanted, never over anything there: written under a
# name of its own in the directory, then published by a hard link, which fails when the path
# is taken meanwhile ("kept"). Returns 1 when it cannot write.
install_portals_conf() {
  local commit=$1 out=$2 dst tmp
  portals_wanted || return 0
  dst=$(portals_config_path)
  [[ -f $out/$PORTALS_REL ]] || git -C "$REPO" cat-file -e "$commit:$PORTALS_SRC" 2>/dev/null ||
    return 0
  mkdir -p -- "${dst%/*}" && tmp=$(mktemp -- "${dst%/*}/.kokewm-portals.conf.XXXXXX") ||
    return 1
  if [[ -f $out/$PORTALS_REL ]]; then
    cat -- "$out/$PORTALS_REL" >"$tmp"
  else
    git -C "$REPO" show "$commit:$PORTALS_SRC" >"$tmp"
  fi && chmod 644 -- "$tmp" || {
    rm -f -- "$tmp"
    return 1
  }
  if ln -T -- "$tmp" "$dst" 2>/dev/null; then
    echo "installed: $dst"
  elif [[ -e $dst || -L $dst ]]; then
    echo "kept: $dst (it appeared while the sample was written)"
  else
    rm -f -- "$tmp"
    return 1
  fi
  rm -f -- "$tmp"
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

# Where xdg-desktop-portal looks first for the backends' .portal files, for kokeWM's: the
# data directories of a session do not hold the prefix.
backend_path() {
  local base=${XDG_DATA_HOME:-}
  [[ $base == /* ]] || base=$HOME/.local/share
  echo "$base/xdg-desktop-portal/portals/kokewm.portal"
}

# Links the current version's kokewm.portal at backend_path, unless the version $1 has none
# or something is there. The link follows `current`; where a version without the file is made
# current, it leads nowhere and xdg-desktop-portal passes over it with a warning. Returns 1
# when it cannot.
link_backend() {
  local out=$1 dst target=$prefix/current/$BACKEND_REL
  [[ -f $out/$BACKEND_REL ]] || return 0
  dst=$(backend_path)
  if [[ -L $dst && $(readlink -- "$dst") == "$target" ]]; then
    return 0
  fi
  if [[ -e $dst ]]; then
    echo "kept: $dst (it is not this install's: kokeWM's global shortcuts use what it says)"
    return 0
  elif [[ -L $dst ]]; then
    echo "kept: $dst (a link that leads nowhere, so applications have no global shortcuts:" \
      "remove it and install again)"
    return 0
  fi
  mkdir -p -- "${dst%/*}" && ln -s -T -- "$target" "$dst" || return 1
  echo "linked: $dst"
}

# Says what the user's portals configuration lacks for what this version serves, if anything.
portals_step() {
  local lacking
  mapfile -t lacking < <(portal_lines_lacking)
  ((${#lacking[@]} > 0)) || return 0
  echo "note: ${lacking[0]} names no backend for some of what kokeWM serves, so what" \
    "applications ask may not work: add under [preferred] and log in again" \
    "(docs/daily-use.md): ${lacking[*]:1}"
}

# Writes GDM's entry into the prefix by a rename.
write_entry() {
  local entry=$prefix/$ENTRY
  mkdir -p -- "$(dirname "$entry")"
  desktop_entry "$prefix/current/bin/kokewm-session" >"$entry.new"
  mv -f -- "$entry.new" "$entry"
}

# Whether the GDM entry $1 is the development install's of the prefix $2 from before its
# entry moved to kokewm-dev.desktop: the last word of its Exec line is the prefix's launcher,
# as this script wrote it or as docs/daily-use.md has the user wrap it (env
# VK_DRIVER_FILES=... LAUNCHER). A package's entry, another prefix's and no file are not.
old_dev_entry() {
  local line words
  line=$(grep -m 1 -E '^Exec[[:space:]]*=' -- "$1" 2>/dev/null) || return 1
  read -r -a words <<<"${line#*=}"
  ((${#words[@]} > 0)) && [[ ${words[-1]} == "$2/current/bin/kokewm-session" ]]
}

# The user's step for GDM's list, last: the line that installs the entry at $2, unless the
# entry is there already; before it, while $1 holds this install's entry from before it
# moved (where a package's goes), the line that removes that one (and then the install line
# comes last whatever $2 holds). But when a package owns $1 (pacman says so), its file was
# overwritten by an older installer's sudo line: no line removes it, the package is to be
# reinstalled instead. The two places are the script's (OLD_SYSTEM_ENTRY and SYSTEM_ENTRY);
# the tests give their own.
gdm_step() {
  local old=$1 new=$2 moved=false owner=''
  if old_dev_entry "$old" "$prefix"; then
    moved=true
    if owner=$(pacman -Qqo -- "$old" 2>/dev/null) && [[ -n $owner ]]; then
      owner=${owner//$'\n'/ }
    else
      owner=''
    fi
  fi
  if ! $moved && cmp -s -- "$prefix/$ENTRY" "$new"; then
    echo "GDM's entry $new is this one already: nothing to do with sudo"
    return 0
  fi
  if [[ -n $owner ]]; then
    echo "GDM's entry $old is the package $owner's, overwritten with this install's entry" \
      "from before it moved to $new: reinstall $owner to restore it, and do not remove it"
  elif $moved; then
    echo "This install's entry for GDM moved from $old to $new ($old is a package's now):" \
      "the first line removes the old one"
  fi
  echo "To list kokeWM (dev) in GDM, type once:"
  if $moved && [[ -z $owner ]]; then
    echo "sudo rm -- $old"
  fi
  echo "sudo install -D -m 644 $prefix/$ENTRY $new"
}

install_commit() {
  local commit id out current
  commit=$(git -C "$REPO" rev-parse --verify --quiet "$rev^{commit}") ||
    die "no commit $rev in $REPO"
  git -C "$REPO" cat-file -e "$commit:$LAUNCHER" 2>/dev/null ||
    die "the commit $commit has no $LAUNCHER: it predates the daily launcher"
  id=$(clean_build_id "$commit")
  out=$prefix/versions/$id
  echo "commit: $commit"
  echo "build: $id"
  if $dry; then
    say_recorded_switch
    local cargo_cmd="cargo build --locked --profile session -p kokewm -p kokectl"
    ! $offline || cargo_cmd="cargo build --offline --locked --profile session -p kokewm -p kokectl"
    if complete "$id"; then
      echo "installed already: $out (nothing would be built)"
    else
      [[ ! -e $out ]] || echo "would replace the incomplete $out once its build is done"
      echo "worktree: $build_dir/tree (detached at $commit)"
      echo "would build: KOKEWM_BUILD_ID=$id CARGO_TARGET_DIR=$build_dir/cargo" \
        "$cargo_cmd"
      if ! $offline && git -C "$REPO" cat-file -e "$commit:$DOTNET_PROJECT" 2>/dev/null; then
        echo "would restore: dotnet restore --locked-mode (online, only when the local NuGet" \
          "cache lacks a package)"
      fi
      echo "would stage: scripts/stage.sh target/install-stage (in the worktree)"
      echo "would install: $out"
    fi
    IFS=: read -r current _ <<<"$(links_after_switch)"
    if [[ $current == "$id" ]]; then
      echo "current is $id already"
    else
      echo "would point $prefix/current at versions/$id"
      [[ -z $current ]] || echo "would point $prefix/previous at versions/$current"
    fi
    echo "would write: $prefix/$ENTRY"
    desktop_entry "$prefix/current/bin/kokewm-session" | sed 's/^/  /'
    if portals_wanted && git -C "$REPO" cat-file -e "$commit:$PORTALS_SRC" 2>/dev/null; then
      echo "would install: $(portals_config_path)"
    fi
    if git -C "$REPO" cat-file -e "$commit:$BACKEND_SRC" 2>/dev/null; then
      [[ -e $(backend_path) || -L $(backend_path) ]] || echo "would link: $(backend_path)"
      portals_step
    fi
    gdm_step "$OLD_SYSTEM_ENTRY" "$SYSTEM_ENTRY"
    return
  fi
  mkdir -p -- "$prefix/versions"
  # One install or rollback at a time in a prefix (fd 8; the builds run without it). A build
  # takes the build lock first, never while it holds the prefix: a version that is complete
  # now needs none, unless it went while this call waited for the prefix (another install
  # removed it), and then the two are taken again in that order.
  if ! complete "$id"; then
    take_build_lock
  fi
  exec 8>"$prefix/.install.lock"
  flock 8
  if ! $build_locked && ! complete "$id"; then
    exec 8>&-
    take_build_lock
    exec 8>"$prefix/.install.lock"
    flock 8
  fi
  finish_switch
  # What a build or a removal that stopped left: only these names, in versions/.
  rm -rf -- "$prefix"/versions/.*.partial "$prefix"/versions/.*.removing
  if complete "$id"; then
    echo "installed already: $out"
  else
    build_version "$id" "$commit" "$out"
    echo "installed: $out"
  fi
  write_entry
  make_current install "$id"
  echo "current: $(version_at "$prefix/current")"
  echo "previous: $(version_at "$prefix/previous" | grep . || echo none)"
  local gone
  for gone in $(prunable); do
    retire "$gone"
    echo "removed: versions/$gone"
  done
  # The portals' configuration is the user's, not the version's: a failure to write it fails
  # nothing that was installed.
  local shipped=$out/$PORTALS_REL
  [[ -f $shipped ]] || shipped="$PORTALS_SRC of $commit"
  install_portals_conf "$commit" "$out" ||
    echo "install-session: could not write $(portals_config_path); the version is installed:" \
      "copy $shipped there by hand (docs/daily-use.md)" >&2
  link_backend "$out" ||
    echo "install-session: could not link $(backend_path); the version is installed, without" \
      "global shortcuts for applications (docs/daily-use.md)" >&2
  [[ ! -f $out/$BACKEND_REL ]] || portals_step
  gdm_step "$OLD_SYSTEM_ENTRY" "$SYSTEM_ENTRY"
}

rollback() {
  local current previous again=false
  # The links are read under the prefix's lock (but by a dry run), so that an install that
  # ends meanwhile is what the rollback goes back from, and once a switch left half-done is
  # finished (a dry run goes from the links as that would leave them). A rollback left
  # half-done is the one asked again: finishing it is all this call does.
  if ! $dry && [[ -d $prefix/versions ]]; then
    exec 8>"$prefix/.install.lock"
    flock 8
    if rollback_left_half_done; then
      again=true
    fi
    finish_switch
  fi
  if $dry; then
    say_recorded_switch
    if rollback_left_half_done; then
      again=true
    fi
  fi
  IFS=: read -r current previous <<<"$(links_after_switch)"
  if $again; then
    if $dry; then
      echo "would go back no further: current $current, previous ${previous:-none}"
      return
    fi
    echo "current: $current"
    echo "previous: ${previous:-none}"
    echo "The next kokeWM session from GDM starts $current; a running one keeps its version."
    return
  fi
  if [[ -z $previous ]] || ! complete "$previous"; then
    fail "no complete previous version in $prefix to go back to"
  fi
  if $dry; then
    echo "would point $prefix/current at versions/$previous"
    [[ -z $current ]] || echo "would point $prefix/previous at versions/$current"
    return
  fi
  make_current rollback "$previous"
  echo "current: $previous"
  echo "previous: ${current:-none}"
  echo "The next kokeWM session from GDM starts $previous; a running one keeps its version."
}

list() {
  local current previous dir id mark
  current=$(version_at "$prefix/current")
  previous=$(version_at "$prefix/previous")
  [[ -d $prefix/versions ]] || echo "no versions in $prefix"
  for dir in "$prefix"/versions/*/; do
    [[ -d $dir ]] || continue
    id=$(basename "$dir")
    mark=
    [[ $id != "$current" ]] || mark=' (current)'
    [[ $id != "$previous" ]] || mark=' (previous)'
    complete "$id" || mark+=' (incomplete)'
    echo "$id$mark commit $(cat "$dir/COMMIT" 2>/dev/null || echo unknown)"
  done
  say_recorded_switch
}

main() {
  local mode=install
  prefix=$HOME/.local/opt/kokewm rev=HEAD build_dir=$REPO/target/install-session build_locked=false
  offline=false dry=false
  while (($#)); do
    case $1 in
      --prefix | --commit | --build-dir)
        (($# > 1)) || die "$USAGE"
        case $1 in
          --prefix) prefix=$2 ;;
          --commit) rev=$2 ;;
          --build-dir) build_dir=$2 ;;
        esac
        shift 2 ;;
      --no-lock) build_locked=true; shift ;;
      --offline) offline=true; shift ;;
      --dry-run) dry=true; shift ;;
      --rollback) mode=rollback; shift ;;
      --list) mode=list; shift ;;
      *) die "$USAGE" ;;
    esac
  done
  ((EUID != 0)) || die "run it as yourself, not as root: only the sudo line it prints needs root"
  prefix=$(realpath -m -s -- "$prefix")
  build_dir=$(realpath -m -s -- "$build_dir")
  # GDM's Exec names the launcher unquoted.
  [[ $prefix =~ ^/[A-Za-z0-9._/+-]+$ && $prefix != */ ]] ||
    die "the prefix $prefix holds characters GDM's Exec line would need quoted"
  if [[ -e $prefix && ! -d $prefix/versions ]] && [[ -n $(ls -A -- "$prefix" 2>/dev/null) || ! -d $prefix ]]; then
    die "$prefix is there and is not an install of this script's"
  fi
  case $mode in
    install) install_commit ;;
    rollback) rollback ;;
    list) list ;;
  esac
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  main "$@"
fi
