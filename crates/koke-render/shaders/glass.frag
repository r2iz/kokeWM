// SPDX-License-Identifier: GPL-3.0-or-later
// A glass: the blur of the scene at this pixel, from the capture's image of the last level
// of its chain (koke-render's `ops::BlurFilter`, `plan::aero::GlassPush`,
// `reference::blur`): the image sampled bilinearly at `taps` points of a disc around the
// pixel's own place in it, the disc turned by a hash of the pixel and the seed, their mean
// plus a grain of another hash, saturated about its BT.709 luma (clamped to the colors' range
// past 1) and multiplied; within a rounded rectangle (and an optional clip) covered at its
// edges as an SDF fill's.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "plane_edge.glsl"

layout(push_constant) uniform Glass {
    vec4 corner[4];
    vec4 drawn;
    vec4 rect;     // the shape: left, top, right, bottom
    vec4 radii;    // its corner radii (fitted)
    vec4 clip;     // where it is drawn at all; none if left > right
    vec4 level;    // the image's left and top texel in its level, 1 / 2^level, the disc's radius in texels
    vec4 params;   // the grain, the saturation, 0, 0
    vec4 multiply; // premultiplied
    uvec4 ints;    // the taps, the seed, 0, 0
} pc;

layout(set = 0, binding = 0) uniform sampler2D src;

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

const float TURN = 6.283185307179586 / 4294967296.0;
const float GOLDEN = 2.399963229728653;
const uint GRAIN_SALT = 0x9e3779b9u;

// lowbias32 of the pixel and the seed (koke-render's `reference::blur::hash`).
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
    float alpha = coverage(rounded_rect(v_local, pc.rect, pc.radii), v_local);
    if (pc.clip.z >= pc.clip.x) {
        alpha *= coverage(rounded_rect(v_local, pc.clip, vec4(0.0)), v_local);
    }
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
    // Past 1 the mix leaves the colors' range: no channel below 0 nor above the brighter of
    // the alpha and the brightest channel.
    if (pc.params.y > 1.0) {
        c.rgb = clamp(c.rgb, 0.0, max(hi, 0.0));
    }
    o = c * pc.multiply * alpha;
}
