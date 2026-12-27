// SPDX-License-Identifier: GPL-3.0-or-later
// A user's window effect on a mesh for koke-render's GPU tests (ABI v1, m7-plan 4.7): the
// window at binding 0 times its tint and p0.y, kept left of p0.x of its width where its red is
// at least p0.z, clear elsewhere. Compiled by gen.sh (glslc -O0 only).
#version 450
layout(push_constant) uniform Mesh {
    vec4 koke_points_a[4];
    vec4 koke_ndc;
    vec4 koke_plane;
    vec4 koke_radii;
    vec4 koke_tint;
    vec2 koke_uv_origin;
    vec2 koke_uv_s;
    vec2 koke_uv_t;
    vec4 koke_points_b[4];
    uint koke_mesh_kind;
    float koke_mesh_t;
    float koke_margin;
    uint koke_cells;
    vec4 p0;
} pc;
layout(set = 0, binding = 0) uniform sampler2D window;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec2 across = (v_local - pc.koke_plane.xy) / (pc.koke_plane.zw - pc.koke_plane.xy);
    vec2 uv = pc.koke_uv_origin + pc.koke_uv_s * across.x + pc.koke_uv_t * across.y;
    vec4 texel = texture(window, uv);
    bool kept = across.x < pc.p0.x && texel.r >= pc.p0.z;
    o = kept ? texel * pc.koke_tint * pc.p0.y : vec4(0.0);
}
