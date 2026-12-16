// SPDX-License-Identifier: GPL-3.0-or-later
// A window effect on a plane that reads the whole 256-byte push block of ABI v1 (m7-plan
// 4.7): the 152-byte head of plane.frag, 8 bytes of alignment, koke_tpsx, koke_size, p[4].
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
void main() {
    vec2 uv = v_local / pc.koke_size.zw;
    o = texture(tex, uv) * pc.p[0] + pc.p[3] * sin(pc.koke_tpsx.x);
}
