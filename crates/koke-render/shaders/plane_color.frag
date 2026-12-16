// SPDX-License-Identifier: GPL-3.0-or-later
// A color-managed texture stretched over a plane (koke-render's `plan::Push::PlaneColor`;
// ADR-029 decision 24): plane.frag's, its sample decoded into the blend space (decode.glsl)
// and adapted to the output (tonemap.glsl) before the tint and the coverage. The block is
// plane.frag's and from byte 160 the decode's (`plan::color::DecodePush`): 256 bytes. RGB
// only; plane.frag itself is mesh.vert's stage too and stays as it is.
#version 450
#extension GL_GOOGLE_include_directive : require

layout(push_constant) uniform Plane {
    vec4 corner[4];
    vec4 drawn;
    vec4 plane;
    vec4 radii;
    vec4 tint;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    vec4 rows[3];  // texture_color.frag's decode block
    ivec4 kinds;
    vec4 levels;
    vec4 chroma;
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;

#include "decode.glsl"
#include "plane_edge.glsl"

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

void main() {
    float cover = coverage(rounded_rect(v_local, pc.plane, pc.radii), v_local);
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    vec2 uv = within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t, pc.uv_origin,
                             pc.uv_s, pc.uv_t, textureSize(tex, 0));
    vec4 c = decode_and_adapt(texture(tex, uv), vec2(0.0), pc.rows, pc.kinds, pc.levels);
    o = c * pc.tint * cover;
}
