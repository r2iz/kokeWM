// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec4 acc = vec4(0.0);
    int i = 0;
    [[unroll]] while (i < 4) {
        acc += texture(koke_window, k.uv + float(i) * pc.p[0].xy);
        ++i;
    }
    return acc * 0.25;
}
