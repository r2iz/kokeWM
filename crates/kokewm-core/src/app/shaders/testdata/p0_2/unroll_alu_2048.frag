// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    float v = k.uv.x;
    float a = pc.p[0].x;
    float b = pc.p[0].y;
    [[unroll]] for (int i = 0; i < 2048; ++i) {
        v = sin(fma(v, a, b));
    }
    return texture(koke_window, k.uv) * v;
}
