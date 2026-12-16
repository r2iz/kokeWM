// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// A window effect on a plane: the window's rows sway, p[0].x pixels at most, while its opacity is
// the effect's moving value p[0].y (shader-sample's plane effect).
#version 450
#extension GL_GOOGLE_include_directive : require
#include "koke/plane.glsl"

void main() {
    vec2 local = v_local;
    local.x += sin(local.y * 0.05 + koke_time() * 6.0) * p[0].x;
    koke_out = texture(koke_window, koke_uv(local)) * p[0].y;
}
