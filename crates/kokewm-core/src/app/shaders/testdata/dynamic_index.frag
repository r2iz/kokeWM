// SPDX-License-Identifier: GPL-3.0-or-later
// A runtime index into a function array (R2S clamps it: CX15-1's checker side).
#version 450
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    float steps[4] = float[4](0.1, 0.2, 0.3, 0.4);
    o = vec4(steps[int(v_local.x * 8.0)]);
}
