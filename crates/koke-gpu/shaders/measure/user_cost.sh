#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Writes the fragment shaders of G0's measurement (m7-plan 6 章 G0; koke-render's
# tests/gpu_tests/user_shader_cost.rs): straight-line SPIR-V like a user shader after the
# checker's R2S, of N module instructions in all (N ∈ {256, 1024, 4096}) with S texture
# samples (S ∈ {1, 4, 16}), as alu<N>_s<S>.frag.spv. The ALU is P0-3's alu mix on vec4,
# `v = fma(v, k, sin(v + c))`, one SPIR-V instruction at a time; the first sample feeds the
# chain and the others, at constant offsets, are added into it at even steps. The interface
# is quad.vert's: v_uv at location 0, its push block (k is `color`), binding 0 sampled.
# Assembled with spirv-as (no GLSL compiler: its -O unrolls without bound) and validated
# with spirv-val in a scratch directory inside OUT_DIR; only validated modules reach it.
# Usage: shaders/measure/user_cost.sh [OUT_DIR]
set -euo pipefail
out="${1:-$(dirname "$0")/../spv/measure}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
tmp="$(mktemp -d "$out/.user_cost.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

# The module of N instructions and S samples, as SPIR-V assembly.
module() {
  local n=$1 s=$2 j
  local head=() body=()
  head+=("OpCapability Shader"
    "%glsl = OpExtInstImport \"GLSL.std.450\""
    "OpMemoryModel Logical GLSL450"
    "OpEntryPoint Fragment %main \"main\" %v_uv %o %pc %tex"
    "OpExecutionMode %main OriginUpperLeft"
    "OpDecorate %v_uv Location 0"
    "OpDecorate %o Location 0"
    "OpDecorate %tex DescriptorSet 0"
    "OpDecorate %tex Binding 0"
    "OpDecorate %PC Block"
    "OpMemberDecorate %PC 0 Offset 0"
    "OpMemberDecorate %PC 1 Offset 16"
    "OpMemberDecorate %PC 2 Offset 32"
    "%void = OpTypeVoid"
    "%fn = OpTypeFunction %void"
    "%float = OpTypeFloat 32"
    "%v2 = OpTypeVector %float 2"
    "%v4 = OpTypeVector %float 4"
    "%int = OpTypeInt 32 1"
    "%PC = OpTypeStruct %v4 %v4 %v4"
    "%p_pc = OpTypePointer PushConstant %PC"
    "%pc = OpVariable %p_pc PushConstant"
    "%p_pc_v4 = OpTypePointer PushConstant %v4"
    "%int_2 = OpConstant %int 2"
    "%img = OpTypeImage %float 2D 0 0 0 1 Unknown"
    "%simg = OpTypeSampledImage %img"
    "%p_tex = OpTypePointer UniformConstant %simg"
    "%tex = OpVariable %p_tex UniformConstant"
    "%p_in_v2 = OpTypePointer Input %v2"
    "%v_uv = OpVariable %p_in_v2 Input"
    "%p_out_v4 = OpTypePointer Output %v4"
    "%o = OpVariable %p_out_v4 Output")
  # P0-3's per-step constant, 8 of them in turn.
  for ((j = 0; j < 8; j++)); do
    head+=("%cf$j = OpConstant %float 0.00$((j + 1))"
      "%c$j = OpConstantComposite %v4 %cf$j %cf$j %cf$j %cf$j")
  done
  # The offsets of the samples after the first: a few texels of a 3840x2160 layer.
  for ((j = 1; j < s; j++)); do
    head+=("%ox$j = OpConstant %float $j.25e-4"
      "%oy$j = OpConstant %float $j.5e-4"
      "%off$j = OpConstantComposite %v2 %ox$j %oy$j")
  done
  head+=("%main = OpFunction %void None %fn"
    "%entry = OpLabel"
    "%uv = OpLoad %v2 %v_uv"
    "%kp = OpAccessChain %p_pc_v4 %pc %int_2"
    "%k = OpLoad %v4 %kp"
    "%t = OpLoad %simg %tex"
    "%s0 = OpImageSampleImplicitLod %v4 %t %uv")
  # The store, the return and the function's end close the body; each sample after the first
  # takes 3 instructions in it (offset, sample, add).
  local alu=$((n - ${#head[@]} - 3 - 3 * (s - 1)))
  ((alu >= 3)) || { echo "user_cost: N $n leaves no ALU for S $s" >&2; return 1; }
  local cur=s0 base=s0 next_sample=1 i=0 step k
  # The ALU instruction after which each later sample is added: evenly spread.
  while ((i < alu)); do
    if ((next_sample < s && i >= next_sample * alu / s)); then
      body+=("%u$next_sample = OpFAdd %v2 %uv %off$next_sample"
        "%s$next_sample = OpImageSampleImplicitLod %v4 %t %u$next_sample"
        "%m$next_sample = OpFAdd %v4 %$cur %s$next_sample")
      cur=m$next_sample
      next_sample=$((next_sample + 1))
    fi
    step=$((i % 3))
    k=$((i / 3 % 8))
    case $step in
      0) body+=("%a$i = OpFAdd %v4 %$cur %c$k"); base=$cur; cur=a$i ;;
      1) body+=("%b$i = OpExtInst %v4 %glsl Sin %$cur"); cur=b$i ;;
      2) body+=("%f$i = OpExtInst %v4 %glsl Fma %$base %k %$cur"); cur=f$i ;;
    esac
    i=$((i + 1))
  done
  while ((next_sample < s)); do
    body+=("%u$next_sample = OpFAdd %v2 %uv %off$next_sample"
      "%s$next_sample = OpImageSampleImplicitLod %v4 %t %u$next_sample"
      "%m$next_sample = OpFAdd %v4 %$cur %s$next_sample")
    cur=m$next_sample
    next_sample=$((next_sample + 1))
  done
  printf '%s\n' "${head[@]}" "${body[@]}" "OpStore %o %$cur" "OpReturn" "OpFunctionEnd"
}

for n in 256 1024 4096; do
  for s in 1 4 16; do
    name="alu${n}_s${s}.frag"
    module "$n" "$s" >"$tmp/$name.spvasm"
    spirv-as --target-env vulkan1.3 -o "$tmp/$name.spv" "$tmp/$name.spvasm"
    spirv-val --target-env vulkan1.3 "$tmp/$name.spv"
    count=$(spirv-dis --raw-id "$tmp/$name.spv" | grep -cv '^;')
    ((count == n)) || { echo "user_cost: $name has $count instructions, not $n" >&2; exit 1; }
  done
done
for spv in "$tmp"/*.spv; do
  mv -f "$spv" "$out/${spv#"$tmp/"}"
done
