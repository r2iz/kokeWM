// SPDX-License-Identifier: GPL-3.0-or-later
// plane.frag's shading of a mesh (mesh.vert), its texture adapted to the output
// (tonemap.glsl) before the tint and the coverage (koke-render's `plan::Push::MeshAdapt`;
// ADR-029 decision 23: the texture is a decoded layer or snapshot). The block is mesh.vert's
// and from byte 240 the adaptation's: 256 bytes.
#version 450
#extension GL_GOOGLE_include_directive : require

layout(push_constant) uniform Mesh {
    vec4 points_a[4];
    vec4 ndc;
    vec4 plane;
    vec4 radii;
    vec4 tint;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    vec4 points_b[4];
    uint kind;
    float t;
    float margin;
    uint cells;
    vec2 limit_knee;  // the adaptation: Lt and the knee k
    uint flags;       // its flags
    uint unused;
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;

#include "plane_edge.glsl"
#include "tonemap.glsl"

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

void main() {
    float cover = coverage(rounded_rect(v_local, pc.plane, pc.radii), v_local);
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    vec2 uv = within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t, pc.uv_origin,
                             pc.uv_s, pc.uv_t, textureSize(tex, 0));
    o = adapt_premultiplied(texture(tex, uv), pc.limit_knee, pc.flags) * pc.tint * cover;
}
