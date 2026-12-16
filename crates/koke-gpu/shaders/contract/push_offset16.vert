// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// One vec4 at offset 16, where quad.vert's block has its second member.
layout(push_constant) uniform PC { layout(offset = 16) vec4 dst; } pc;
void main() {
    vec2 corner = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));
    gl_Position = vec4(mix(pc.dst.xy, pc.dst.zw, corner) * 2.0 - 1.0, 0.0, 1.0);
}
