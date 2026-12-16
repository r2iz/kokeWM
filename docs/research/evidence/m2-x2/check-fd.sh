#!/usr/bin/env bash
# Spike X2: the inherited policy socket's fd flags inside the host, and the priming with one ping.
set -euo pipefail
D=~/git/kokeWM/target/m2-x2/bin/x2-driver
APP=~/git/kokeWM/target/m2-x2/cs/Koke.Policy.Host/bin/Release/net10.0/Koke.Policy.Host
$D rtt --scenario manage --rounds 2 --gap-us 3000000 -- $APP --warmup > /dev/null &
driver=$!
sleep 1.5
host=$(pgrep -P "$driver")
fd=$(tr '\0' '\n' < /proc/$host/environ | sed -n 's/^KOKE_POLICY_FD=//p')
echo "host pid=$host KOKE_POLICY_FD=$fd -> $(readlink /proc/$host/fd/$fd)"
grep flags /proc/$host/fdinfo/$fd
wait "$driver"
echo "-- warm-up and one priming ping"
for _ in 1 2 3 4 5; do $D rtt --scenario manage --rounds 20 --prime 1 -- $APP --warmup | grep -E "first 10"; done
