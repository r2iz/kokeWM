#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Scratch driver: the delay variants, one after another.
set -u
d=~/git/kokeWM/target/tmp-flake
H=700000
G=nested_pattern_exact_gles2_s100_follow
V=nested_pattern_exact_vulkan_s100_follow
env KOKEWM_FLAKE_HEAVY_ITERS=$H "$d/run.sh" 20 $G "$d/va-gles2"
env KOKEWM_FLAKE_HEAVY_ITERS=$H KOKEWM_FLAKE_CPU_WAIT=1 "$d/run.sh" 10 $G "$d/vb-gles2-cpuwait"
env KOKEWM_FLAKE_HEAVY_ITERS=$H "$d/run.sh" 20 $V "$d/vc-vulkan"
env KOKEWM_FLAKE_HEAVY_ITERS=$H KOKEWM_FLAKE_NO_IMPORT=1 "$d/run.sh" 5 $G "$d/vn-gles2-noimport"
env KOKEWM_FLAKE_HEAVY_ITERS=$H KOKEWM_FLAKE_NO_IMPORT=1 "$d/run.sh" 5 $V "$d/vn-vulkan-noimport"
echo ALL-DONE > "$d/drive1.done"
