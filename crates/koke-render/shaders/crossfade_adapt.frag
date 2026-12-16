// SPDX-License-Identifier: GPL-3.0-or-later
// crossfade.frag's mix of two textures, adapted to the output once (tonemap.glsl) before the
// tint and the coverage (koke-render's `plan::Push::CrossfadeAdapt`; ADR-029 decision 23:
// old and new are decoded snapshots and layers, mixed, then adapted), each sample's NaN and
// ±Inf read as 0 before the mix as crossfade.frag's. The block is crossfade.frag's and from
// byte 192 the adaptation's: 208 bytes.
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
    vec2 uv2_origin;
    vec2 uv2_s;
    vec2 uv2_t;
    float t;
    layout(offset = 192) vec2 limit_knee;  // the adaptation: Lt and the knee k
    uint flags;                            // its flags
    uint unused;
} pc;

layout(set = 0, binding = 0) uniform sampler2D old_tex;
layout(set = 0, binding = 1) uniform sampler2D new_tex;

#include "plane_edge.glsl"
#include "tonemap.glsl"

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

void main() {
    float cover = coverage(rounded_rect(v_local, pc.plane, pc.radii), v_local);
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    vec2 old_uv = within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t, pc.uv_origin,
                                 pc.uv_s, pc.uv_t, textureSize(old_tex, 0));
    vec2 new_uv = within_sampled(pc.uv2_origin + st.x * pc.uv2_s + st.y * pc.uv2_t,
                                 pc.uv2_origin, pc.uv2_s, pc.uv2_t, textureSize(new_tex, 0));
    vec4 old_color = sanitized(texture(old_tex, old_uv));
    vec4 new_color = sanitized(texture(new_tex, new_uv));
    vec4 mixed = mix(old_color, new_color, pc.t);
    o = adapt_premultiplied(mixed, pc.limit_knee, pc.flags) * pc.tint * cover;
}
