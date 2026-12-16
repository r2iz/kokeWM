#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The C# default policy host (policy/Koke.Policy.Default; M2 W7) for the user's sessions
# (S6b's s6-policy and U4, m2-plan 7.0, 7.6, 7.7): published beside the TTY subject, and the
# [policy] section a session's config.toml takes from it. Usage:
#   scripts/policy-host.sh publish [DIR]  publishes the host, offline (the packages from the
#                                         local NuGet cache, as scripts/check-cs.sh restores
#                                         them) and framework-dependent (`dotnet` runs its
#                                         dll on the installed .NET), into DIR (default
#                                         target/tty-subject/policy), with the source tree's
#                                         build ID (scripts/tty-run.sh --build-id) in
#                                         DIR/BUILD. DIR is emptied first, so it must be
#                                         inside the repository's target/ (after links and
#                                         `..`, and not target/ itself); any other DIR is
#                                         refused with exit 2
#   scripts/policy-host.sh section [DIR]  prints the [policy] section for the tree as it is
#                                         now; exits 1 when it names no host
# A relative DIR is taken from the repository root.
# The subject's preparation (tty-run.sh's header) publishes it after building kokewm. A
# session's config.toml names the host only when it is published and its BUILD is the
# source tree's build ID, as the subject's must be; otherwise the section is a comment that
# says why, and kokeWM's built-in FloatingPolicy decides. The host runs with .NET's
# diagnostics off, so that the runtime makes no socket in the temporary directory.
#
# Sourced (the session scripts, the e2e tests), it defines its functions and runs nothing.
# shellcheck disable=SC2034 # the variables are read by the scripts that source this file

POLICY_HOST_DIR=target/tty-subject/policy
POLICY_HOST_DLL=Koke.Policy.Default.dll
POLICY_HOST_PROJECT=policy/Koke.Policy.Default/Koke.Policy.Default.csproj

# Drops the variables through which a restore would take NuGet feeds or fallback folders
# of its own: MSBuild's RestoreSources, RestoreAdditionalProjectSources,
# RestoreFallbackFolders, RestoreAdditionalProjectFallbackFolders and
# RestoreAdditionalProjectFallbackFoldersExcludes, by any case (its property names ignore
# case; matched in the C locale, where no I lowers to a dotless i), and NuGet's
# NUGET_FALLBACK_PACKAGES. A restore then takes its feeds from policy/nuget.config and its
# command line alone; NUGET_PACKAGES (where the local cache is) stays.
# scripts/check-cs.sh, scripts/tier3-subject.sh and scripts/tier4-subject.sh source this
# file for it, and scripts/stage.sh's stage_restore (scripts/system-install.sh fetch) calls
# it; the same function is in scripts/install-session.sh.
policy_host_drop_nuget_feeds() {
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

# Publishes the host into the directory $1 with the build ID $2 in its BUILD file, from the
# repository root. $1 is emptied first, and BUILD is written last: a failed publish leaves
# no BUILD, so no session names a half-published host. $1 must resolve (links and `..`
# followed) to a directory inside target/; anything else is refused (exit 2) before
# anything is emptied, and the resolved directory is the one emptied and published into.
policy_host_publish() {
  local dir=$1 id=$2 feed=target/policy-host/empty-feed target
  [[ -n $dir && -n $id ]] || return 2
  target=$(realpath -m -- target) && dir=$(realpath -m -- "$dir") || return 2
  if [[ $dir != "$target"/?* ]]; then
    echo "policy-host: refusing to empty $1 ($dir): it is not inside $target" >&2
    return 2
  fi
  rm -rf -- "$dir" && mkdir -p -- "$dir" "$feed" || return 1
  (
    export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
    export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
    policy_host_drop_nuget_feeds
    dotnet restore "$POLICY_HOST_PROJECT" --source "$feed" --configfile policy/nuget.config \
      --locked-mode --disable-build-servers &&
      dotnet publish "$POLICY_HOST_PROJECT" --no-restore --disable-build-servers \
        --configuration Release --no-self-contained -p:UseAppHost=false \
        -p:UseSharedCompilation=false --output "$dir"
  ) || return 1
  [[ -f $dir/$POLICY_HOST_DLL ]] || return 1
  echo "$id" >"$dir/BUILD"
}

# The [policy] section of a session's config.toml for the source tree whose build ID is $2,
# with the host published in the directory $1: the host when its dll is there and its BUILD
# is $2 (exit 0), else a comment that says why (exit 1; FloatingPolicy decides). Given a
# file $3, each host kokeWM starts first writes its pid there (`sh` execs the host, which
# keeps the pid), for a session whose user kills it by that pid.
policy_host_section() {
  local dir=$1 id=$2 pid_file=${3:-} dll built why='' host word words=''
  dll=$(realpath -m -- "$dir/$POLICY_HOST_DLL") || return 2
  built=$(cat -- "$dir/BUILD" 2>/dev/null) || built=''
  if [[ ! -f $dll ]]; then
    why="$dir/$POLICY_HOST_DLL is not published"
  elif [[ $built != "$id" ]]; then
    why="$dir is the build ${built:-of no BUILD file}, not this tree's $id"
  fi
  if [[ -n $why ]]; then
    echo "# No [policy] host: $why (scripts/policy-host.sh publish)."
    echo "# kokeWM's built-in FloatingPolicy decides."
    return 1
  fi
  host=(env DOTNET_EnableDiagnostics=0 dotnet "$dll")
  # shellcheck disable=SC2016 # the host's sh expands these
  [[ -z $pid_file ]] || host=(/bin/sh -c 'echo "$$" >"$0" && exec "$@"' "$pid_file" "${host[@]}")
  for word in "${host[@]}"; do
    word=${word//\\/\\\\}
    word=${word//\"/\\\"}
    words+="${words:+, }\"$word\""
  done
  cat <<EOF
# The C# default policy (scripts/policy-host.sh publish, this tree's build), with .NET's
# diagnostics off. kokeWM starts it again when it fails; FloatingPolicy decides meanwhile.
[policy]
host = [$words]
EOF
}

policy_host_main() {
  set -euo pipefail
  local self dir=${2:-$POLICY_HOST_DIR} id status
  self=$(realpath "${BASH_SOURCE[0]}")
  cd "$(dirname "$self")/.."
  case ${1:-} in
    publish)
      # A runaway build is killed alone, not by the kernel's OOM killer (scripts/capped.sh).
      [[ -n ${KOKEWM_CAPPED:-} ]] ||
        exec scripts/capped.sh --mem 8G --timeout 15m -- "$self" "$@"
      unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
      mkdir -p target/tmp
      export TMPDIR=$PWD/target/tmp
      id=$(scripts/tty-run.sh --build-id)
      policy_host_publish "$dir" "$id" || {
        status=$?
        echo "policy-host: publishing into $dir failed" >&2
        return "$status"
      }
      echo "policy-host: published the build $id into $dir"
      ;;
    section)
      id=$(scripts/tty-run.sh --build-id)
      policy_host_section "$dir" "$id"
      ;;
    *)
      echo "usage: scripts/policy-host.sh publish|section [DIR]" >&2
      return 2
      ;;
  esac
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  policy_host_main "$@"
fi
