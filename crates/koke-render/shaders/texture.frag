// SPDX-License-Identifier: GPL-3.0-or-later
// A premultiplied texture times the color (the opacity in every channel, or a tint), its
// NaN and ±Inf read as 0 (sanitize.glsl). X formats read alpha 1 through the view.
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

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

void main() {
    o = sanitized(texture(tex, v_uv)) * pc.color;
}
