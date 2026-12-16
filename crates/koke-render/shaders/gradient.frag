// SPDX-License-Identifier: GPL-3.0-or-later
// A rounded rectangle filled by a gradient (koke-render's `ops::Paint::Gradient`,
// `plan::aero::PaintPush`, `reference::paint`), covered at its edges as an SDF fill's and
// within an optional clip: the gradient pads past its ends and mixes its stops' straight
// colors (halves in the block), then premultiplies.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "plane_edge.glsl"

layout(push_constant) uniform Paint {
    vec4 corner[4];
    vec4 drawn;
    vec4 rect;
    vec4 radii;
    vec4 clip;
    uvec4 meta;     // the kind (0 linear, 1 radial), the stops, 0, 0
    uvec4 data[7];
} pc;

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

const uint LINEAR = 0u;
const uint RADIAL = 1u;

vec4 floats(uvec4 v) {
    return uintBitsToFloat(v);
}

uint word(uint i) {
    return pc.data[i >> 2][i & 3u];
}

vec4 stop_color(uint i) {
    return vec4(unpackHalf2x16(word(4u + 2u * i)), unpackHalf2x16(word(5u + 2u * i)));
}

float stop_offset(uint i) {
    vec2 pair = unpackHalf2x16(pc.data[5][i >> 1]);
    return (i & 1u) == 0u ? pair.x : pair.y;
}

vec4 gradient(vec2 p) {
    vec4 g = floats(pc.data[0]);
    float t;
    if (pc.meta.x == LINEAR) {
        vec2 d = g.zw - g.xy;
        float len2 = dot(d, d);
        t = len2 > 0.0 ? dot(p - g.xy, d) / len2 : 1.0;
    } else {
        t = g.z > 0.0 ? length(p - g.xy) / g.z : 1.0;
    }
    t = clamp(t, 0.0, 1.0);
    uint n = pc.meta.y;
    vec4 c = stop_color(0u);
    if (t >= stop_offset(0u)) {
        c = stop_color(n - 1u);
        for (uint i = 1u; i < n; i++) {
            float b = stop_offset(i);
            if (b > t) {
                float a = stop_offset(i - 1u);
                c = mix(stop_color(i - 1u), stop_color(i), (t - a) / (b - a));
                break;
            }
        }
    }
    return vec4(c.rgb * c.a, c.a);
}

void main() {
    float alpha = coverage(rounded_rect(v_local, pc.rect, pc.radii), v_local);
    if (pc.clip.z >= pc.clip.x) {
        alpha *= coverage(rounded_rect(v_local, pc.clip, vec4(0.0)), v_local);
    }
    o = gradient(v_local) * alpha;
}
