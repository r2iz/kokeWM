#!/usr/bin/env bash
# Re-run the host composition oracle under headless sway for both wlroots renderers.
# Invisible: sway uses WLR_BACKENDS=headless with a private XDG_RUNTIME_DIR; the host env is cleared.
set -u
here=$(cd "$(dirname "$0")" && pwd)
oracle=~/git/kokeWM/target/scratch-hostglobals/target/debug/oracle
for renderer in gles2 vulkan; do
  for scale in 1 1.25 1.5 2 1.75; do
    rt=$here/rt-$renderer-$scale; rm -rf "$rt"; mkdir -m 0700 -p "$rt"
    cat > "$rt/cfg" <<CFG
output HEADLESS-1 resolution 1920x1080 scale $scale
default_border none
gaps inner 0
swaybg_command -
swaynag_command -
xwayland disable
CFG
    env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=$renderer VK_LOADER_LAYERS_DISABLE='~implicit~' sway -c "$rt/cfg" >"$rt/sway.log" 2>&1 &
    spid=$!
    for i in $(seq 50); do sock=$(ls "$rt" | grep -E '^wayland-[0-9]+$' | head -1); [[ -n "$sock" ]] && break; sleep 0.1; done
    sleep 0.3
    env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WAYLAND_DISPLAY="$sock" "$oracle" "$rt/buf.ppm" 2>"$rt/oracle.log" &
    opid=$!
    for i in $(seq 100); do grep -q '^final' "$rt/oracle.log" && break; sleep 0.05; done
    env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WAYLAND_DISPLAY="$sock" grim -t ppm "$rt/host.ppm" 2>>"$rt/oracle.log"
    wait $opid
    r=$(grep -m1 -o 'WLR_RENDERER\|Using .*renderer\|renderer' "$rt/sway.log" | head -1)
    echo "== renderer=$renderer scale=$scale $(grep '^final' "$rt/oracle.log") $(python3 ~/git/kokeWM/target/scratch-hostglobals/cmp.py "$rt/buf.ppm" "$rt/host.ppm" | tr '\n' ' ')"
    kill $spid; wait $spid 2>/dev/null
    rm -f "$rt/buf.ppm" "$rt/host.ppm" "$rt/shm.bin"
  done
done
