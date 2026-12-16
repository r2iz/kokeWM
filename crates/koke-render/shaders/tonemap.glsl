// SPDX-License-Identifier: GPL-3.0-or-later
// The adaptation of a window's colors to the output (koke-color's OutputAdapt::apply; ADR-029
// decisions 10, 11): on unpremultiplied linear BT.709 light (1.0 = the reference white), the
// tone curve or the clamp on BT.2020's linear maxRGB toward the limit Lt, then the gamut map
// into the target's primaries under Lt. Straight-line code, no loops (6.6). The flags are
// koke-render's `plan::color::flags`: the kind in the low two bits (0 none, 1 the clamp, 2 the
// curve), then the HDR target (BT.2020; BT.709 without) and the gamut map. Also the blend
// space's conversions (signed gamma 2.2, premultiplied), which every stage that adapts needs.
// Included by texture_color.frag, plane_color.frag, crossfade_adapt.frag, mesh_adapt.frag and
// encode.frag (the tone-mapped capture, ADR-029 decision 25: the same curve and gamut map).
#ifndef KOKE_TONEMAP_GLSL
#define KOKE_TONEMAP_GLSL

#include "sanitize.glsl"

const uint ADAPT_KIND = 3u;
const uint ADAPT_CLAMP_ONLY = 1u;
const uint ADAPT_CURVE = 2u;
const uint ADAPT_HDR_TARGET = 4u;
const uint ADAPT_GAMUT_MAP = 8u;

// The blend space's range: FP16's largest finite value either way (koke-color's BlendSpace).
const float BLEND_RANGE = 65504.0;

// Rows of linear BT.709 to linear BT.2020 and back, and each one's luminance row (Y of XYZ),
// from koke-color (plan::color's tests compare them).
const vec3 BT709_TO_BT2020[3] = vec3[3](
    vec3(0.6274039, 0.32928303, 0.043313067),
    vec3(0.06909729, 0.9195404, 0.011362315),
    vec3(0.01639144, 0.088013306, 0.89559525));
const vec3 BT2020_TO_BT709[3] = vec3[3](
    vec3(1.660491, -0.5876411, -0.07284986),
    vec3(-0.12455048, 1.1328999, -0.008349422),
    vec3(-0.018150764, -0.1005789, 1.1187297));
const vec3 BT709_LUMINANCE = vec3(0.212639, 0.71516865, 0.07219232);
const vec3 BT2020_LUMINANCE = vec3(0.2627002, 0.67799807, 0.059301715);

vec3 times(vec3 rows[3], vec3 v) {
    return vec3(dot(rows[0], v), dot(rows[1], v), dot(rows[2], v));
}

// koke-color's ToneCurve: the identity up to the knee k, then k + h·(m − k)/(h + m − k).
float tone_curve(float m, float limit, float knee) {
    if (m <= knee) {
        return m;
    }
    float h = limit - knee;
    return knee + h * (m - knee) / (h + m - knee);
}

// koke-color's TargetGamut::map_into: linear RGB of luminance row `luminance` into
// [0, limit], keeping Y (and the hue around the white): black for Y ≤ 0, white for Y ≥ limit,
// else toward (Y, Y, Y) by the least amount that brings every channel in.
vec3 gamut_map(vec3 rgb, vec3 luminance, float limit) {
    float y = dot(luminance, rgb);
    if (y <= 0.0) {
        return vec3(0.0);
    }
    if (y >= limit) {
        return vec3(limit);
    }
    bvec3 below = lessThan(rgb, vec3(0.0));
    bvec3 above = greaterThan(rgb, vec3(limit));
    vec3 to_zero = y / (y - rgb);
    vec3 to_limit = (limit - y) / (rgb - y);
    vec3 each = mix(mix(vec3(1.0), to_limit, above), to_zero, below);
    float t = min(min(each.x, each.y), each.z);
    if (t == 1.0) {
        return rgb;
    }
    return clamp(y + t * (rgb - y), 0.0, limit);
}

// The adaptation of unpremultiplied linear BT.709 light `linear` toward the limit and knee
// `limit_knee` with `flags`, in linear BT.709.
vec3 adapt_linear(vec3 linear, vec2 limit_knee, uint flags) {
    uint kind = flags & ADAPT_KIND;
    if (kind == 0u) {
        return linear;
    }
    float limit = limit_knee.x;
    vec3 wide = times(BT709_TO_BT2020, linear);
    float m = max(max(max(wide.r, wide.g), wide.b), 0.0);
    float scale = 1.0;
    if (kind == ADAPT_CURVE) {
        scale = m > 0.0 ? tone_curve(m, limit, limit_knee.y) / m : 1.0;
    } else if (m > limit) {
        scale = limit / m;
    }
    wide *= scale;
    if ((flags & ADAPT_GAMUT_MAP) == 0u) {
        return times(BT2020_TO_BT709, wide);
    }
    if ((flags & ADAPT_HDR_TARGET) != 0u) {
        return times(BT2020_TO_BT709, gamut_map(wide, BT2020_LUMINANCE, limit));
    }
    return gamut_map(times(BT2020_TO_BT709, wide), BT709_LUMINANCE, limit);
}

// Unpremultiplied linear light in the blend space (signed gamma 2.2) within its range,
// premultiplied by a.
vec4 blend_space(vec3 linear, float a) {
    vec3 e = sign(linear) * pow(abs(linear), vec3(1.0 / 2.2));
    return vec4(clamp(e, -BLEND_RANGE, BLEND_RANGE) * a, a);
}

// A premultiplied blend-space color adapted (OutputAdapt::apply): unpremultiplied (NaN and
// ±Inf to 0, α clamped to [0, 1], α = 0 transparent black), decoded to linear light,
// adapted, encoded and premultiplied again. Kind 0 returns it as it is.
vec4 adapt_premultiplied(vec4 premultiplied, vec2 limit_knee, uint flags) {
    if ((flags & ADAPT_KIND) == 0u) {
        return premultiplied;
    }
    vec4 c = sanitized(premultiplied);
    float a = clamp(c.a, 0.0, 1.0);
    if (a == 0.0) {
        return vec4(0.0);
    }
    vec3 v = c.rgb / a;
    vec3 linear = sign(v) * pow(abs(v), vec3(2.2));
    return blend_space(adapt_linear(linear, limit_knee, flags), a);
}

#endif
