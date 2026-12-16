// SPDX-License-Identifier: GPL-3.0-or-later
// A return inside an [[unroll]] loop.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec4 acc = vec4(0.0);
    [[unroll]] for (int i = 0; i < 8; i++) {
        if (acc.a > v_local.x) {
            o = vec4(1.0);
            return;
        }
        acc += texture(tex, v_local / 100.0 + float(i) * 0.01);
    }
    o = acc;
}
