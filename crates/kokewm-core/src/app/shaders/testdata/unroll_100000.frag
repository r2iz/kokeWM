// SPDX-License-Identifier: GPL-3.0-or-later
// 100,000 iterations of fma and sin under [[unroll]] (P0-2): R2S runs out of its limits.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec4 acc = vec4(v_local, 0.0, 1.0);
    [[unroll]] for (int i = 0; i < 100000; i++) {
        acc = fma(acc, vec4(1.0001), sin(acc));
    }
    o = acc;
}
