// SPDX-License-Identifier: GPL-3.0-or-later
// A user's window effect on a plane for koke-render's GPU tests (ABI v1, m7-plan 4.7): the
// window at binding 0 times p[0], plus binding 1, plus p[1] times the effect's time; both are
// sampled as the SDK's koke_uv does, wherever the plane lies.
// Compiled by gen.sh (glslc -O0 only).
#version 450
layout(push_constant) uniform Plane {
    vec4 koke_corner[4];
    vec4 koke_drawn;
    vec4 koke_plane;
    vec4 koke_radii;
    vec4 koke_tint;
    vec2 koke_uv_origin;
    vec2 koke_uv_s;
    vec2 koke_uv_t;
    layout(offset = 160) vec4 koke_tpsx;
    vec4 koke_size;
    vec4 p[4];
} pc;
layout(set = 0, binding = 0) uniform sampler2D window;
layout(set = 0, binding = 1) uniform sampler2D second;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec2 t = (v_local - pc.koke_plane.xy) / (pc.koke_plane.zw - pc.koke_plane.xy);
    vec2 uv = pc.koke_uv_origin + pc.koke_uv_s * t.x + pc.koke_uv_t * t.y;
    o = texture(window, uv) * pc.p[0] + texture(second, uv) + pc.p[1] * pc.koke_tpsx.x;
}
