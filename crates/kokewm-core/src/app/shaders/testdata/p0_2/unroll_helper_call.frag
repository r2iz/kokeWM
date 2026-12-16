// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 tap(vec2 uv, float w) {
    return texture(koke_window, uv) * w;
}
vec4 koke_effect(KokeIn k) {
    vec4 acc = vec4(0.0);
    [[unroll]] for (int i = 0; i < 8; ++i) {
        acc += tap(k.uv + float(i) * pc.p[0].xy, 0.125);
    }
    return acc;
}
