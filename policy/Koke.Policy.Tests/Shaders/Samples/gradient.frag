// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// A decoration node's fill: from p[0] on the left to p[1] on the right, p[2] while the pointer
// is on the window (shader-sample's UI fill).
#version 450
#extension GL_GOOGLE_include_directive : require
#include "koke/ui_fill.glsl"

void main() {
    float t = clamp(v_local.x / max(koke_size.z, 1.0), 0.0, 1.0);
    vec4 right = koke_holds(KOKE_HOVERED) ? p[2] : p[1];
    koke_out = mix(p[0], right, t);
}
