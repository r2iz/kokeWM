// SPDX-License-Identifier: GPL-3.0-or-later
// A plain window effect: one sample of the window, halved.
#version 450
#extension GL_EXT_control_flow_attributes : require
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() { o = texture(tex, v_local / 100.0) * 0.5; }
