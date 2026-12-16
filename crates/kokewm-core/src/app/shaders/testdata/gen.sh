#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Writes the checker's test SPIR-V from the sources here: glslc -O0 only (an optimizing
# glslc may take tens of GB on the unroll sample; R2S is kokeWM's) and spirv-as, each under
# scripts/capped.sh. Run from the repository root: crates/kokewm-core/src/app/shaders/testdata/gen.sh
set -euo pipefail
here=$(dirname "$0")
capped=(scripts/capped.sh --mem 4G --timeout 120 --)
for source in "$here"/*.frag; do
  "${capped[@]}" glslc -O0 --target-env=vulkan1.3 -fshader-stage=frag "$source" -o "$source.spv"
done
for source in "$here"/*.spvasm; do
  "${capped[@]}" spirv-as --target-env vulkan1.3 "$source" -o "${source%.spvasm}.spv"
done
# P0-2's samples G, H and A (docs/research/evidence/m7-p0/P0-2.md; m7-plan 7), as P0-2 made
# them: the GLSL by glslc -O0 (debug_info with -g), the HLSL by glslang's HLSL front end as
# written and with --hlsl-dx9-compatible (glslang does not optimize), the assembly by
# spirv-as and then the header word it cannot write (a3: version 1.7; a6: an id bound near
# the most SPIR-V allows).
p0=$here/p0_2
hostile=(scripts/capped.sh --mem 2G --timeout 60 --)
for source in "$p0"/*.frag; do
  debug=()
  [[ $source == */debug_info.frag ]] && debug=(-g)
  "${hostile[@]}" glslc -O0 "${debug[@]}" --target-env=vulkan1.3 -fshader-stage=frag "$source" -o "$source.spv"
done
for source in "$p0"/*.hlsl; do
  "${hostile[@]}" glslangValidator -V -D -e main -S frag --target-env vulkan1.3 \
    -o "$source.spv" "$source" >/dev/null
  "${hostile[@]}" glslangValidator -V -D -e main -S frag --target-env vulkan1.3 --hlsl-dx9-compatible \
    -o "${source%.hlsl}.dx9.hlsl.spv" "$source" >/dev/null
done
for source in "$p0"/*.spvasm; do
  out=${source%.spvasm}.spv
  "${capped[@]}" spirv-as --target-env vulkan1.3 "$source" -o "$out"
  case $(basename "$source") in
    a3_*) printf '\x00\x07\x01\x00' | dd of="$out" bs=1 seek=4 conv=notrunc status=none ;;
    a6_*) printf '\xf0\xff\x3f\x00' | dd of="$out" bs=1 seek=12 conv=notrunc status=none ;;
  esac
done
