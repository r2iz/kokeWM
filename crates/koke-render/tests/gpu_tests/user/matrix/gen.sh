#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Writes the matrix-heavy user shaders of koke-render's J-7205 measurement as kokeWM's checker
# would hand them on: glslc -O0 (never -O), then R2S (spirv-opt with the checker's passes, the
# kokewm-core app::shaders::tools R2S list), then spirv-val; every tool under scripts/capped.sh.
# Run from the repository root: crates/koke-render/tests/gpu_tests/user/matrix/gen.sh
set -euo pipefail
here=$(dirname "$0")
capped=(scripts/capped.sh --mem 4G --timeout 120 --)
r2s=(--target-env=vulkan1.3 "--convert-to-sampled-image=0:0 0:1" --merge-return
  --inline-entry-points-exhaustive --eliminate-dead-functions --private-to-local
  --scalar-replacement=0 --ssa-rewrite --ccp --loop-unroll --simplify-instructions
  --eliminate-dead-branches --merge-blocks --local-redundancy-elimination
  --simplify-instructions --eliminate-dead-code-aggressive --strip-debug --strip-nonsemantic
  --compact-ids)
for source in "$here"/*.frag; do
  raw="$source.o0.spv"
  "${capped[@]}" glslc -O0 --target-env=vulkan1.3 -fshader-stage=frag "$source" -o "$raw"
  "${capped[@]}" spirv-opt "${r2s[@]}" "$raw" -o "$source.spv"
  rm -f "$raw"
  "${capped[@]}" spirv-val --target-env vulkan1.3 "$source.spv"
done
