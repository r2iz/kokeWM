// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec2 dx = dFdx(k.uv);
    vec2 dy = dFdy(k.uv);
    float w = fwidth(k.st.x);
    vec4 a = textureGrad(koke_window, k.uv, dx * 2.0, dy * 2.0);
    vec4 b = textureLod(koke_window, k.uv, pc.p[0].x);
    vec4 c = texture(koke_window, k.uv, pc.p[0].y);
    return (a + b + c) * (1.0 - w);
}
