#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Writes the user shaders of koke-render's GPU tests: glslc -O0 only (R2S is kokeWM's), under
# scripts/capped.sh. Run from the repository root: crates/koke-render/tests/gpu_tests/user/gen.sh
set -euo pipefail
here=$(dirname "$0")
capped=(scripts/capped.sh --mem 4G --timeout 120 --)
for source in "$here"/*.frag; do
  "${capped[@]}" glslc -O0 --target-env=vulkan1.3 -fshader-stage=frag "$source" -o "$source.spv"
done
