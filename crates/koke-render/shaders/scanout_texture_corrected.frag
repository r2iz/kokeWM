// SPDX-License-Identifier: GPL-3.0-or-later
// scanout_texture.frag on an SDR target that has a correction (ADR-048): each texel's
// straight color goes through the target's 3D LUT as the encode's colors do. A color over its
// alpha is light the texel adds: what is over it gains what the same light gains over black.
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
    vec4 c = clamp(sanitized(texture(tex, v_uv)) * pc.color, 0.0, 1.0);
    vec3 under = min(c.rgb, vec3(c.a));
    vec3 light = c.rgb - under;
    vec3 rgb = c.a > 0.0 ? corrected(min(under / c.a, 1.0)) * c.a : vec3(0.0);
    if (any(greaterThan(light, vec3(0.0)))) {
        rgb += max(corrected(light) - corrected(vec3(0.0)), 0.0);
    }
    o = vec4(rgb, c.a);
}
