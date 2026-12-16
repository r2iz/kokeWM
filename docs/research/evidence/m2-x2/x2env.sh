#!/usr/bin/env bash
# Spike X2: runs a command with the spike's environment, under the shared build lock and a memory cap.
#   x2env.sh [--mem SIZE] [--timeout DURATION] -- COMMAND...
set -euo pipefail
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
export CARGO_TARGET_DIR=~/git/kokeWM/target/worker-m2-x2
export CARGO_BUILD_JOBS=4
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_GENERATE_ASPNET_CERTIFICATE=false
export DOTNET_ADD_GLOBAL_TOOLS_TO_PATH=false DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
export DOTNET_CLI_UI_LANGUAGE=en MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
mem=8G
limit=20m
while (($#)); do
  case $1 in
    --mem) mem=$2; shift 2 ;;
    --timeout) limit=$2; shift 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done
exec flock ~/git/kokeWM/target/locks/build.lock \
  ~/git/kokeWM/scripts/capped.sh --mem "$mem" --timeout "$limit" -- "$@"
