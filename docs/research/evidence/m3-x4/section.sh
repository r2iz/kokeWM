#!/usr/bin/env bash
# One measurement section under the build lock (no build runs alongside) and a 4G cap:
#   target/m3-x4/section.sh SECTION nice19|nice0
set -euo pipefail
repo=~/git/kokeWM
cd "$repo"
section=$1 tag=$2
# measure.py runs the spike processes under nice 19 for the tag nice19; the driver itself (and so
# the latency section's kokeWM end) keeps the normal priority.
exec flock target/locks/build.lock scripts/capped.sh --mem 4G --timeout 30m -- \
  env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
  python3 "$repo/target/m3-x4/measure.py" "$section" "$tag"
