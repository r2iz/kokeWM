// SPDX-License-Identifier: GPL-3.0-or-later
// A UI fill that reads the backdrop at binding 1 only.
#version 450
layout(set = 0, binding = 1) uniform sampler2D backdrop;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() { o = texture(backdrop, v_local / 100.0).bgra; }
