// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// The input block of block_out.vert.
layout(location = 0) in Block { vec2 uv; } b;
layout(location = 0) out vec4 o;
void main() { o = vec4(b.uv, 0.0, 1.0); }
