#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run the ordinary GPU gate on one NVIDIA render node, never on an implicit Intel default.
set -euo pipefail
cd "$(dirname "$0")/.."
nodes=()
for dev in /sys/class/drm/renderD*; do
  [[ $(readlink -f "$dev/device/driver") == /sys/bus/pci/drivers/nvidia ]] || continue
  node=/dev/dri/${dev##*/}
  [[ -c $node ]] || continue
  if [[ -z ${KOKE_GPU_NODE:-} || $node -ef ${KOKE_GPU_NODE} || ${node##*/} == "${KOKE_GPU_NODE}" ]]; then
    nodes+=("$node")
  fi
done
if ((${#nodes[@]} != 1)); then
  echo 'Select one NVIDIA render node with KOKE_GPU_NODE=/dev/dri/renderD…' >&2
  exit 2
fi
export KOKE_GPU_NODE=${nodes[0]}
export XCURSOR_SIZE=24
export XCURSOR_THEME=Adwaita
echo "Testing $KOKE_GPU_NODE at $(git rev-parse --short HEAD)"
cat /sys/module/nvidia/version
if ! cargo nextest --version >/dev/null 2>&1; then
  echo 'cargo-nextest is required on PATH' >&2
  exit 2
fi
# The historical S1 spike hardcodes Intel DG2 fast clears and INTEL_DEBUG.
if (($# == 0)); then
  set -- -E "not binary(=spike_gate)" --no-fail-fast
elif [[ $1 == --smoke ]]; then
  shift
  filter='test(yuv::) | test(yuv_planes_sample) | test(yuv_imports_have)
    | test(nvidia_primary) | test(a_fullscreen_window_enters_vrr)
    | test(toggles_switch_the_color) | test(hdmi_forum_vrr) | test(a_ghost_after_a_dmabuf_commit)
    | test(yuv_client_buffers_are_offered) | test(dual_gpu)
    | test(explicit_sync) | test(dmabuf_client_all_modifiers)
    | test(ten_losses_with_color_windows) | test(a_loss_at_each_failure_stage_with_color_windows)
    | test(staged_upload_is_recorded) | test(::scanout::)
    | test(hdr_window::) | test(a_corner_that_rounds) | test(the_pattern_after_a_switch_to_hdr)
    | test(a_client_dmabuf_of_10_bit_rgb) | test(combinations::color::)'
  set -- -j 2 -E "$filter" "$@"
fi
exec scripts/check-gpu.sh -p koke-gpu -p koke-render -p kokewm-core "$@"
