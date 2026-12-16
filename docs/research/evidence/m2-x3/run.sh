#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Spike X3 (M2 plan, stage 0): fcitx5 5.1.22 + fcitx5-skk over input-method-v2 in a private
# headless sway 1.12, without kokeWM. Built on X1's runner (target/m2-x1/run.sh) and probe.
# Every process runs with a cleared environment: HOME and the XDG base directories in a
# sandbox under target/m2-x3/sb-*, the sandbox's own session bus (no service activation),
# sway's socket by absolute path. fcitx5 gets a copy of the default libskk rule and of
# SKK-JISYO.L (target/m2-x3/skk/), never the user's ~/.config/fcitx5 or ~/.local/share.
# Holds the e2e lock and one GPU slot, like the e2e harness.
#   target/m2-x3/run.sh SCENARIO...      (smoke socket socket-display held xim)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
probe=$repo/target/worker-m2-x3/debug/x3-probe
out=$here/out
mkdir -p "$out"

unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS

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
    DBUS_SESSION_BUS_ADDRESS="unix:path=$rt/bus" PATH="$PATH" LANG=ja_JP.UTF-8)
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
input type:keyboard repeat_delay 400
input type:keyboard repeat_rate 40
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

# The sandbox's fcitx5 profile: keyboard-jp (inactive) and skk, the copied default rule and
# SKK-JISYO.L, the user dictionary inside the sandbox.
fcitx_config() {
  local c=$sb/config/fcitx5 d=$sb/data
  mkdir -p "$c/conf" "$d/fcitx5/skk" "$d/libskk/rules"
  cat >"$c/profile" <<'EOF'
[Groups/0]
Name=Default
Default Layout=jp
DefaultIM=skk

[Groups/0/Items/0]
Name=keyboard-jp
Layout=

[Groups/0/Items/1]
Name=skk
Layout=

[GroupOrder]
0=Default
EOF
  cat >"$c/conf/skk.conf" <<'EOF'
Rule=default
EggLikeNewLine=False
EOF
  cat >"$d/fcitx5/skk/dictionary_list" <<EOF
type=file,file=\$FCITX_CONFIG_DIR/skk/user.dict,mode=readwrite
type=file,file=$here/skk/SKK-JISYO.L,mode=readonly
EOF
  cp -r "$here/skk/rule-default" "$d/libskk/rules/default"
}

# fcitx_start NAME HOW [EXTRA_ENV...]: HOW is display (WAYLAND_DISPLAY=sway's socket) or
# socket (WAYLAND_SOCKET from a checked connection, WAYLAND_DISPLAY unset) or socket+display.
fcitx_start() {
  local name=$1 how=$2; shift 2
  [[ ${senv[*]} == *"DBUS_SESSION_BUS_ADDRESS=unix:path=$sb/"* ]] ||
    { echo "refusing: the bus is not the sandbox's"; exit 1; }
  local fenv=("${senv[@]}" LIBSKK_DATA_PATH="$sb/data/libskk" WAYLAND_DEBUG=client "$@")
  local cmd=(fcitx5 --verbose='*=4,waylandim=5,key_trace=5,xcb=5,xim=5,skk=5')
  case $how in
    display)
      setsid env -i "${fenv[@]}" WAYLAND_DISPLAY="$sock" "${cmd[@]}" \
        >"$out/$name.fcitx5.out" 2>"$out/$name.fcitx5.log" </dev/null &
      ;;
    socket)
      setsid env -i "${fenv[@]}" "$probe" launch --socket "$sock" --host-pid "$sway_pid" \
        -- "${cmd[@]}" >"$out/$name.fcitx5.out" 2>"$out/$name.fcitx5.log" </dev/null &
      ;;
    socket+display)
      setsid env -i "${fenv[@]}" WAYLAND_DISPLAY="$sock" "$probe" launch --socket "$sock" \
        --host-pid "$sway_pid" -- "${cmd[@]}" \
        >"$out/$name.fcitx5.out" 2>"$out/$name.fcitx5.log" </dev/null &
      ;;
  esac
  fcitx_pid=$!
  groups+=("$fcitx_pid")
  local i
  for i in $(seq 200); do
    grep -q 'get_input_method(' "$out/$name.fcitx5.log" 2>/dev/null && break
    sleep 0.1
  done
  grep -q 'get_input_method(' "$out/$name.fcitx5.log" ||
    echo "fcitx5 never asked for an input method"
  sleep 1
  echo "fcitx5 pid $fcitx_pid"
}

# The Wayland connections that a pid holds to sway: its unix sockets whose peer is one that
# sway accepted on its socket path (sway is not dumpable, so its /proc/PID/fd is closed to us).
# Read only; only the lines of that pid and of sway's socket path are kept.
connections() { # connections LABEL PID
  local label=$1 pid=$2
  ss -xpn 2>/dev/null | python3 -c '
import sys
pid, sock, keep = sys.argv[1], sys.argv[2], sys.argv[3]
sway, own, kept = set(), [], []
for line in sys.stdin:
    f = line.split()
    if len(f) < 8:
        continue
    if f[4] == sock:
        sway.add(f[5]); kept.append(line)
    elif f"pid={pid}," in line:
        own.append(f); kept.append(line)
open(keep, "w").writelines(kept)
to_sway = [o for o in own if o[7] in sway]
print(f"pid {pid}: {len(own)} connected unix sockets, {len(to_sway)} of them to sway")
for o in own:
    print(f"  local {o[4]} {o[5]} peer {o[7]}" + ("  <- sway" if o in to_sway else ""))
' "$pid" "$sock" "$out/$label.ss.txt" | tee -a "$out/$label.connections.txt" || true
}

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

# foot_start NAME RESULT READY: foot runs a shell that appends every line it reads to RESULT.
foot_start() {
  local name=$1 result=$2 ready=$3
  rm -f "$result"
  setsid env -i "${senv[@]}" WAYLAND_DISPLAY="$sock" WAYLAND_DEBUG=1 \
    foot sh -c "touch '$ready'; while IFS= read -r line; do printf '%s\n' \"\$line\" >>'$result'; done" \
    >"$out/$name.foot.log" 2>&1 </dev/null &
  foot_pid=$!
  groups+=("$foot_pid")
}

wait_file() { local i; for i in $(seq 600); do [[ -e $1 ]] && return 0; sleep 0.1; done; echo "timeout: $1"; return 1; }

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
  env -i "${kenv[@]}" PATH="$PATH" xkbcli compile-keymap --layout jp --model pc105 >"$here/jp.xkb"
  env -i "${kenv[@]}" PATH="$PATH" xkbcli compile-keymap --layout us --model pc105 >"$here/us.xkb"
}

# Logical points at 1/256 px: the center, the left quarter and the right quarter.
at_center="move=$((lay_w * 256 / 2)),$((lay_h * 256 / 2)),$((lay_w * 256)),$((lay_h * 256))"
at_left="move=$((lay_w * 256 / 4)),$((lay_h * 256 / 2)),$((lay_w * 256)),$((lay_h * 256))"
at_right="move=$((lay_w * 256 * 3 / 4)),$((lay_h * 256 / 2)),$((lay_w * 256)),$((lay_h * 256))"

# Keys (evdev): 2 digit 1, 26 @ on jp ([ on us), 28 Enter, 29 LeftCtrl, 41 Zenkaku_Hankaku
# on jp, 42 LeftShift, 45 x, 57 space.
ctrl_u=(down=29 mods=4,0,0,0 key=22 up=29 mods=0,0,0,0)

# typing NAME HOW: foot alone; lines typed through fcitx5 (inactive, then SKK, then inactive).
typing() {
  local name=$1 how=$2
  session_start "$name"
  fcitx_config
  local d=$sb/flags; mkdir -p "$d"
  local result=$out/$name.typed.txt
  fcitx_start "$name" "$how"
  connections "$name-fcitx5-start" "$fcitx_pid"
  inject "$out/$name.inject.log" vp vk="$here/jp.xkb" touch="$d/devices" wait="$d/foot" \
    sleep=1000 "$at_center" sleep=500 \
    type=Hello key=28 sleep=200 \
    type=xyz "${ctrl_u[@]}" type=abc key=28 sleep=200 \
    down=45 sleep=1000 up=45 sleep=300 key=28 sleep=300 \
    key=41 sleep=500 \
    type=Nihongo sleep=300 key=57 sleep=500 key=28 sleep=500 \
    down=30 sleep=1000 up=30 sleep=300 key=28 sleep=300 \
    type=Kanji sleep=300 key=57 sleep=300 key=57 sleep=300 key=57 sleep=300 key=57 sleep=300 \
    key=57 sleep=800 touch="$d/popup" sleep=200 key=2 sleep=500 key=28 sleep=300 \
    key=41 sleep=500 type=end key=28 sleep=800 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  foot_start "$name" "$result" "$d/foot"
  wait_file "$d/popup" && connections "$name-fcitx5-active" "$fcitx_pid"
  wait_file "$d/finish"; sleep 0.5
  echo "typed ($name):"; cat "$result" 2>/dev/null || echo '<nothing>'
  session_stop "$name"
}

smoke() { typing smoke display; }
socket() { typing socket socket; }
socket-display() { typing socket-display socket+display; }

# held: a receiver window without text-input (left) and foot (right); keys held across the
# start and the end of the grab (focus moves), then across the IM's death (SIGKILL).
#   A: Shift held into foot, released there; A2: x held into foot, released there;
#   B: Shift held out of foot, released outside;
#   C: x held (fcitx5 repeats it) while focus leaves foot; D: x held while fcitx5 dies.
held() {
  local name=held
  session_start "$name"
  fcitx_config
  local d=$sb/flags; mkdir -p "$d"
  local result=$out/$name.typed.txt
  fcitx_start "$name" display
  inject "$out/$name.inject.log" vp vk="$here/jp.xkb" touch="$d/devices" wait="$d/foot" \
    sleep=1000 "$at_left" sleep=200 click=272 sleep=500 \
    touch="$d/A" down=42 mods=1,0,0,0 sleep=300 "$at_right" sleep=500 up=42 mods=0,0,0,0 \
    sleep=300 type=a key=28 sleep=300 \
    "$at_left" sleep=500 touch="$d/A2" down=45 sleep=300 "$at_right" sleep=800 up=45 sleep=300 \
    type=e key=28 sleep=300 \
    touch="$d/B" down=42 mods=1,0,0,0 sleep=300 "$at_left" sleep=500 up=42 mods=0,0,0,0 \
    sleep=300 "$at_right" sleep=500 type=b key=28 sleep=300 \
    touch="$d/C" down=45 sleep=600 "$at_left" sleep=600 up=45 sleep=300 "$at_right" sleep=500 \
    type=c key=28 sleep=300 \
    touch="$d/D" down=45 sleep=600 touch="$d/kill" wait="$d/killed" sleep=600 up=45 sleep=300 \
    type=d key=28 sleep=500 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  window "$out/$name.window.log" "$d/window" "$d/finish" >/dev/null
  wait_file "$d/window"
  foot_start "$name" "$result" "$d/foot"
  wait_file "$d/A" && swaymsg_ -t get_tree >"$out/$name.tree.json"
  wait_file "$d/kill"
  connections "$name-fcitx5-before-kill" "$fcitx_pid"
  echo "killing fcitx5 $fcitx_pid at $(date -u +%H:%M:%S.%N)"
  kill -KILL "$fcitx_pid"
  touch "$d/killed"
  wait_file "$d/finish"; sleep 0.5
  echo "typed ($name):"; cat "$result" 2>/dev/null || echo '<nothing>'
  session_stop "$name"
}

# churn: fcitx5 switches to keyboard-us and back (fcitx5-remote on the sandbox's bus), the
# injector's keymap changes from jp to us, and sway's repeat rate changes, all under a grab.
churn() {
  local name=churn
  session_start "$name"
  fcitx_config
  cat >>"$sb/config/fcitx5/profile" <<'EOF'

[Groups/0/Items/2]
Name=keyboard-us
Layout=
EOF
  local d=$sb/flags; mkdir -p "$d"
  local result=$out/$name.typed.txt
  fcitx_start "$name" display
  inject "$out/$name.inject.log" vp vk="$here/jp.xkb" touch="$d/devices" wait="$d/foot" \
    sleep=1000 "$at_center" sleep=500 key=26 key=28 sleep=300 \
    touch="$d/us" wait="$d/us-done" sleep=300 key=26 key=28 sleep=300 \
    touch="$d/jp" wait="$d/jp-done" sleep=300 key=26 key=28 sleep=300 \
    keymap="$here/us.xkb" sleep=300 key=26 key=28 sleep=300 \
    touch="$d/rate" wait="$d/rate-done" sleep=300 down=45 sleep=1000 up=45 key=28 sleep=300 \
    keymap="$here/jp.xkb" sleep=300 key=26 key=28 sleep=500 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  foot_start "$name" "$result" "$d/foot"
  local im
  for im in us jp; do
    wait_file "$d/$im"
    echo "switch to keyboard-$im at $(date -u +%H:%M:%S.%N)"
    env -i "${senv[@]}" fcitx5-remote -s "keyboard-$im" || echo "fcitx5-remote failed"
    env -i "${senv[@]}" fcitx5-remote -n || true
    touch "$d/$im-done"
  done
  wait_file "$d/rate"
  echo "repeat rate 20 at $(date -u +%H:%M:%S.%N)"
  swaymsg_ input type:keyboard repeat_rate 20
  touch "$d/rate-done"
  wait_file "$d/finish"; sleep 0.5
  echo "typed ($name):"; cat "$result" 2>/dev/null || echo '<nothing>'
  session_stop "$name"
}

# xim: DISPLAY names a stand-in X socket in the sandbox that holds each connection for 3 s
# without answering, then closes it: does fcitx5 connect at startup, and does it block?
xim() {
  local name=xim
  session_start "$name"
  fcitx_config
  local d=$sb/flags; mkdir -p "$d" "$sb/x11"
  local result=$out/$name.typed.txt
  setsid python3 "$here/tools/fake-x.py" "$sb/x11/X0" 3 >"$out/$name.fakex.log" 2>&1 </dev/null &
  groups+=($!)
  wait_file "$sb/x11/X0"
  echo "fcitx5 start at $(date -u +%H:%M:%S.%N)"
  fcitx_start "$name" display DISPLAY="$sb/x11/X0"
  inject "$out/$name.inject.log" vp vk="$here/jp.xkb" touch="$d/devices" wait="$d/foot" \
    sleep=1000 "$at_center" sleep=500 key=41 sleep=300 type=Nihongo sleep=300 key=57 \
    sleep=500 key=28 sleep=500 touch="$d/finish" >/dev/null
  wait_file "$d/devices"
  foot_start "$name" "$result" "$d/foot"
  wait_file "$d/finish"; sleep 0.5
  echo "typed ($name):"; cat "$result" 2>/dev/null || echo '<nothing>'
  session_stop "$name"
}

keymaps
for s in "$@"; do "$s"; done
