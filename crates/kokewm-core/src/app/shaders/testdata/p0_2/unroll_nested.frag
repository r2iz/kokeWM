// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec4 acc = vec4(0.0);
    [[unroll]] for (int y = 0; y < 4; ++y) {
        [[unroll]] for (int x = 0; x < 4; ++x) {
            acc += texture(koke_window, k.uv + vec2(float(x), float(y)) * pc.p[0].xy);
        }
    }
    return acc * 0.0625;
}
