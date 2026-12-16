// SPDX-License-Identifier: GPL-3.0-or-later
// A do-while loop.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    float x = v_local.x;
    do {
        x *= 1.5;
    } while (x < v_local.y);
    o = vec4(x);
}
