#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Scratch driver 4: no injected delay; loosened CPU timing (one or two CPUs for the whole
# e2e process tree), then a long plain loop to catch a natural black failure with peeks.
set -u
d=~/git/kokeWM/target/tmp-flake
M=nested_modifier_matrix_gles2
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_PREFIX="taskset -c 3" "$d/run.sh" 20 $M "$d/v0-cpu1-matrix-swayd"
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_PREFIX="taskset -c 3,4" "$d/run.sh" 20 $M "$d/v0-cpu2-matrix-swayd"
env KOKEWM_FLAKE_SWAY_DEBUG=1 "$d/run.sh" 150 $M "$d/v0-long-matrix-swayd"
echo ALL-DONE > "$d/drive4.done"
