// SPDX-License-Identifier: GPL-3.0-or-later
// One halving of a backdrop blur (koke-render's `blur` and `plan::aero::BlurBatch`; the dual
// Kawase down filter): the level below sampled bilinearly at the destination texel's
// center, a corner of the 2x2 block it halves (weight 4), and a texel of the level below
// off along the four diagonals (weight 1 each), each sample's NaN and ±Inf read as 0
// (sanitize.glsl). Drawn with replace; quad.vert maps the destination onto the level below.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "sanitize.glsl"

layout(push_constant) uniform Quad {
    vec4 dst;
    vec4 color;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
} pc;

layout(set = 0, binding = 0) uniform sampler2D src;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

void main() {
    vec2 t = 1.0 / vec2(textureSize(src, 0));
    vec4 sum = sanitized(texture(src, v_uv)) * 4.0;
    sum += sanitized(texture(src, v_uv + t));
    sum += sanitized(texture(src, v_uv - t));
    sum += sanitized(texture(src, v_uv + vec2(t.x, -t.y)));
    sum += sanitized(texture(src, v_uv + vec2(-t.x, t.y)));
    o = sum * 0.125;
}
