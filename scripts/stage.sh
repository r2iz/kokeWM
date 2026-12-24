#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The tree an installed kokeWM reads, staged in the repository (m3-plan K2, 3 の 38, 6.2,
# 7.0): DIR/usr/share/kokewm, the data directory, with skel/ (data/skel: the defaults kokeWM
# copies into a user's directories) and skills/ (data/skills: what an agent reads to use
# kokeWM, without its samples' builds), and DIR/usr/lib/kokewm, the library directory, with
# agent-sdk/ (Koke.Agent.Sdk's assembly and its documentation) and policy/ (the C# policy
# host Koke.Policy.Launcher, published as scripts/policy-host.sh publishes, offline and framework-dependent, with the source tree's build ID in
# policy/BUILD); and DIR/usr/share/xdg-desktop-portal/portals/kokewm.portal, which tells
# xdg-desktop-portal of kokeWM's own backend (ADR-037). The e2e tests and the S7 session run
# kokewm with
#   --data-dir DIR/usr/share/kokewm --lib-dir DIR/usr/lib/kokewm
# Usage:
#   scripts/stage.sh [DIR]     DIR (default target/stage; a relative one is taken from the
#                              repository root) is emptied first, so it must be inside the
#                              repository's target/ (after links and `..`, and not target/
#                              itself); any other DIR is refused with exit 2
# Sourced (scripts/system-install.sh, the tests), it defines its functions and runs nothing.

# shellcheck source=scripts/policy-host.sh
source "$(dirname "${BASH_SOURCE[0]}")/policy-host.sh"

STAGE_DIR=target/stage
STAGE_HOST_PROJECT=policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj
STAGE_HOST_DLL=Koke.Policy.Launcher.dll
STAGE_SDK_PROJECT=sdk/Koke.Agent.Sdk/Koke.Agent.Sdk.csproj
STAGE_SDK_OUT=target/agent-sdk-publish

# Stages the tree into the directory $1 with the build ID $2, from the repository root. $1
# must resolve (links and `..` followed) to a directory inside target/; anything else is
# refused (exit 2) before anything is emptied. The skel and the skills are copied first, then
# the agent SDK and the host published (which writes its BUILD last).
stage_tree() {
  local dir=$1 id=$2 target share lib
  [[ -n $dir && -n $id ]] || return 2
  target=$(realpath -m -- target) && dir=$(realpath -m -- "$dir") || return 2
  if [[ $dir != "$target"/?* ]]; then
    echo "stage: refusing to empty $1 ($dir): it is not inside $target" >&2
    return 2
  fi
  share=$dir/usr/share/kokewm
  lib=$dir/usr/lib/kokewm
  rm -rf -- "$dir" && mkdir -p -- "$share" "$lib" || return 1
  cp -R -- data/skel "$share/skel" || return 1
  cp -R -- data/skills "$share/skills" || return 1
  find "$share/skills" -type d \( -name bin -o -name obj \) -prune -exec rm -rf -- {} + ||
    return 1
  install -D -m 644 -- data/kokewm.portal \
    "$dir/usr/share/xdg-desktop-portal/portals/kokewm.portal" || return 1
  stage_agent_sdk "$lib/agent-sdk" "$id" || return 1
  POLICY_HOST_PROJECT=$STAGE_HOST_PROJECT POLICY_HOST_DLL=$STAGE_HOST_DLL \
    policy_host_publish "$lib/policy" "$id"
}

# Stages the agent SDK of the build $2 into the directory $1: the assembly a program
# references and its documentation, not the rest of what dotnet publishes. It has no package
# reference, so stage_restore has nothing to fetch for it.
stage_agent_sdk() {
  local dir=$1 id=$2
  POLICY_HOST_PROJECT=$STAGE_SDK_PROJECT POLICY_HOST_DLL=Koke.Agent.Sdk.dll \
    policy_host_publish "$STAGE_SDK_OUT" "$id" || return 1
  mkdir -p -- "$dir" &&
    cp -- "$STAGE_SDK_OUT"/Koke.Agent.Sdk.{dll,xml} "$dir/"
}

# Restores the packages of the host stage_tree publishes (Koke.Policy.Launcher's, whose lock
# holds the compiler's too) into the local NuGet cache (NUGET_PACKAGES, else NuGet's own), from
# the repository root: online, from nuget.org alone (policy/nuget.config, no feed of the
# caller's: J-12031) and locked to its packages.lock.json, so that stage_tree's offline restore
# then finds them all (scripts/system-install.sh fetch, a package's prepare()). NuGet's audit
# is off: a vulnerability published after a release (NU1901-NU1904, errors under
# TreatWarningsAsErrors) would otherwise fail that release's build.
stage_restore() {
  (
    export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
    export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
    policy_host_drop_nuget_feeds
    dotnet restore "$STAGE_HOST_PROJECT" --configfile policy/nuget.config --locked-mode \
      --disable-build-servers -p:NuGetAudit=false
  )
}

stage_main() {
  set -euo pipefail
  local self dir=${1:-$STAGE_DIR} id status
  self=$(realpath "${BASH_SOURCE[0]}")
  cd "$(dirname "$self")/.."
  # A runaway build is killed alone, not by the kernel's OOM killer (scripts/capped.sh).
  [[ -n ${KOKEWM_CAPPED:-} ]] || exec scripts/capped.sh --mem 8G --timeout 15m -- "$self" "$@"
  unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
  mkdir -p target/tmp
  export TMPDIR=$PWD/target/tmp
  id=$(scripts/tty-run.sh --build-id)
  stage_tree "$dir" "$id" || {
    status=$?
    echo "stage: staging into $dir failed" >&2
    return "$status"
  }
  echo "stage: staged the build $id into $dir:" \
    "--data-dir $dir/usr/share/kokewm --lib-dir $dir/usr/lib/kokewm"
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  stage_main "$@"
fi
