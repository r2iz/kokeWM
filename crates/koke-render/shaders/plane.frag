// SPDX-License-Identifier: GPL-3.0-or-later
// A premultiplied texture stretched over a plane with rounded corners, times a tint, and
// covered at its edges by the screen-space distance to the edge (koke-render's
// `reference::shapes`; `plan::PlanePush`), its NaN and ±Inf read as 0 (sanitize.glsl).
// mesh.vert's block extends this one, and draws a plane on a bent surface with this stage.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "sanitize.glsl"

layout(push_constant) uniform Plane {
    vec4 corner[4];
    vec4 drawn;
    vec4 plane;     // the texture's rectangle in plane units: left, top, right, bottom
    vec4 radii;     // its corner radii: top-left, top-right, bottom-right, bottom-left
    vec4 tint;      // multiplies the premultiplied texture
    vec2 uv_origin; // normalized texture coordinates at the plane's top-left corner
    vec2 uv_s;      // their change across the plane's width
    vec2 uv_t;      // their change down its height
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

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

// The coverage of the pixel at distance d (with its gradient g) to an edge of the plane.
float coverage(vec3 d) {
    vec2 g = d.yz;
    float s = length(vec2(dot(g, dFdx(v_local)), dot(g, dFdy(v_local))));
    return clamp(0.5 - d.x / max(s, 1e-9), 0.0, 1.0);
}

// uv kept half a texel inside the sampled rectangle (the corners of its parallelogram): a
// plane that samples a part of a larger image (a layer in its pool image) takes nothing from
// beyond the part; on a whole texture this is the sampler's clamp to the edge.
vec2 within_sampled(vec2 uv) {
    vec2 a = pc.uv_origin;
    vec2 b = a + pc.uv_s;
    vec2 c = a + pc.uv_t;
    vec2 d = b + pc.uv_t;
    vec2 half_texel = 0.5 / vec2(textureSize(tex, 0));
    vec2 lo = min(min(a, b), min(c, d)) + half_texel;
    vec2 hi = max(max(max(a, b), max(c, d)) - half_texel, lo);
    return clamp(uv, lo, hi);
}

void main() {
    float cover = coverage(rounded_rect(v_local, pc.plane, pc.radii));
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    vec2 uv = within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t);
    o = sanitized(texture(tex, uv)) * pc.tint * cover;
}
