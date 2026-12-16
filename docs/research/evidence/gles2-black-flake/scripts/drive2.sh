#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Scratch driver 2: the matrix under delay, then attempts without delay.
set -u
d=~/git/kokeWM/target/tmp-flake
H=700000
G=nested_pattern_exact_gles2_s100_follow
M=nested_modifier_matrix_gles2
env KOKEWM_FLAKE_HEAVY_ITERS=$H "$d/run.sh" 5 $M "$d/va-matrix-gles2"
env KOKEWM_FLAKE_HEAVY_ITERS=$H KOKEWM_FLAKE_SWAY_DEBUG=1 "$d/run.sh" 10 $G "$d/va-gles2-swayd"
env KOKEWM_FLAKE_SWAY_DEBUG=1 "$d/run.sh" 20 $M "$d/v0-matrix-gles2-swayd"
"$d/run.sh" 20 $G "$d/v0-gles2"
echo ALL-DONE > "$d/drive2.done"
