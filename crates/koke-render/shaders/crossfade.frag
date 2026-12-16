// SPDX-License-Identifier: GPL-3.0-or-later
// Two premultiplied textures blended into one plane, old * (1 - t) + new * t, then as
// plane.frag (koke-render's `plan::CrossfadePush`; ADR-027 decision 3): at t = 1 nothing of
// the old texture is left, even where the new one is translucent. Each texture is sampled
// half a texel inside its sampled rectangle, as plane.frag's: both are parts of pool images
// (a snapshot, a layer). Each sample's NaN and ±Inf read as 0 before the mix (sanitize.glsl).
#version 450
#extension GL_GOOGLE_include_directive : require

#include "sanitize.glsl"

layout(push_constant) uniform Plane {
    vec4 corner[4];
    vec4 drawn;
    vec4 plane;
    vec4 radii;
    vec4 tint;
    vec2 uv_origin;  // the old texture's coordinates, as plane.frag's
    vec2 uv_s;
    vec2 uv_t;
    vec2 uv2_origin; // the new texture's
    vec2 uv2_s;
    vec2 uv2_t;
    float t;         // in [0, 1]
} pc;

layout(set = 0, binding = 0) uniform sampler2D old_tex;
layout(set = 0, binding = 1) uniform sampler2D new_tex;

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

vec3 rounded_rect(vec2 p, vec4 r, vec4 radii) {
    vec2 half_size = (r.zw - r.xy) * 0.5;
    vec2 q = p - (r.xy + half_size);
    float rad = q.x < 0.0 ? (q.y < 0.0 ? radii.x : radii.w) : (q.y < 0.0 ? radii.y : radii.z);
    vec2 s = vec2(q.x < 0.0 ? -1.0 : 1.0, q.y < 0.0 ? -1.0 : 1.0);
    vec2 k = abs(q) - half_size + rad;
    if (k.x > 0.0 && k.y > 0.0) {
        float len = length(k);
        return vec3(len - rad, k / len * s);
    }
    return k.x > k.y ? vec3(k.x - rad, s.x, 0.0) : vec3(k.y - rad, 0.0, s.y);
}

float coverage(vec3 d) {
    vec2 g = d.yz;
    float s = length(vec2(dot(g, dFdx(v_local)), dot(g, dFdy(v_local))));
    return clamp(0.5 - d.x / max(s, 1e-9), 0.0, 1.0);
}

// uv kept half a texel of a texture of `size` inside the parallelogram `origin`, `s`, `t`
// spans (plane.frag's `within_sampled`).
vec2 within_sampled(vec2 uv, vec2 origin, vec2 s, vec2 t, ivec2 size) {
    vec2 a = origin;
    vec2 b = a + s;
    vec2 c = a + t;
    vec2 d = b + t;
    vec2 half_texel = 0.5 / vec2(size);
    vec2 lo = min(min(a, b), min(c, d)) + half_texel;
    vec2 hi = max(max(max(a, b), max(c, d)) - half_texel, lo);
    return clamp(uv, lo, hi);
}

void main() {
    float cover = coverage(rounded_rect(v_local, pc.plane, pc.radii));
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    vec2 old_uv = within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t, pc.uv_origin,
                                 pc.uv_s, pc.uv_t, textureSize(old_tex, 0));
    vec2 new_uv = within_sampled(pc.uv2_origin + st.x * pc.uv2_s + st.y * pc.uv2_t,
                                 pc.uv2_origin, pc.uv2_s, pc.uv2_t, textureSize(new_tex, 0));
    vec4 old_color = sanitized(texture(old_tex, old_uv));
    vec4 new_color = sanitized(texture(new_tex, new_uv));
    o = mix(old_color, new_color, pc.t) * pc.tint * cover;
}
