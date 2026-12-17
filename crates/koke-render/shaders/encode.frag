// SPDX-License-Identifier: GPL-3.0-or-later
// Encodes an FP16 image 1:1 into the target with the output's encode plan (koke-color's
// `EncodePlan::apply`): the scene, or the cursor tile over the cursor's region, whose
// top-left texel shows the target's pixel `origin` (0 for the scene); a target pixel with no
// texel of the image (an offscreen encode past its layer) is transparent. The image holds the
// blend space (ADR-004): BT.709 signed gamma 2.2 with 1.0 = reference white, extended range.
// X-format targets get alpha 1; otherwise alpha is scrubbed of NaN and clamped to [0, 1].
// - SDR (M1a's encode, unchanged): the same encoding as an SDR target, so only NaN
//   scrubbing and clamping remain.
// - PQ: NaN and ±Inf to 0, signed gamma 2.2 decode, BT.709 to the output primaries, scaled by
//   reference white / 10000 cd/m², clamped to [0, 1], SMPTE ST 2084. No tone mapping.
// - The tone-mapped capture of an HDR output (ADR-029 decision 25): the whole scene adapted as
//   one opaque window (tonemap.glsl's adapt_premultiplied with the adaptation's block, which
//   takes the place of the first matrix row: the curve toward SDR white on BT.2020's maxRGB,
//   the gamut map into BT.709), then SDR's encode. Alpha as PQ's. The gamut-mapped capture
//   of a wide-gamut SDR window's layer (J-3043) is the same word with the clamp's block
//   (the clamp at SDR white instead of the curve).
// The push constants are koke-render's `plan::EncodePush` and the origin
// (`plan::Push::EncodeTile`), then a post-processed encode's warp (`plan::WarpPush`): the
// image is then sampled (with the binding's filter) where the warp maps the pixel's center,
// as koke-render's `post::Warp::source` does.
#version 450
#extension GL_GOOGLE_include_directive : require

layout(push_constant) uniform Encode {
    float opaque;  // 1 for X-format targets, 0 otherwise
    uint pq;       // the encode: SDR, PQ or TONE_MAPPED
    float scale;   // PQ: reference white / 10000 cd/m²
    uint max_code; // 0 disables dithering, otherwise the scanout RGB maximum
    vec4 rows[3];  // PQ: the rows of the matrix from linear BT.709 to the output primaries;
                   // TONE_MAPPED: the adaptation's block in the first (Lt, k, flags, 0)
    ivec2 origin;  // the target's pixel that the image's texel (0, 0) shows
    uint warp;     // 0: none; 1: a zoom by a about center; 2: a lens of radius a, zoom b
    float a;
    vec2 center;
    float b;
} pc;

// The words of `pq` (koke-render's `EncodePush::{SDR, PQ, TONE_MAPPED}`).
const uint SDR = 0u;
const uint PQ = 1u;
const uint TONE_MAPPED = 2u;

const uint ZOOM = 1u;
const uint FISHEYE = 2u;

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

#include "tonemap.glsl"
#include "blue_noise.glsl"

layout(location = 0) out vec4 o;

// SMPTE ST 2084's constants, exact in binary.
const float M1 = 2610.0 / 16384.0;
const float M2 = 2523.0 / 4096.0 * 128.0;
const float C1 = 3424.0 / 4096.0;
const float C2 = 2413.0 / 4096.0 * 32.0;
const float C3 = 2392.0 / 4096.0 * 32.0;

vec3 pq_encode(vec3 linear) {
    vec3 ym = pow(clamp(linear, 0.0, 1.0), vec3(M1));
    return pow((C1 + C2 * ym) / (1.0 + C3 * ym), vec3(M2));
}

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
        // A target pixel past the image (a window share's frame past its layer) is
        // transparent: no fetch outside the image.
        ivec2 t = ivec2(gl_FragCoord.xy) - pc.origin;
        bool inside = all(greaterThanEqual(t, ivec2(0))) && all(lessThan(t, textureSize(image, 0)));
        c = inside ? texelFetch(image, t, 0) : vec4(0.0);
    } else {
        c = textureLod(image, warped(gl_FragCoord.xy) / vec2(textureSize(image, 0)), 0.0);
    }
    if (pc.pq == SDR) {
        c = mix(c, vec4(0.0), isnan(c));
        c = clamp(c, 0.0, 1.0);
        o = vec4(quantize_output(c.rgb), mix(c.a, 1.0, pc.opaque));
        return;
    }
    if (pc.pq == TONE_MAPPED) {
        uint flags = floatBitsToUint(pc.rows[0].z);
        vec3 mapped = adapt_premultiplied(vec4(c.rgb, 1.0), pc.rows[0].xy, flags).rgb;
        float a = clamp(isnan(c.a) ? 0.0 : c.a, 0.0, 1.0);
        o = vec4(clamp(mapped, 0.0, 1.0), mix(a, 1.0, pc.opaque));
        return;
    }
    vec3 v = mix(c.rgb, vec3(0.0), isnan(c.rgb));
    v = mix(v, vec3(0.0), isinf(v));
    vec3 linear = sign(v) * pow(abs(v), vec3(2.2));
    vec3 out_linear = vec3(dot(pc.rows[0].xyz, linear), dot(pc.rows[1].xyz, linear),
                           dot(pc.rows[2].xyz, linear));
    float a = clamp(isnan(c.a) ? 0.0 : c.a, 0.0, 1.0);
    o = vec4(quantize_output(pq_encode(out_linear * pc.scale)), mix(a, 1.0, pc.opaque));
}
