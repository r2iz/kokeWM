// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    ivec2 size = textureSize(koke_window, 0);
    ivec2 at = clamp(ivec2(k.uv * vec2(size)), ivec2(0), size - 1);
    return texelFetch(koke_window, at, 0);
}
