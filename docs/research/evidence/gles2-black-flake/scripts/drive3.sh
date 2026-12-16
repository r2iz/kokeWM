#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Scratch driver 3: no injected delay, with the pixel peek; catch natural failures.
set -u
d=~/git/kokeWM/target/tmp-flake
M=nested_modifier_matrix_gles2
env KOKEWM_FLAKE_SWAY_DEBUG=1 "$d/run.sh" 60 $M "$d/v0-peek-matrix-swayd"
env KOKEWM_FLAKE_SWAY_DEBUG=1 KOKEWM_FLAKE_SWAY_RERENDER=1 "$d/run.sh" 40 $M "$d/v0-peek-matrix-swayd-rerender"
echo ALL-DONE > "$d/drive3.done"
