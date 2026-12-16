#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Compiles koke-gpu's test shaders (glsl/, contract/) into SPIR-V and validates every module
# with spirv-val, which `testing::committed_shader` relies on. OUT_DIR defaults to spv/, the
# committed SPIR-V; the test `committed_spirv_matches_sources` compiles into a scratch
# directory and compares the bytes (glslc's output is deterministic). Every module is made
# and validated in a scratch directory inside OUT_DIR first: only modules spirv-val passed
# reach OUT_DIR, and a failed run leaves it as it was.
# Usage: shaders/compile.sh [OUT_DIR]
set -euo pipefail
out="${1:-$(dirname "$0")/spv}"
mkdir -p "$out/contract"
out="$(cd "$out" && pwd)"
cd "$(dirname "$0")"
tmp="$(mktemp -d "$out/.compile.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/contract"
compile=(glslc --target-env=vulkan1.3 -O)
for src in glsl/*; do
  "${compile[@]}" -o "$tmp/$(basename "$src").spv" "$src"
done
for src in contract/*.vert contract/*.frag; do
  "${compile[@]}" -o "$tmp/contract/$(basename "$src").spv" "$src"
done
# An entry point that is not named main (GLSL cannot rename it).
spirv-dis --raw-id "$tmp/solid.frag.spv" | sed 's/"main"/"entry"/' |
  spirv-as --target-env vulkan1.3 -o "$tmp/contract/entry_not_main.frag.spv" -
for spv in "$tmp"/*.spv "$tmp"/contract/*.spv; do
  spirv-val --target-env vulkan1.3 "$spv"
done
for spv in "$tmp"/*.spv "$tmp"/contract/*.spv; do
  mv -f "$spv" "$out/${spv#"$tmp/"}"
done
