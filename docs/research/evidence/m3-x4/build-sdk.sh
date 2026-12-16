#!/usr/bin/env bash
# Builds Koke.Policy.Default (and so Sdk, Wire, Host, Google.Protobuf) offline from the throwaway
# worktree target/wt-x4 into target/m3-x4/sdk-build, the way scripts/check-cs.sh restores.
set -euo pipefail
repo=~/git/kokeWM
wt=$repo/target/wt-x4
x4=$repo/target/m3-x4
cd "$wt"
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
export TMPDIR=$x4/tmp
proj=policy/Koke.Policy.Default/Koke.Policy.Default.csproj
dotnet restore "$proj" --source "$x4/empty-feed" --configfile policy/nuget.config \
  --locked-mode --disable-build-servers
dotnet build "$proj" --no-restore --disable-build-servers -c Release \
  -p:UseSharedCompilation=false -p:UseAppHost=false -o "$x4/sdk-build"
