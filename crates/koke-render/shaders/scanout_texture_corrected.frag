// SPDX-License-Identifier: GPL-3.0-or-later
// scanout_texture.frag on an SDR target that has a correction (ADR-048): each texel's
// straight color goes through the target's 3D LUT as the encode's colors do.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "sanitize.glsl"
#include "correction.glsl"

layout(push_constant) uniform Quad {
    vec4 dst;
    vec4 color;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

void main() {
    vec4 c = sanitized(texture(tex, v_uv)) * pc.color;
    if (!(c.a > 0.0)) {
        o = vec4(0.0);
        return;
    }
    o = vec4(corrected(clamp(c.rgb / c.a, 0.0, 1.0)) * c.a, c.a);
}
