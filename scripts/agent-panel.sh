#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The agent consent panel, written in C# (crates/kokewm-core/panel) and embedded in kokeWM as
# the Rust data it generates, panel/generated/panel.rs. That file is committed, so cargo needs
# no .NET; kokewm-core's build.rs refuses it when it is older than its sources.
#   scripts/agent-panel.sh regen   generates it again; a failed run leaves it as it was
#   scripts/agent-panel.sh check   runs the C# tests, generates it aside and compares the
#                                  bytes (scripts/check-cs.sh, CI)
# Offline: the packages come from the local NuGet cache, by the committed lock files.
set -euo pipefail
cd "$(dirname "$0")/.."
if (($# != 1)) || [[ $1 != regen && $1 != check ]]; then
  echo "usage: scripts/agent-panel.sh regen|check" >&2
  exit 2
fi
[[ -n ${KOKEWM_CAPPED:-} ]] || exec scripts/capped.sh --mem 8G --timeout 10m -- "$0" "$@"
# shellcheck source=scripts/policy-host.sh
source scripts/policy-host.sh
policy_host_drop_nuget_feeds
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0
panel=crates/kokewm-core/panel
generated=$panel/generated/panel.rs
work=$PWD/target/agent-panel
export TMPDIR=$work/tmp
mkdir -p "$TMPDIR" "$work/empty-feed" "$panel/generated"
exec 9>"$work/.lock"
flock 9

build() {
  dotnet restore "$1" --source "$work/empty-feed" --configfile "$panel/nuget.config" \
    --locked-mode --disable-build-servers
  dotnet build "$1" --no-restore --disable-build-servers -p:UseSharedCompilation=false
}

# Beside the generated file, so that the rename replaces it whole.
made=$(mktemp "$panel/generated/.panel.XXXXXX")
trap 'rm -f "$made"' EXIT
if [[ $1 == check ]]; then
  build "$panel/Koke.AgentPanel.slnx"
  dotnet test "$panel/Koke.AgentPanel.slnx" --no-build --no-restore --disable-build-servers
else
  # The generator stamps the sources as they are when it runs: they must be those it was built
  # from.
  touch "$work/build-start"
  build "$panel/Koke.AgentPanel.Generator/Koke.AgentPanel.Generator.csproj"
fi
dotnet "$work/bin/Koke.AgentPanel.Generator/Debug/net11.0/Koke.AgentPanel.Generator.dll" \
  "$PWD" "$made"
if [[ $1 == check ]]; then
  if ! diff -u "$generated" "$made"; then
    echo "agent-panel: $generated is not what its C# sources make;" \
      "run scripts/agent-panel.sh regen" >&2
    exit 1
  fi
  echo "agent-panel: $generated ok"
else
  changed=$(find "$panel" policy/Koke.Policy.Sdk -newer "$work/build-start" \
    \( -name '*.cs' -o -name '*.csproj' -o -name '*.props' \) -not -path '*/obj/*')
  if [[ -n $changed ]]; then
    echo "agent-panel: changed while it was generated, run it again: $changed" >&2
    exit 1
  fi
  chmod 644 "$made"
  mv -f "$made" "$generated"
  echo "agent-panel: wrote $generated"
fi
