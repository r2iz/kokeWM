// SPDX-License-Identifier: GPL-3.0-or-later
// discard, which glslang writes as OpDemoteToHelperInvocation for Vulkan 1.3.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec4 c = texture(tex, v_local / 100.0);
    if (c.a < 0.01) discard;
    o = c;
}
