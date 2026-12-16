// SPDX-License-Identifier: GPL-3.0-or-later
// A glass on a bent surface (mesh.vert): glass.frag's blur of the scene at this pixel, from
// the capture's image of the last level of its chain, times the coverage the mask (where the
// glass lies in the bent layer, sampled as mesh_adapt.frag samples the layer) gives through
// the surface, the multiply and the surface's tint (premultiplied together), and the
// coverage of the surface's edges with square corners (koke-render's `ops::DrawOp::MeshGlass`,
// `plan::MeshGlassPush`, `reference::frame`). The block is mesh.vert's, its radii holding
// where the capture's image lies in its level and its tint the multiply, and from byte 240
// the grain, the saturation, the taps and the seed: 256 bytes.
#version 450
#extension GL_GOOGLE_include_directive : require

layout(push_constant) uniform MeshGlass {
    vec4 points_a[4];
    vec4 ndc;
    vec4 plane;
    vec4 level;    // the image's left and top texel in its level, 1 / 2^level, the disc's radius in texels
    vec4 multiply; // premultiplied: the blur's multiply times the surface's tint
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    vec4 points_b[4];
    uint kind;
    float t;
    float margin;
    uint cells;
    vec2 params;   // the grain, the saturation
    uvec2 ints;    // the taps, the seed
} pc;

layout(set = 0, binding = 0) uniform sampler2D src;
layout(set = 0, binding = 1) uniform sampler2D mask;

#include "plane_edge.glsl"

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

const float TURN = 6.283185307179586 / 4294967296.0;
const float GOLDEN = 2.399963229728653;
const uint GRAIN_SALT = 0x9e3779b9u;

// lowbias32 of the pixel and the seed (glass.frag's, koke-render's `reference::blur::hash`).
uint hash(uint x, uint y, uint seed) {
    uint h = (x * 0x8da6b343u) ^ (y * 0xd8163841u) ^ (seed * 0xcb1ab31fu);
    h ^= h >> 16;
    h *= 0x7feb352du;
    h ^= h >> 15;
    h *= 0x846ca68bu;
    h ^= h >> 16;
    return h;
}

void main() {
    float cover = coverage(rounded_rect(v_local, pc.plane, vec4(0.0)), v_local);
    vec2 st = clamp((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy), 0.0, 1.0);
    vec2 uv = within_sampled(pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t, pc.uv_origin,
                             pc.uv_s, pc.uv_t, textureSize(mask, 0));
    float alpha = cover * texture(mask, uv).a;
    uvec2 px = uvec2(gl_FragCoord.xy);
    vec2 size = vec2(textureSize(src, 0));
    vec2 at = gl_FragCoord.xy * pc.level.z - pc.level.xy;
    uint taps = pc.ints.x;
    float turn = float(hash(px.x, px.y, pc.ints.y)) * TURN;
    vec4 sum = vec4(0.0);
    for (uint i = 0u; i < taps; i++) {
        float r = pc.level.w * sqrt((float(i) + 0.5) / float(taps));
        float a = turn + float(i) * GOLDEN;
        sum += texture(src, (at + r * vec2(cos(a), sin(a))) / size);
    }
    vec4 c = sum / float(taps);
    float grain = float(hash(px.x, px.y, pc.ints.y ^ GRAIN_SALT)) / 4294967296.0 - 0.5;
    c.rgb += 2.0 * grain * pc.params.x * c.a;
    float luma = dot(c.rgb, vec3(0.2126, 0.7152, 0.0722));
    float hi = max(max(max(c.r, c.g), c.b), c.a);
    c.rgb = luma + (c.rgb - luma) * pc.params.y;
    // Past 1 the mix leaves the colors' range (glass.frag's clamp).
    if (pc.params.y > 1.0) {
        c.rgb = clamp(c.rgb, 0.0, max(hi, 0.0));
    }
    o = c * pc.multiply * alpha;
}
