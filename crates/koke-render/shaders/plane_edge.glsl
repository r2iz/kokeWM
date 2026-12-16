// SPDX-License-Identifier: GPL-3.0-or-later
// The edge of a plane with rounded corners and its sampled rectangle, as plane.frag and
// crossfade.frag have them (koke-render's `reference::shapes`): the stages that decode or
// adapt a plane's texture include this; plane.frag and crossfade.frag keep their own copies,
// so that their committed SPIR-V stays as it is.
#ifndef KOKE_PLANE_EDGE_GLSL
#define KOKE_PLANE_EDGE_GLSL

// The signed distance of p to the rounded rectangle r (left, top, right, bottom) with radii
// (fitted to it), in .x, and its gradient in .yz.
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

// The coverage of the pixel at distance d (with its gradient d.yz) to an edge of the plane
// whose units the fragment is at (`local`).
float coverage(vec3 d, vec2 local) {
    vec2 g = d.yz;
    float s = length(vec2(dot(g, dFdx(local)), dot(g, dFdy(local))));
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

#endif
