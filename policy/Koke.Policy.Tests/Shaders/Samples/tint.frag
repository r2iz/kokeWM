// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// A window effect on a mesh: the bent window tinted by p0.rgb (shader-sample's mesh effect).
#version 450
#extension GL_GOOGLE_include_directive : require
#include "koke/mesh.glsl"

void main() {
    vec4 color = texture(koke_window, koke_uv(v_local));
    koke_out = vec4(color.rgb * p0.rgb, color.a);
}
