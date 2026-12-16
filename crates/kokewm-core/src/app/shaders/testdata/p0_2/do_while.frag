// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec4 acc = vec4(0.0);
    float x = 0.0;
    do {
        acc += texture(koke_window, k.uv + x * pc.p[0].xy);
        x += 1.0;
    } while (x < pc.p[0].z);
    return acc;
}
