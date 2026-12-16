// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec4 acc = vec4(0.0);
    [[unroll]] for (int i = 0; i < 8; ++i) {
        vec4 c = texture(koke_window, k.uv + float(i) * pc.p[0].xy);
        if (c.a > pc.p[0].w) {
            break;
        }
        acc += c;
    }
    return acc * 0.125;
}
