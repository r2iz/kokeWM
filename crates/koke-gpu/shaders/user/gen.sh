#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Writes the users' fragment shaders of G4's tests and measurements (m7-plan 4.7; koke-render's
# tests/gpu_tests/user_pipelines.rs, kokewm-core's pipeline helper tests): GLSL written here,
# compiled by glslc -O0 only (an optimizing glslc may unroll without bound; R2S is kokeWM's),
# normalized by spirv-opt with the checker's R2S passes (kokewm-core's app/shaders/tools.rs)
# and validated by spirv-val, each under scripts/capped.sh, in a scratch directory inside
# OUT_DIR; only validated modules reach it. Every one has ABI v1's plane interface (the head
# of plane.frag's push block, v_local at location 0, binding 0):
#   discard.frag.spv    a sample and a discard (OpDemoteToHelperInvocation)
#   alu1300.frag.spv    1,300 steps of P0-3's alu mix on vec4, about 3,900 instructions
#   mat215.frag.spv     215 chained mat4 inverses: within the weighted 4,096 (16 each, G1)
#   mat800.frag.spv     P0-3's mat800 class: past the weighted bound (measurements only)
#   mat990.frag.spv     P0-3's mat990 class: past the weighted bound (measurements only)
#   plane.vert.spv      koke-render's committed plane.vert, the vertex stage they are drawn
#                       with (validated again here), for koke-gpu's own measurements
# Run from the repository root: crates/koke-gpu/shaders/user/gen.sh [OUT_DIR]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out="${1:-$here/../spv/user}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
tmp="$(mktemp -d "$out/.gen.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
capped=(scripts/capped.sh --mem 4G --timeout 300 --)
r2s=(--target-env=vulkan1.3 "--convert-to-sampled-image=0:0 0:1" --merge-return
  --inline-entry-points-exhaustive --eliminate-dead-functions --private-to-local
  --scalar-replacement=0 --ssa-rewrite --ccp --loop-unroll --simplify-instructions
  --eliminate-dead-branches --merge-blocks --local-redundancy-elimination
  --simplify-instructions --eliminate-dead-code-aggressive --strip-debug --strip-nonsemantic
  --compact-ids)

head() {
  cat <<'GLSL'
#version 450
layout(push_constant) uniform Plane {
    vec4 corner[4];
    vec4 drawn;
    vec4 plane;
    vec4 radii;
    vec4 tint;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    layout(offset = 160) vec4 koke_tpsx;
    vec4 koke_size;
    vec4 p[4];
} pc;
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
GLSL
}

{
  head
  cat <<'GLSL'
void main() {
    vec4 c = texture(tex, v_local / pc.koke_size.zw);
    if (c.a < pc.p[0].x) discard;
    o = c;
}
GLSL
} >"$tmp/discard.frag"

{
  head
  echo 'void main() {'
  echo '    vec4 v = texture(tex, v_local / pc.koke_size.zw);'
  echo '    vec4 k = pc.p[1];'
  for ((i = 0; i < 1300; i++)); do
    echo "    v = fma(v, k, sin(v + vec4(0.00$((i % 8 + 1)))));"
  done
  echo '    o = v;'
  echo '}'
} >"$tmp/alu1300.frag"

for n in 215 800 990; do
  {
    head
    echo 'void main() {'
    echo '    mat4 m = mat4(pc.p[0], pc.p[1], pc.p[2], pc.p[3]);'
    for ((i = 0; i < n; i++)); do
      echo '    m = inverse(m);'
    done
    echo '    o = texture(tex, v_local / pc.koke_size.zw) + m[0] + m[1] + m[2] + m[3];'
    echo '}'
  } >"$tmp/mat$n.frag"
done

for src in "$tmp"/*.frag; do
  name=$(basename "$src")
  "${capped[@]}" glslc -O0 --target-env=vulkan1.3 -fshader-stage=frag "$src" -o "$tmp/$name.O0.spv"
  "${capped[@]}" spirv-opt "${r2s[@]}" "$tmp/$name.O0.spv" -o "$tmp/$name.spv"
  "${capped[@]}" spirv-val --target-env vulkan1.3 "$tmp/$name.spv"
done
cp crates/koke-render/shaders/spv/plane.vert.spv "$tmp/plane.vert.spv"
"${capped[@]}" spirv-val --target-env vulkan1.3 "$tmp/plane.vert.spv"
for src in "$tmp"/*.frag; do
  mv -f "$tmp/$(basename "$src").spv" "$out/"
done
mv -f "$tmp/plane.vert.spv" "$out/"
