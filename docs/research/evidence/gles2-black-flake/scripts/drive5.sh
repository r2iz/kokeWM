#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Scratch driver 5: a second Vulkan device submits a bounded heavy pass (~30 ms) before
# every kokeWM present, without anyone waiting for it.
set -u
d=~/git/kokeWM/target/tmp-flake
M=nested_modifier_matrix_gles2
MV=nested_modifier_matrix_vulkan
C=500000
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_CONTEND_ITERS=$C "$d/run.sh" 10 $M "$d/vx-matrix-gles2"
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_CONTEND_ITERS=$C KOKEWM_FLAKE_CPU_WAIT=1 "$d/run.sh" 10 $M "$d/vx-matrix-gles2-cpuwait"
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_CONTEND_ITERS=$C "$d/run.sh" 10 $MV "$d/vx-matrix-vulkan"
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_CONTEND_ITERS=$C KOKEWM_FLAKE_SWAY_RERENDER=1 "$d/run.sh" 10 $M "$d/vx-matrix-gles2-rerender"
echo ALL-DONE > "$d/drive5.done"
