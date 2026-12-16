// SPDX-License-Identifier: GPL-3.0-or-later
// An [[unroll]] loop of a count only known when drawing.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec4 acc = vec4(0.0);
    [[unroll]] for (int i = 0; i < int(v_local.x); i++) {
        acc += vec4(0.01);
    }
    o = acc;
}
