#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Regenerates the `mod spirv` block at the end of crates/koke-gpu/tests/spike_gate.rs from the
# GLSL sources in this directory (glslc --target-env=vulkan1.3 -O). Prints the module on stdout.
set -euo pipefail
cd "$(dirname "$0")"
out_dir=${TMPDIR:?set TMPDIR to a directory under target/}/s1-spirv
mkdir -p "$out_dir"
echo "mod spirv {"
for src in quad.vert solid.frag texture.frag fullscreen.vert encode.frag heavy.comp; do
  glslc --target-env=vulkan1.3 -O -mfmt=num -o "$out_dir/$src.num" "$src"
  name=$(tr '.a-z' '_A-Z' <<<"$src")
  echo "    pub(crate) const $name: &[u32] = &["
  tr -d '\n' <"$out_dir/$src.num" | sed 's/,$//; s/,/, /g' | fold -w 88 -s | sed 's/ *$//; s/^/        /; $ s/$/,/'
  echo
  echo "    ];"
done
echo "}"
