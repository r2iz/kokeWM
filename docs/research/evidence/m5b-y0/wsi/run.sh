#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Y0c (throwaway): the headless kokeWM of the throwaway tree with its fake
# wp_color_manager_v1 at versions 0 (no global), 1, 2 and 3, each with driver.sh as its
# --run client, in a sandbox of its own (no display, no bus, no user configuration).
set -u
here=$(cd "$(dirname "$0")" && pwd)
bin="$KOKEWM_Y0C_BIN"
results=$here/results
rm -rf "$here/sandbox" "$results"
mkdir -p "$results"
for version in 0 1 2 3; do
  sb=$here/sandbox/v$version
  mkdir -p "$sb"/{home,config,data,state,cache,kconfig,kstate,kcache}
  mkdir -m 0700 "$sb/rt"
  out=$results/v$version
  mkdir -p "$out"
  cfg=$sb/cm.txt
  echo "version $version" >"$cfg"
  cm=()
  ((version == 0)) || cm=(KOKEWM_Y0C_CM="$cfg")
  env -i PATH=/usr/local/bin:/usr/bin:/bin HOME="$sb/home" \
    XDG_RUNTIME_DIR="$sb/rt" XDG_CONFIG_HOME="$sb/config" XDG_DATA_HOME="$sb/data" \
    XDG_STATE_HOME="$sb/state" XDG_CACHE_HOME="$sb/cache" \
    DBUS_SESSION_BUS_ADDRESS="unix:path=$sb/rt/bus" \
    DBUS_SYSTEM_BUS_ADDRESS="unix:path=$sb/rt/system-bus" \
    NO_COLOR=1 KOKEWM_LOG=info VK_LOADER_LAYERS_DISABLE='~implicit~' \
    VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json \
    "${cm[@]}" \
    timeout --kill-after=10s 360s "$bin" --backend headless --outputs 1920x1080@60 \
    --config-dir "$sb/kconfig" --state-dir "$sb/kstate" --cache-dir "$sb/kcache" \
    --x-displays 200-209 --x-socket-dir "$sb/rt" \
    --exit-after 300s --exit-when-clients-exit \
    --run "bash $here/driver.sh $cfg $version $out" \
    >"$out/kokewm.out" 2>"$out/kokewm.log"
  echo "kokewm v$version exit $?" | tee -a "$results/exits.txt"
done
