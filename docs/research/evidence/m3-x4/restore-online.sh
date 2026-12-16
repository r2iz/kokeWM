#!/usr/bin/env bash
# The X4 spike's one networked restore (user decision 3, 2026-10-08): Microsoft.CodeAnalysis.CSharp
# [5.9.0] from nuget.org only (the spike's nuget.config clears every other source).
set -euo pipefail
x4=~/git/kokeWM/target/m3-x4
cd "$x4"
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
export TMPDIR=$x4/tmp
date -Is
dotnet restore X4.Spike/X4.Spike.csproj --configfile nuget.config --disable-build-servers -v n
date -Is
