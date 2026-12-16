#!/usr/bin/env bash
# Offline from here on: the local NuGet cache alone (an empty source), locked mode, no build servers.
set -euo pipefail
x4=~/git/kokeWM/target/m3-x4
cd "$x4"
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
export TMPDIR=$x4/tmp
for p in X4.Spike X4.SdkRoslyn; do
  dotnet restore $p/$p.csproj --source "$x4/empty-feed" --configfile nuget.config --locked-mode --disable-build-servers
  dotnet build $p/$p.csproj --no-restore --disable-build-servers -c Release -p:UseSharedCompilation=false
done
