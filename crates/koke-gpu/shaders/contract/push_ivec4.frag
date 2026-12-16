// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// quad.vert's block with an ivec4 where it has a vec4.
layout(push_constant) uniform PC { ivec4 dst; vec4 uv; vec4 color; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.color + vec4(pc.dst); }
