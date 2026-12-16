#!/usr/bin/env bash
# Dry run of the Wayfire command's mode (--modifier all, endless animation) inside a PRIVATE
# headless sway: modifier cycling (buffer reallocation), a scale change mid-animation, exit-after.
set -u
root=~/git/kokeWM
here=$root/target/scratch-nested-spike
lock_dir=$root/target/locks; mkdir -p "$lock_dir"
exec 8>"$lock_dir/e2e.lock"; flock 8
got_slot=
for _ in $(seq 6000); do for s in 0 1; do exec 9>"$lock_dir/gpu-$s.lock"; flock -n 9 && { got_slot=$s; break 2; }; done; sleep 0.1; done
[[ -n $got_slot ]] || { echo "no GPU slot within 10 minutes"; exit 1; }
rt=$here/cyc; rm -rf "$rt"; mkdir -m 0700 -p "$rt"
printf 'output HEADLESS-1 resolution 1920x1080 scale 1.5\ndefault_border none\ngaps inner 0\nswaybg_command -\nswaynag_command -\nxwayland disable\n' > "$rt/cfg"
env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=${RENDERER:-gles2} sway -c "$rt/cfg" >"$rt/sway.log" 2>&1 &
spid=$!
for i in $(seq 100); do sock=$(ls "$rt" | grep -E '^wayland-[0-9]+$' | head -1); ipc=$(ls "$rt" | grep -E '^sway-ipc' | head -1); [[ -n "$sock" && -n "$ipc" ]] && break; sleep 0.1; done
e=(env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WAYLAND_DISPLAY="$sock" SWAYSOCK="$rt/$ipc")
for i in $(seq 50); do "${e[@]}" swaymsg -t get_outputs >/dev/null 2>&1 && break; sleep 0.1; done
start=$(date +%s.%N)
"${e[@]}" VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json VK_LAYER_VALIDATE_SYNC=1 \
  "$here/target/debug/nested-spike" --modifier all --cycle-secs 3 --anim-frames 0 --exit-after 14 --validation >"$rt/spike.log" 2>&1 &
kpid=$!
for t in 2 5 8 11; do
  sleep $(python3 -c "import time; print(max(0, $start + $t - time.time()))")
  "${e[@]}" grim -t png "$rt/t$t.png"
  [[ $t == 5 ]] && "${e[@]}" swaymsg -q output HEADLESS-1 scale 1
done
wait $kpid; code=$?
echo "exit code: $code"
grep -E '^(chosen|switch modifier|realloc|preferred_scale|STATIC|SUMMARY|validation)' "$rt/spike.log"
echo "commits: $(grep -c '^commit ' "$rt/spike.log") over ~14 s"
kill $spid; wait $spid 2>/dev/null
