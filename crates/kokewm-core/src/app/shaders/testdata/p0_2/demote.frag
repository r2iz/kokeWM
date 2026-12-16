// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#extension GL_EXT_demote_to_helper_invocation : require
#include "koke_effect.glsl"
vec4 koke_effect(KokeIn k) {
    vec4 c = texture(koke_window, k.uv);
    if (c.a < pc.p[0].w) {
        demote;
    }
    return c;
}
