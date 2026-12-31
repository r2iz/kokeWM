// SPDX-License-Identifier: GPL-3.0-or-later
// A premultiplied blend-space texture times a tint, blended over an encoded target: each
// texel's straight color is encoded as koke-color's `EncodePlan::apply` encodes it (what
// koke-render's plan does on the CPU to the one color of a scanout shape), then multiplied
// by its alpha again. On an SDR target, whose code values are the blend space's, a texel
// brighter than its alpha (a light) adds to the target as it does in the scene; on another
// one a light alone (alpha 0) has no code values and draws nothing. No dithering, as the
// shapes.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "sanitize.glsl"
#include "pq.glsl"
#include "tonemap.glsl"

layout(push_constant) uniform Quad {
    vec4 dst;
    vec4 color;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    // From byte 64: encode.frag's block up to its matrix.
    layout(offset = 64) float opaque;
    uint pq;
    float scale;
    uint max_code;
    vec4 rows[3];
} pc;

const uint SDR = 0u;
const uint TONE_MAPPED = 2u;

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

vec3 encoded(vec3 rgb) {
    if (pc.pq == TONE_MAPPED) {
        uint flags = floatBitsToUint(pc.rows[0].z);
        return clamp(adapt_premultiplied(vec4(rgb, 1.0), pc.rows[0].xy, flags).rgb, 0.0, 1.0);
    }
    vec3 linear = sign(rgb) * pow(abs(rgb), vec3(2.2));
    vec3 light = vec3(dot(pc.rows[0].xyz, linear), dot(pc.rows[1].xyz, linear),
                      dot(pc.rows[2].xyz, linear));
    return pq_encode(light * pc.scale);
}

void main() {
    vec4 c = sanitized(texture(tex, v_uv)) * pc.color;
    if (pc.pq == SDR) {
        o = clamp(c, 0.0, 1.0);
        return;
    }
    if (!(c.a > 0.0)) {
        o = vec4(0.0);
        return;
    }
    o = vec4(encoded(c.rgb / c.a) * c.a, c.a);
}
