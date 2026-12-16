// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#extension GL_ARB_gpu_shader_fp64 : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    dvec2 d = dvec2(k.uv) * double(pc.p[0].x);
    return texture(koke_window, vec2(d));
}
