#!/usr/bin/env bash
# Runs one spike process the way the host runs (diagnostics off), from the spike directory.
# Usage: run.sh nuget|sdk MODE [ARGS...]
set -euo pipefail
x4=~/git/kokeWM/target/m3-x4
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 TMPDIR=$x4/tmp X4_POLICIES=$x4/policies
which=$1; shift
case $which in
  nuget) dll=$x4/X4.Spike/bin/Release/net10.0/X4.Spike.dll ;;
  sdk) dll=$x4/X4.SdkRoslyn/bin/Release/net10.0/X4.SdkRoslyn.dll ;;
  *) echo "run.sh: nuget|sdk" >&2; exit 2 ;;
esac
exec env DOTNET_EnableDiagnostics=0 dotnet "$dll" "$@"
