// SPDX-License-Identifier: GPL-3.0-or-later
// The decode of a color-managed surface's samples into unpremultiplied linear BT.709 light,
// 1.0 = its reference white (koke-color's SurfaceDecode::apply up to its encode; ADR-029
// decisions 5, 6, 9, 24): YCbCr to R'G'B' by a row of the YUV table, unclamped; α sanitized
// and clamped to [0, 1] (0: transparent black); the transfer function by α's form, reading
// B (the description's black to 0, its reference white to 1); the matrix to BT.709. The
// block is koke-render's `plan::color::DecodePush` (m5b-tables 4.5.6.1): `rows` hold the
// matrix in xyz and the function's p0, p1, p2 in w; `kinds` the function, α's form, the YUV
// row and the adaptation's flags; `levels` the scale s, Lt, the knee and the decode's range
// (the blend space's ±65504 as linear light, 0 for a layer's identity: CP-M5b-3 J1-4). The
// f32 formulas are koke-color's f64 ones. Included by texture_color.frag and
// plane_color.frag.
#ifndef KOKE_DECODE_GLSL
#define KOKE_DECODE_GLSL

#include "tonemap.glsl"

// koke-color's Tf::index.
const int TF_GAMMA22 = 0;
const int TF_SRGB = 1;
const int TF_COMPOUND_POWER_2_4 = 2;
const int TF_BT1886 = 3;
const int TF_EXT_LINEAR = 4;
const int TF_ST2084_PQ = 5;

const int ALPHA_ELECTRICAL = 0;
const int ALPHA_OPTICAL = 1;

// SMPTE ST 2084's constants, exact in binary.
const float PQ_M1 = 2610.0 / 16384.0;
const float PQ_M2 = 2523.0 / 4096.0 * 128.0;
const float PQ_C1 = 3424.0 / 4096.0;
const float PQ_C2 = 2413.0 / 4096.0 * 32.0;
const float PQ_C3 = 2392.0 / 4096.0 * 32.0;

// The YUV table (CP-M5b-1's J-2532): row k (1 to 12) maps the normalized samples (Y, Cb, Cr)
// that the plane views read to R'G'B' as YUV_ROWS[3k − 3 .. 3k − 1] · v + YUV_OFFSET[k − 1].
// Rows 1 to 6 are 8-bit (NV12), 7 to 12 10-bit with P010's R16 correction 65535/65472
// folded into the matrix, each in the order (bt601, bt709, bt2020) × (limited, full):
// koke-color's YcbcrModel::decode (plan::color's tests compare them).
const vec3 YUV_ROWS[36] = vec3[36](
    vec3(1.1643835, 0.0, 1.5960268),
    vec3(1.1643835, -0.3917623, -0.81296766),
    vec3(1.1643835, 2.0172322, 0.0),
    vec3(1.0, 0.0, 1.402),
    vec3(1.0, -0.3441363, -0.7141363),
    vec3(1.0, 1.772, 0.0),
    vec3(1.1643835, 0.0, 1.7927411),
    vec3(1.1643835, -0.21324861, -0.53290933),
    vec3(1.1643835, 2.1124017, 0.0),
    vec3(1.0, 0.0, 1.5748),
    vec3(1.0, -0.18732427, -0.46812427),
    vec3(1.0, 1.8556, 0.0),
    vec3(1.1643835, 0.0, 1.6786741),
    vec3(1.1643835, -0.1873261, -0.6504243),
    vec3(1.1643835, 2.1417723, 0.0),
    vec3(1.0, 0.0, 1.4746),
    vec3(1.0, -0.16455312, -0.57135314),
    vec3(1.0, 1.8814, 0.0),
    vec3(1.168932, 0.0, 1.6022613),
    vec3(1.168932, -0.3932926, -0.8161433),
    vec3(1.168932, 2.025112, 0.0),
    vec3(1.0009623, 0.0, 1.403349),
    vec3(1.0009623, -0.34446743, -0.7148235),
    vec3(1.0009623, 1.7737051, 0.0),
    vec3(1.168932, 0.0, 1.799744),
    vec3(1.168932, -0.21408162, -0.534991),
    vec3(1.168932, 2.1206534, 0.0),
    vec3(1.0009623, 0.0, 1.5763153),
    vec3(1.0009623, -0.18750453, -0.46857473),
    vec3(1.0009623, 1.8573855, 0.0),
    vec3(1.168932, 0.0, 1.6852314),
    vec3(1.168932, -0.18805784, -0.652965),
    vec3(1.168932, 2.1501386, 0.0),
    vec3(1.0009623, 0.0, 1.4760189),
    vec3(1.0009623, -0.16471146, -0.57190293),
    vec3(1.0009623, 1.8832104, 0.0));
const vec3 YUV_OFFSET[12] = vec3[12](
    vec3(-0.8742022, 0.5316678, -1.0856308),
    vec3(-0.703749, 0.5312113, -0.8894745),
    vec3(-0.9729451, 0.30148268, -1.1334022),
    vec3(-0.7904878, 0.32900947, -0.93143845),
    vec3(-0.9156879, 0.3474585, -1.1481451),
    vec3(-0.7401914, 0.3693961, -0.94438905),
    vec3(-0.8742022, 0.5316678, -1.0856308),
    vec3(-0.70168525, 0.52965355, -0.8868661),
    vec3(-0.9729451, 0.30148268, -1.1334022),
    vec3(-0.7881697, 0.32804462, -0.92870694),
    vec3(-0.9156879, 0.3474585, -1.1481451),
    vec3(-0.7380207, 0.3683128, -0.9416196));

// IEC 61966-2-1's piecewise function on [0, 1] (compound_power_2_4).
float compound_power(float e) {
    float c = clamp(e, 0.0, 1.0);
    return c < 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

// SMPTE ST 2084's EOTF on [0, 1], normalized to 1.0 = 10000 cd/m².
float pq_eotf(float e) {
    float p = pow(clamp(e, 0.0, 1.0), 1.0 / PQ_M2);
    return pow(max(p - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * p), 1.0 / PQ_M1);
}

// The relative light of signal e (Tf::relative): s·O for the scaled functions, bt1886's
// c·max(E + b, 0)^2.4 − d with (b, c, d) = p.
float relative(int tf, float e, float s, vec3 p) {
    if (tf == TF_BT1886) {
        return p.y * pow(max(e + p.x, 0.0), 2.4) - p.z;
    }
    float o;
    if (tf == TF_COMPOUND_POWER_2_4) {
        o = compound_power(e);
    } else if (tf == TF_EXT_LINEAR) {
        o = e;
    } else if (tf == TF_ST2084_PQ) {
        o = pq_eotf(e);
    } else {
        o = sign(e) * pow(abs(e), 2.2);
    }
    return s * o;
}

vec3 relative3(int tf, vec3 e, float s, vec3 p) {
    return vec3(relative(tf, e.r, s, p), relative(tf, e.g, s, p), relative(tf, e.b, s, p));
}

// The decode of `texel` (the RGB view's, or the Y view's for a YCbCr surface, whose chroma
// view sampled `cbcr`): the unpremultiplied linear BT.709 light in rgb and α in a; all 0 for
// α = 0.
vec4 decode_linear(vec4 texel, vec2 cbcr, vec4 rows[3], ivec4 kinds, float s) {
    vec4 c = sanitized(texel);
    vec3 signal = c.rgb;
    int yuv = kinds.z;
    if (yuv > 0) {
        vec3 v = vec3(c.r, sanitized(vec4(cbcr, 0.0, 0.0)).xy);
        int r = 3 * (yuv - 1);
        signal = vec3(dot(YUV_ROWS[r], v), dot(YUV_ROWS[r + 1], v), dot(YUV_ROWS[r + 2], v))
            + YUV_OFFSET[yuv - 1];
    }
    float a = clamp(c.a, 0.0, 1.0);
    if (a == 0.0) {
        return vec4(0.0);
    }
    int tf = kinds.x;
    vec3 p = vec3(rows[0].w, rows[1].w, rows[2].w);
    vec3 linear;
    if (kinds.y == ALPHA_ELECTRICAL) {
        linear = relative3(tf, signal / a, s, p);
    } else if (kinds.y == ALPHA_OPTICAL) {
        linear = relative3(tf, signal, s, p) / a;
    } else {
        linear = relative3(tf, signal, s, p);
    }
    return vec4(dot(rows[0].xyz, linear), dot(rows[1].xyz, linear), dot(rows[2].xyz, linear), a);
}

// The decoded and adapted premultiplied blend-space color of a texel. A decode's linear light
// is kept within the blend space's range (levels.w) before the adaptation, as koke-color's
// decode keeps it, so that the adaptation sees the hue the blend space holds.
vec4 decode_and_adapt(vec4 texel, vec2 cbcr, vec4 rows[3], ivec4 kinds, vec4 levels) {
    vec4 l = decode_linear(texel, cbcr, rows, kinds, levels.x);
    if (l.a == 0.0) {
        return vec4(0.0);
    }
    vec3 linear = levels.w > 0.0 ? clamp(l.rgb, -levels.w, levels.w) : l.rgb;
    return blend_space(adapt_linear(linear, levels.yz, uint(kinds.w)), l.a);
}

#endif
