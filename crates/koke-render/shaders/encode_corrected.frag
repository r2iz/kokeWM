// SPDX-License-Identifier: GPL-3.0-or-later
// encode.frag's SDR encode of an output that has a correction (ADR-048): the scene, or the
// cursor tile, sanitized and clamped as there, then through the output's 3D LUT, then
// dithered. The push constants are encode.frag's, of which this reads SDR's.
#version 450
#extension GL_GOOGLE_include_directive : require

layout(push_constant) uniform Encode {
    float opaque;  // 1 for X-format targets, 0 otherwise
    layout(offset = 12) uint max_code; // 0 disables dithering, otherwise the RGB maximum
    layout(offset = 64) ivec2 origin;  // the target's pixel that the image's texel (0, 0) shows
    uint warp;     // 0: none; 1: a zoom by a about center; 2: a lens of radius a, zoom b
    float a;
    vec2 center;
    float b;
} pc;

const uint ZOOM = 1u;

// The scene point that the target point p shows (post::Warp::source).
vec2 warped(vec2 p) {
    if (pc.warp == ZOOM) {
        if (!(pc.a > 1.0) || isinf(pc.a)) {
            return p;
        }
        return pc.center + (p - pc.center) / pc.a;
    }
    vec2 d = p - pc.center;
    float len = length(d);
    if (!(pc.a > 0.0) || !(pc.b > 1.0) || isinf(pc.b) || len >= pc.a) {
        return p;
    }
    float r = len / pc.a;
    float least = 1.0 / pc.b;
    return pc.center + d * (least + (1.0 - least) * r * r * (3.0 - 2.0 * r));
}

layout(set = 0, binding = 0) uniform sampler2D image;

#include "blue_noise.glsl"
#include "correction.glsl"

layout(location = 0) out vec4 o;

vec3 quantize_output(vec3 rgb) {
    if (pc.max_code == 0u) {
        return rgb;
    }
    uvec2 pixel = uvec2(gl_FragCoord.xy) & 15u;
    uint word = blue_noise[pixel.y * 4u + pixel.x / 4u];
    uint rank = (word >> ((pixel.x % 4u) * 8u)) & 255u;
    float threshold = (float(rank) + 0.5) / 256.0;
    float limit = float(pc.max_code);
    return clamp(floor(rgb * limit + threshold), 0.0, limit) / limit;
}

void main() {
    vec4 c;
    if (pc.warp == 0u) {
        ivec2 t = ivec2(gl_FragCoord.xy) - pc.origin;
        bool inside = all(greaterThanEqual(t, ivec2(0))) && all(lessThan(t, textureSize(image, 0)));
        c = inside ? texelFetch(image, t, 0) : vec4(0.0);
    } else {
        c = textureLod(image, warped(gl_FragCoord.xy) / vec2(textureSize(image, 0)), 0.0);
    }
    c = mix(c, vec4(0.0), isnan(c));
    c = clamp(c, 0.0, 1.0);
    o = vec4(quantize_output(corrected(c.rgb)), mix(c.a, 1.0, pc.opaque));
}
