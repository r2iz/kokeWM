#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Spike X1 (M2 plan, stage 0): virtual pointer and keyboard on a private headless sway 1.12.
# Every process runs with a cleared environment: HOME and the XDG base directories in a
# sandbox under target/m2-x1/sb-*, the sandbox's own session bus, and sway's socket by
# absolute path. Holds the e2e lock and one GPU slot, like the e2e harness.
#   target/m2-x1/run.sh SCENARIO...      (s1 to s7; build probe/ first, into target/worker-m2-x1)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
probe=$repo/target/worker-m2-x1/debug/x1-probe
kokewm=$repo/target/e2e-subject/debug/kokewm
out=$here/out
mkdir -p "$out"

unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS

# Output: 1920x1080 at scale 1.5, so the layout is 1280x720 logical.
mode_w=1920 mode_h=1080 scale=1.5 lay_w=1280 lay_h=720

groups=()
cleanup() {
  local g
  for g in "${groups[@]}"; do kill -TERM -- "-$g" 2>/dev/null || true; done
  sleep 0.5
  for g in "${groups[@]}"; do kill -KILL -- "-$g" 2>/dev/null || true; done
  groups=()
}
trap cleanup EXIT

# session_start NAME: sets sb, rt, sock, ipc, sway_pid, and the env array senv.
session_start() {
  local name=$1
  sb=$here/sb-$name
  rm -rf "$sb"
  mkdir -m 700 -p "$sb"
  local d
  for d in home config data cache state run; do mkdir -m 700 "$sb/$d"; done
  rt=$sb/run
  senv=(HOME="$sb/home" XDG_CONFIG_HOME="$sb/config" XDG_DATA_HOME="$sb/data"
    XDG_CACHE_HOME="$sb/cache" XDG_STATE_HOME="$sb/state" XDG_RUNTIME_DIR="$rt"
    DBUS_SESSION_BUS_ADDRESS="unix:path=$rt/bus" PATH="$PATH")
  cat >"$rt/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$rt/bus</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>
EOF
  setsid env -i "${senv[@]}" dbus-daemon --config-file="$rt/bus.conf" --nofork \
    >"$out/$name.dbus.log" 2>&1 </dev/null &
  groups+=($!)
  cat >"$rt/sway.cfg" <<EOF
output HEADLESS-1 mode ${mode_w}x${mode_h}@60Hz scale $scale
default_border none
gaps inner 0
swaybg_command -
swaynag_command -
xwayland disable
EOF
  setsid env -i "${senv[@]}" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
    WLR_RENDERER=gles2 VK_LOADER_LAYERS_DISABLE='~implicit~' WAYLAND_DEBUG=server \
    sway -c "$rt/sway.cfg" >"$out/$name.sway.log" 2>&1 </dev/null &
  sway_pid=$!
  groups+=("$sway_pid")
  local i
  for i in $(seq 100); do
    sock=$(cd "$rt" && ls -1 wayland-* 2>/dev/null | grep -v lock | head -1 || true)
    ipc=$(cd "$rt" && ls -1 sway-ipc.* 2>/dev/null | head -1 || true)
    [[ -n $sock && -n $ipc ]] && break
    sleep 0.1
  done
  [[ -n $sock && -n $ipc ]] || { echo "sway did not start"; exit 1; }
  sock=$rt/$sock
  ipc=$rt/$ipc
  for i in $(seq 50); do swaymsg_ -t get_outputs >/dev/null 2>&1 && break; sleep 0.1; done
  echo "== $name: sway pid $sway_pid socket $sock"
}

swaymsg_() { env -i "${senv[@]}" SWAYSOCK="$ipc" swaymsg "$@"; }

# in_session CMD...: runs CMD with the sandbox environment and sway's socket.
in_session() { env -i "${senv[@]}" WAYLAND_DISPLAY="$sock" "$@"; }

inject() { # inject LOG STEP...
  local log=$1; shift
  setsid env -i "${senv[@]}" WAYLAND_DEBUG=1 \
    "$probe" inject --socket "$sock" --host-pid "$sway_pid" "$@" >"$log" 2>"$log.wire" </dev/null &
  groups+=($!)
  echo $!
}

window() { # window LOG READY UNTIL
  setsid env -i "${senv[@]}" WAYLAND_DEBUG=1 \
    "$probe" window --socket "$sock" --host-pid "$sway_pid" --keymaps "$out" \
    --ready "$2" --until "$3" >"$1" 2>"$1.wire" </dev/null &
  groups+=($!)
  echo $!
}

wait_file() { local i; for i in $(seq 300); do [[ -e $1 ]] && return 0; sleep 0.1; done; echo "timeout: $1"; return 1; }

session_stop() {
  local f
  for f in "$out"/received-*.xkb; do [[ -e $f ]] && mv "$f" "$out/$1.${f##*/}"; done
  swaymsg_ -t get_inputs >"$out/$1.inputs.txt" 2>&1 || true
  swaymsg_ -t get_seats >"$out/$1.seats.txt" 2>&1 || true
  cleanup
  rm -rf "$sb"
}

keymaps() {
  local kenv=(HOME="$here" XDG_CONFIG_HOME="$here/nonexistent")
  env -i "${kenv[@]}" PATH="$PATH" xkbcli compile-keymap --layout us >"$here/us.xkb"
  env -i "${kenv[@]}" PATH="$PATH" xkbcli compile-keymap --layout us --variant dvorak >"$here/dvorak.xkb"
}

# Center of the layout, at 1/256 logical px precision.
center=( $((lay_w * 256 / 2 + 128)) $((lay_h * 256 / 2 + 64)) $((lay_w * 256)) $((lay_h * 256)) )
at_center="move=${center[0]},${center[1]},${center[2]},${center[3]}"

# s1: devices first, then a receiver window; motion, click, keys, Shift, wheel.
s1() {
  session_start s1
  local d=$sb/flags; mkdir -p "$d"
  inject "$out/s1.inject.log" seat vp seat vk="$here/us.xkb" seat touch="$d/devices" \
    wait="$d/ready" sleep=300 "$at_center" sleep=200 click=272 sleep=100 \
    key=35 key=36 down=42 key=30 up=42 axis=1 sleep=300 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  window "$out/s1.window.log" "$d/ready" "$d/finish" >/dev/null
  wait_file "$d/finish"; sleep 0.5
  swaymsg_ -t get_tree >"$out/s1.tree.json"
  session_stop s1
}

# s2: the receiver window maps while the seat has no capabilities; devices come later.
s2() {
  session_start s2
  local d=$sb/flags; mkdir -p "$d"
  window "$out/s2.window.log" "$d/ready" "$d/finish" >/dev/null
  wait_file "$d/ready"
  inject "$out/s2.inject.log" seat vp vk="$here/us.xkb" seat sleep=500 \
    key=35 sleep=200 "$at_center" sleep=200 key=36 sleep=200 \
    drop-vp sleep=300 drop-vk sleep=300 seat touch="$d/finish" >/dev/null
  wait_file "$d/finish"; sleep 0.5
  session_stop s2
}

# s3: whose keymap reaches the client: a dvorak VK, then a us keymap on the same VK.
s3() {
  session_start s3
  local d=$sb/flags; mkdir -p "$d"
  inject "$out/s3.inject.log" vp vk="$here/dvorak.xkb" touch="$d/devices" wait="$d/ready" \
    "$at_center" sleep=200 key=35 sleep=200 keymap="$here/us.xkb" sleep=300 key=35 \
    sleep=300 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  window "$out/s3.window.log" "$d/ready" "$d/finish" >/dev/null
  wait_file "$d/finish"; sleep 0.5
  swaymsg_ -t get_inputs >"$out/s3.inputs-live.txt" 2>&1 || true
  session_stop s3
}

# s4 KEYMAP: foot reads one line; the VK types the keycodes of h j k l and Enter: h with
# Shift's key only, j with Shift's key and its modifiers request.
s4() {
  local km=$1 name=s4-$1
  session_start "$name"
  local d=$sb/flags; mkdir -p "$d"
  local result=$out/$name.typed.txt
  rm -f "$result"
  inject "$out/$name.inject.log" vp vk="$here/$km.xkb" touch="$d/devices" wait="$d/foot" \
    sleep=1500 "$at_center" sleep=300 down=42 key=35 up=42 down=42 mods=1,0,0,0 key=36 \
    up=42 mods=0,0,0,0 key=37 key=38 key=28 sleep=500 \
    touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  setsid env -i "${senv[@]}" WAYLAND_DISPLAY="$sock" WAYLAND_DEBUG=1 \
    foot sh -c "touch '$d/foot'; IFS= read -r line; printf '%s\n' \"\$line\" >'$result'" \
    >"$out/$name.foot.log" 2>&1 </dev/null &
  groups+=($!)
  wait_file "$d/finish"; sleep 0.5
  echo "typed with $km: $(cat "$result" 2>/dev/null || echo '<nothing>')"
  session_stop "$name"
}

# s5: a nested kokeWM (M1b) as the focused window; the devices exist before it starts.
s5() {
  session_start s5
  local d=$sb/flags; mkdir -p "$d"
  inject "$out/s5.inject.log" seat vp vk="$here/us.xkb" seat touch="$d/devices" \
    wait="$d/kokewm" sleep=500 "$at_center" sleep=200 click=272 sleep=100 key=35 key=36 \
    sleep=500 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  swaymsg_ -r -t get_inputs >"$out/s5.inputs-live.json"
  setsid env -i "${senv[@]}" WAYLAND_DISPLAY="$sock" WAYLAND_DEBUG=client NO_COLOR=1 \
    VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json \
    "$kokewm" --backend nested --validation fatal --exit-after 60s \
    >"$out/s5.kokewm.out" 2>"$out/s5.kokewm.log" </dev/null &
  groups+=($!)
  local i
  for i in $(seq 300); do grep -q KOKEWM_READY "$out/s5.kokewm.out" 2>/dev/null && break; sleep 0.1; done
  grep KOKEWM_READY "$out/s5.kokewm.out" || { echo "kokewm not ready"; tail -20 "$out/s5.kokewm.log"; }
  sleep 1
  touch "$d/kokewm"
  sleep 0.9
  swaymsg_ -r -t get_seats >"$out/s5.seats-live.json"
  wait_file "$d/finish"; sleep 0.5
  swaymsg_ -t get_tree >"$out/s5.tree.json"
  session_stop s5
}

# s6: two virtual keyboards (us, dvorak) typing in turn: the keymaps the client receives.
s6() {
  session_start s6
  local d=$sb/flags; mkdir -p "$d"
  inject "$out/s6.inject.log" vp vk="$here/us.xkb" vk2="$here/dvorak.xkb" touch="$d/devices" \
    wait="$d/ready" "$at_center" sleep=200 key=35 sleep=100 key2=35 sleep=100 key2=36 \
    sleep=100 key=35 sleep=100 key=36 sleep=300 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  window "$out/s6.window.log" "$d/ready" "$d/finish" >/dev/null
  wait_file "$d/finish"; sleep 0.5
  session_stop s6
}

# s7: a key before any keymap.
s7() {
  session_start s7
  inject "$out/s7.inject.log" vk0 seat key=35 seat >/dev/null
  sleep 1
  session_stop s7
}

keymaps
for s in "$@"; do
  case $s in
    s4) s4 us; s4 dvorak ;;
    *) "$s" ;;
  esac
done
