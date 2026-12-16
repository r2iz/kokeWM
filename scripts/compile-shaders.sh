#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Compiles the GLSL shaders of koke-render to SPIR-V and validates it with spirv-val:
#   crates/koke-render/shaders/<name>.{vert,frag} -> <OUT_DIR>/<name>.{vert,frag}.spv
# The validation is what koke-render's one `unsafe` (ShaderCode::from_validated_words in
# plan.rs, ADR-014) relies on. Every module is compiled and validated in a scratch directory
# inside OUT_DIR first: only modules spirv-val passed reach OUT_DIR, and a failed run leaves
# it as it was.
# OUT_DIR defaults to crates/koke-render/shaders/spv, the committed SPIR-V. The test
# `shaders_match_sources` compiles into a scratch directory with this script and compares
# the bytes (glslc's output is deterministic).
# Usage: scripts/compile-shaders.sh [OUT_DIR]
set -euo pipefail
shaders="$(cd "$(dirname "$0")/../crates/koke-render/shaders" && pwd)"
out="${1:-$shaders/spv}"
command -v glslc >/dev/null || { echo "compile-shaders: glslc is not installed" >&2; exit 1; }
command -v spirv-val >/dev/null || { echo "compile-shaders: spirv-val is not installed" >&2; exit 1; }
mkdir -p "$out"
out="$(cd "$out" && pwd)"
cd "$shaders"
shopt -s nullglob
sources=(*.vert *.frag)
((${#sources[@]})) || { echo "compile-shaders: no shaders in $shaders" >&2; exit 1; }
tmp="$(mktemp -d "$out/.compile.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
for src in "${sources[@]}"; do
  glslc --target-env=vulkan1.3 -O -o "$tmp/$src.spv" "$src"
  spirv-val --target-env vulkan1.3 "$tmp/$src.spv"
done
for src in "${sources[@]}"; do
  mv -f "$tmp/$src.spv" "$out/$src.spv"
  echo "compile-shaders: $src -> $out/$src.spv"
done
