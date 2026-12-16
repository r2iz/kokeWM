// SPDX-License-Identifier: GPL-3.0-or-later
// ABI v1 draft header for user effect fragment shaders (P0-2 spike).
#ifndef KOKE_EFFECT_GLSL
#define KOKE_EFFECT_GLSL
#ifdef KOKE_MESH
layout(push_constant) uniform KokePush {
    vec4 corner[4]; vec4 drawn; vec4 plane; vec4 radii; vec4 tint;
    vec2 uv_origin; vec2 uv_s; vec2 uv_t;
    vec4 points_b[4]; uint kind; float t; float margin; uint cells;
    vec4 p0;
} pc;
#else
layout(push_constant) uniform KokePush {
    vec4 corner[4]; vec4 drawn; vec4 plane; vec4 radii; vec4 tint;
    vec2 uv_origin; vec2 uv_s; vec2 uv_t;
    vec4 koke_tpsx; // time, progress, scale, reserved
    vec4 koke_size;
    vec4 p[4];
} pc;
#endif
layout(set = 0, binding = 0) uniform sampler2D koke_window;
layout(set = 0, binding = 1) uniform sampler2D koke_second;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

struct KokeIn { vec2 local; vec2 st; vec2 uv; };
vec4 koke_effect(KokeIn k);

vec3 koke_rounded_rect(vec2 p, vec4 r, vec4 radii) {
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
float koke_coverage(vec3 d) {
    vec2 g = d.yz;
    float s = length(vec2(dot(g, dFdx(v_local)), dot(g, dFdy(v_local))));
    return clamp(0.5 - d.x / max(s, 1e-9), 0.0, 1.0);
}
vec2 koke_within_sampled(vec2 uv) {
    vec2 a = pc.uv_origin;
    vec2 b = a + pc.uv_s;
    vec2 c = a + pc.uv_t;
    vec2 d = b + pc.uv_t;
    vec2 half_texel = 0.5 / vec2(textureSize(koke_window, 0));
    vec2 lo = min(min(a, b), min(c, d)) + half_texel;
    vec2 hi = max(max(max(a, b), max(c, d)) - half_texel, lo);
    return clamp(uv, lo, hi);
}
void main() {
    float cover = koke_coverage(koke_rounded_rect(v_local, pc.plane, pc.radii));
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    KokeIn k;
    k.local = v_local;
    k.st = st;
    k.uv = koke_within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t);
    o = koke_effect(k) * pc.tint * cover;
}
#endif
