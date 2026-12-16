// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// The first two members of quad.vert's block: solid.frag's and texture.frag's block extends it.
layout(push_constant) uniform PC { vec4 dst; vec4 uv; } pc;
layout(location = 0) out vec2 v_uv;
void main() {
    vec2 corner = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));
    v_uv = mix(pc.uv.xy, pc.uv.zw, corner);
    gl_Position = vec4(mix(pc.dst.xy, pc.dst.zw, corner) * 2.0 - 1.0, 0.0, 1.0);
}
