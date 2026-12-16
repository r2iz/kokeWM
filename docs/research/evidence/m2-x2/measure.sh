#!/usr/bin/env bash
# Spike X2 measurements. Run through x2env.sh (build lock + memory cap), so no build runs alongside.
set -euo pipefail
export LC_ALL=C
D=~/git/kokeWM/target/m2-x2/bin/x2-driver
H=~/git/kokeWM/target/m2-x2/cs/Koke.Policy.Host/bin/Release/net10.0
APP=$H/Koke.Policy.Host

echo "== environment"
date -Iseconds; uname -r; lscpu | grep -E "Model name"; cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor
uptime; dotnet --version; dotnet --list-runtimes | grep NETCore.App; protoc --version
echo "Google.Protobuf $(ls ~/.nuget/packages/google.protobuf/)"; grep -A1 '^name = "prost"$' ~/git/kokeWM/target/m2-x2/rust/Cargo.lock | tail -1

echo; echo "== A. 10 000 back-to-back round trips (apphost, --warmup, 3 priming pings)"
for s in ping manage full-state; do $D rtt --scenario $s --rounds 10000 --prime 3 -- $APP --warmup; done
$D rtt --scenario manage --rounds 10000 --prime 3 --transport path -- $APP --warmup
echo "-- the same without warm-up or priming"
$D rtt --scenario manage --rounds 10000 -- $APP
echo "-- inline socket completions"
DOTNET_SYSTEM_NET_SOCKETS_INLINE_COMPLETIONS=1 $D rtt --scenario manage --rounds 10000 --prime 3 -- $APP --warmup

echo; echo "== B. the first requests of a fresh host (5 hosts each)"
for variant in "none::" "warmup:--warmup:" "prime::3" "both:--warmup:3"; do
  IFS=: read -r name flag prime <<<"$variant"
  echo "-- $name"
  for _ in 1 2 3 4 5; do
    $D rtt --scenario manage --rounds 20 --prime "${prime:-0}" -- $APP $flag | grep -E "first 10|^rtt"
  done
done
echo "-- both, TieredCompilation=0"
for _ in 1 2 3; do
  DOTNET_TieredCompilation=0 $D rtt --scenario manage --rounds 20 --prime 3 -- $APP --warmup | grep -E "first 10|^rtt"
done

echo; echo "== C. sparse requests (an idle host woken per request)"
$D rtt --scenario manage --rounds 1000 --gap-us 10000 --prime 3 -- $APP --warmup
$D rtt --scenario manage --rounds 30 --gap-us 1000000 --prime 3 -- $APP --warmup

echo; echo "== D. process start to handshake (20 runs each)"
$D startup --runs 20 --hello-only -- $APP --raw-hello
$D startup --runs 20 -- $APP
$D startup --runs 20 -- $APP --warmup
$D startup --runs 20 -- dotnet $H/Koke.Policy.Host.dll
$D startup --runs 20 --transport path -- $APP
echo "-- DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1"
DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1 $D startup --runs 20 -- $APP
echo "-- DOTNET_TieredPGO=0"
DOTNET_TieredPGO=0 $D startup --runs 20 -- $APP
echo "-- DOTNET_TieredCompilation=0"
DOTNET_TieredCompilation=0 $D startup --runs 20 -- $APP

echo; echo "== E. large full state"
$D rtt --scenario full-state --windows 1024 --rounds 1000 --prime 3 -- $APP --warmup
$D rtt --scenario full-state --windows 8000 --rounds 100 --prime 3 -- $APP --warmup
uptime
