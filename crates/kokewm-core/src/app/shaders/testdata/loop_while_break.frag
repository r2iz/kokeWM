// SPDX-License-Identifier: GPL-3.0-or-later
// while (true) with a break.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    float x = v_local.x;
    while (true) {
        x = x * 0.5 + 0.1;
        if (x < v_local.y) break;
    }
    o = vec4(x);
}
