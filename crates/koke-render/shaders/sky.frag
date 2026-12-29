// SPDX-License-Identifier: GPL-3.0-or-later
// An image wrapped around the eye, infinitely far away (koke-render's `ops::sky`, whose
// `SkyDraw::texture_point` this computes; `plan::sky::SkyPush`): each pixel shows the
// direction it is seen in, times the color. Sampled at level 0: the derivatives of the
// coordinates jump where the image joins itself.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "sanitize.glsl"

layout(push_constant) uniform Quad {
    vec4 dst;
    vec4 color;
    vec2 uv_origin; // v_uv is the scene's point
    vec2 uv_s;
    vec2 uv_t;
    vec4 along_x; // the direction's change a scene pixel right, in .xyz
    vec4 along_y; // a scene pixel down
    vec4 origin;  // the direction at the scene's origin
    uint around;  // 1: the image goes round the whole turn; 0: mirrored behind
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

const float PI = 3.14159265358979;

void main() {
    // Right, down and ahead of the sky.
    vec3 d = normalize(pc.origin.xyz + v_uv.x * pc.along_x.xyz + v_uv.y * pc.along_y.xyz);
    float turn = atan(d.x, d.z) / PI;
    float u;
    if (pc.around == 1u) {
        float w = float(textureSize(tex, 0).x);
        u = (0.5 + fract(0.5 * turn + 0.5) * (w - 1.0)) / w;
    } else {
        u = abs(turn + 0.5);
        u = u > 1.0 ? 2.0 - u : u;
    }
    float v = 0.5 + asin(clamp(d.y, -1.0, 1.0)) / PI;
    o = sanitized(textureLod(tex, vec2(u, v), 0.0)) * pc.color;
}
