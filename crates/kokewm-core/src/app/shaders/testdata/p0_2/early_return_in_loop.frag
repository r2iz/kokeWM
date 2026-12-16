// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 pick(vec2 uv) {
    [[unroll]] for (int i = 0; i < 4; ++i) {
        vec4 c = texture(koke_window, uv + float(i) * pc.p[0].xy);
        if (c.a > pc.p[0].w) {
            return c;
        }
    }
    return vec4(0.0);
}
vec4 koke_effect(KokeIn k) {
    return pick(k.uv);
}
