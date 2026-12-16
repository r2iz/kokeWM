// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
layout(constant_id = 0) const int N = 4;
vec4 koke_effect(KokeIn k) {
    vec4 acc = vec4(0.0);
    [[unroll]] for (int i = 0; i < N; ++i) {
        acc += texture(koke_window, k.uv + float(i) * pc.p[0].xy);
    }
    return acc / float(N);
}
