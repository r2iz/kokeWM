#!/usr/bin/env bash
# S2 spike harness (kokeWM M1a stage 0). Runs the nested spike inside a PRIVATE headless sway
# (own XDG_RUNTIME_DIR, WLR_BACKENDS=headless, env cleared) and compares grim screenshots with the
# spike's CPU-rasterized expected image. Never touches the user's desktop session.
#
# Matrix: WLR_RENDERER {gles2, vulkan} x host scale {1, 1.5} x modifier {linear, 4tiled, rc_ccs, rc_ccs_cc}.
# Per case: initial exact match, with the forced-pending reuse control on the last initial frame
# (a busy pass on a second VkDevice attached as a READ fence to the released buffer) ->
# fullscreen toggle x2 (state-only configures, bufferless acks) -> output resize (ack in the
# buffer commit) -> output scale change -> resize churn while the client is SIGSTOPped (stacked
# configures) -> workspace away/back (state-only configures) -> xdg close (exit 0) -> ack-order
# check of spike.log (check_acks.py).
# Environment: RENDERERS, SCALES, MODS narrow the matrix; OUT sets the output directory;
# INITIAL_ONLY=1 stops each case after the initial comparison; REPEAT=n runs every case n times;
# SPIKE_ARGS adds spike arguments (--skip-forced-wait is the negative control of the forced reuse).
set -u
root=~/git/kokeWM
here=$root/target/scratch-nested-spike
bin=$here/target/debug/nested-spike
out=${OUT:-$here/runs}
lock_dir=$root/target/locks
mkdir -p "$lock_dir" "$out"

# Machine-wide limits (m1a-plan "機械全体の GPU と e2e の上限"): the e2e lock, then one GPU slot.
exec 8>"$lock_dir/e2e.lock"
flock 8
got_slot=
for _ in $(seq 6000); do
  for s in 0 1; do
    exec 9>"$lock_dir/gpu-$s.lock"
    if flock -n 9; then got_slot=$s; break 2; fi
  done
  sleep 0.1
done
[[ -n "$got_slot" ]] || { echo "no GPU slot within 10 minutes"; exit 1; }
echo "# locks: e2e.lock + gpu-$got_slot.lock"

fails=0
log() { echo "$*"; }

wait_line() { # file regex timeout_s
  local i
  for i in $(seq $(( $3 * 20 ))); do grep -qE "$2" "$1" 2>/dev/null && return 0; sleep 0.05; done
  return 1
}
count() { grep -cE "$2" "$1" 2>/dev/null || true; }

compare() { # label expected.ppm grim.ppm
  local r
  r=$(python3 "$here/cmp.py" "$2" "$3")
  if [[ "$r" == exact* ]]; then log "   ok   $1: $r"; return; fi
  log "   FAIL $1: $r"; fails=$((fails+1))
  local keep; keep=$out/mismatch-$(basename "$(dirname "$3")")-$(basename "$3" .ppm); mkdir -p "$keep"
  cp "$2" "$3" "$(dirname "$3")/sway.log" "$(dirname "$3")/spike.log" "$keep/" 2>/dev/null
  sleep 1; "${e[@]}" grim -t ppm "$3.retry"
  log "        re-grim after 1 s: $(python3 "$here/cmp.py" "$2" "$3.retry")"
  cp "$3.retry" "$keep/" 2>/dev/null
}

run_case() { # renderer scale modifier [repetition-suffix]
  local renderer=$1 scale=$2 mod=$3
  # Short directory name: sway's IPC socket path must fit sun_path (108 bytes).
  local rt=$out/${renderer:0:1}${scale/./}-$mod${4:-}
  rm -rf "$rt"; mkdir -m 0700 -p "$rt"
  cat > "$rt/cfg" <<CFG
output HEADLESS-1 resolution 1920x1080 scale $scale
default_border none
gaps inner 0
swaybg_command -
swaynag_command -
xwayland disable
CFG
  env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
    WLR_RENDERER="$renderer" VK_LOADER_LAYERS_DISABLE='~implicit~' sway -d -c "$rt/cfg" >"$rt/sway.log" 2>&1 &
  local spid=$! sock= ipc= i
  for i in $(seq 100); do sock=$(ls "$rt" | grep -E '^wayland-[0-9]+$' | head -1); ipc=$(ls "$rt" | grep -E '^sway-ipc' | head -1); [[ -n "$sock" && -n "$ipc" ]] && break; sleep 0.1; done
  local e=(env -i HOME="$HOME" PATH=/usr/bin XDG_RUNTIME_DIR="$rt" WAYLAND_DISPLAY="$sock" SWAYSOCK="$rt/$ipc")
  for i in $(seq 50); do "${e[@]}" swaymsg -t get_outputs >/dev/null 2>&1 && break; sleep 0.1; done
  log "== renderer=$renderer scale=$scale modifier=$mod ($(grep -m1 -oE 'Creating GLES2 renderer|The vulkan renderer is only experimental' "$rt/sway.log" || echo 'renderer line not found'))"
  "${e[@]}" VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json \
    VK_LAYER_VALIDATE_SYNC=1 \
    "$bin" --modifier "$mod" --expected-dir "$rt" --validation --force-pending-reuse ${SPIKE_ARGS:-} >"$rt/spike.log" 2>&1 &
  local kpid=$!
  shot() { # n label
    "${e[@]}" grim -t ppm "$rt/grim-$1.ppm"
    compare "$2" "$rt/expected-$3.ppm" "$rt/grim-$1.ppm"
  }
  if ! wait_line "$rt/spike.log" '^STATIC n=1 ' 30; then log "   FAIL no initial STATIC"; fails=$((fails+1)); tail -20 "$rt/spike.log"; kill $kpid $spid; wait; return; fi
  log "   $(grep -m1 '^chosen' "$rt/spike.log"); $(grep -m1 '^STATIC n=1 ' "$rt/spike.log")"
  shot 1 "initial" 1
  "${e[@]}" grim -t png "$rt/grim-initial.png"
  # The forced reuse: EXPORT_SYNC_FILE(WRITE) was pending, and the reuse finished after the busy pass.
  local forced; forced=$(grep -B1 -m1 '^forced_pending_reuse ' "$rt/spike.log" | tr '\n' ' ')
  if [[ "$forced" == *"pending=true"* && "$forced" == *"reuse_after_busy=true"* ]]; then
    log "   ok   forced pending reuse: ${forced#*forced_pending_reuse }"
  else log "   FAIL forced pending reuse: ${forced:-no forced_pending_reuse line}"; fails=$((fails+1)); fi
  if [[ -n "${INITIAL_ONLY:-}" ]]; then
    kill $kpid $spid 2>/dev/null; wait $kpid $spid 2>/dev/null; rm -f "$rt"/*.ppm; return
  fi

  local b0; b0=$(count "$rt/spike.log" '^bufferless commit ack=')
  "${e[@]}" swaymsg -q fullscreen toggle
  wait_line "$rt/spike.log" "states=\[[^]]*\"fullscreen\"" 10
  sleep 0.5
  "${e[@]}" swaymsg -q fullscreen toggle
  sleep 0.5
  local b1; b1=$(count "$rt/spike.log" '^bufferless commit ack=')
  if (( b1 >= b0 + 2 )); then log "   ok   fullscreen toggle x2: bufferless acks $b0 -> $b1"; else log "   FAIL fullscreen toggle x2: bufferless acks $b0 -> $b1"; fails=$((fails+1)); fi
  shot 2 "after state-only configures" 1

  "${e[@]}" swaymsg -q output HEADLESS-1 resolution 1440x900
  if wait_line "$rt/spike.log" '^STATIC n=2 ' 30; then
    log "   $(grep -m1 '^STATIC n=2 ' "$rt/spike.log")"
    shot 3 "resize 1440x900" 2
  else log "   FAIL no STATIC after resize"; fails=$((fails+1)); fi

  local other; if [[ "$scale" == 1 ]]; then other=1.5; else other=1; fi
  "${e[@]}" swaymsg -q "output HEADLESS-1 resolution 1920x1080 scale $other"
  if wait_line "$rt/spike.log" '^STATIC n=3 ' 30; then
    log "   $(grep -m1 '^STATIC n=3 ' "$rt/spike.log")"
    shot 4 "scale $scale -> $other" 3
    "${e[@]}" grim -t png "$rt/grim-scale-$other.png"
  else log "   FAIL no STATIC after scale change"; fails=$((fails+1)); fi

  # Resize churn with the client stopped, so several configures are pending when it next commits:
  # only the newest matching serial may be acked (wlroots kills the client on an ack of an unknown
  # serial). The spacing exceeds sway's 200 ms transaction timeout so each change is configured.
  local c0 lstop; c0=$(count "$rt/spike.log" '^configure '); lstop=$(wc -l < "$rt/spike.log")
  kill -STOP $kpid
  for res in 1600x900 1280x1024 1680x1050; do "${e[@]}" swaymsg -q output HEADLESS-1 resolution $res; sleep 0.3; done
  "${e[@]}" swaymsg -q fullscreen toggle; sleep 0.3
  "${e[@]}" swaymsg -q output HEADLESS-1 resolution 1920x1080; sleep 0.3
  kill -CONT $kpid
  if wait_line "$rt/spike.log" '^STATIC n=4 ' 30; then
    log "   stopped resize churn: configures $c0->$(count "$rt/spike.log" '^configure '); $(grep -m1 '^STATIC n=4 ' "$rt/spike.log")"
    shot 6 "after stopped resize churn" 4
  else log "   FAIL no STATIC after stopped resize churn"; fails=$((fails+1)); fi
  local stacked; stacked=$(python3 "$here/check_acks.py" "$rt/spike.log" --stacked-after "$lstop" | grep -oE 'stacked_acks_after_line_[0-9]+=[0-9]+' | cut -d= -f2)
  if (( ${stacked:-0} >= 1 )); then log "   ok   acks taken with >= 2 configures pending during the stopped churn: $stacked"
  else log "   FAIL no ack with >= 2 configures pending during the stopped churn"; fails=$((fails+1)); fi
  b0=$(count "$rt/spike.log" '^bufferless commit ack=')
  "${e[@]}" swaymsg -q fullscreen toggle  # back to tiled: a state-only configure
  for i in $(seq 100); do (( $(count "$rt/spike.log" '^bufferless commit ack=') > b0 )) && break; sleep 0.05; done
  sleep 0.3

  local l0 n0; l0=$(count "$rt/spike.log" '^leave '); n0=$(count "$rt/spike.log" '^enter ')
  b0=$(count "$rt/spike.log" '^bufferless commit ack=')
  "${e[@]}" swaymsg -q workspace 2; sleep 0.5
  "${e[@]}" swaymsg -q workspace 1; sleep 0.8
  b1=$(count "$rt/spike.log" '^bufferless commit ack=')
  log "   workspace away/back: leave $l0->$(count "$rt/spike.log" '^leave ') enter $n0->$(count "$rt/spike.log" '^enter ') bufferless acks $b0->$b1"
  shot 5 "after workspace away/back" 4

  "${e[@]}" swaymsg -q kill
  local code=timeout
  for i in $(seq 100); do if ! kill -0 $kpid 2>/dev/null; then wait $kpid; code=$?; break; fi; sleep 0.1; done
  if [[ "$code" == 0 ]]; then log "   ok   xdg close -> exit 0"; else log "   FAIL xdg close -> exit $code"; fails=$((fails+1)); kill $kpid 2>/dev/null; fi
  log "   $(grep '^SUMMARY' "$rt/spike.log")"
  log "   $(grep '^validation' "$rt/spike.log")"
  local acks; acks=$(python3 "$here/check_acks.py" "$rt/spike.log") || fails=$((fails+1))
  log "$(sed 's/^/   /' <<<"$acks")"
  grep -q 'forced_pending_reuse=waited' "$rt/spike.log" || { log "   FAIL SUMMARY forced_pending_reuse is not 'waited'"; fails=$((fails+1)); }
  local stale; stale=$(count "$rt/spike.log" 'stale frame done')
  local hostfail; hostfail=$(count "$rt/sway.log" 'Failed to upload|[Ff]ailed to import|[Ff]ailed to create texture')
  log "   stale frame dones ignored: $stale; sway import-failure lines: $hostfail"
  (( hostfail == 0 )) || { fails=$((fails+1)); grep -E 'Failed to upload|[Ff]ailed to import|[Ff]ailed to create texture' "$rt/sway.log" | head -5; }
  grep -q '^validation messages counted: 0$' "$rt/spike.log" || fails=$((fails+1))
  kill $spid 2>/dev/null; wait $spid 2>/dev/null
  rm -f "$rt"/*.ppm
}

for renderer in ${RENDERERS:-gles2 vulkan}; do
  for scale in ${SCALES:-1 1.5}; do
    for mod in ${MODS:-linear 4tiled rc_ccs rc_ccs_cc}; do
      for r in $(seq "${REPEAT:-1}"); do
        run_case "$renderer" "$scale" "$mod" "$([[ ${REPEAT:-1} -gt 1 ]] && echo "-r$r")"
      done
    done
  done
done
echo "== failures: $fails"
exit $(( fails > 0 ))
