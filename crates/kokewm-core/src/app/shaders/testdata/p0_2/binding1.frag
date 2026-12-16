// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec4 a = texture(koke_window, k.uv);
    vec4 b = texture(koke_second, k.st);
    return mix(a, b, pc.koke_tpsx.y);
}
