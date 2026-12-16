// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// An explicit component 0 is the same as none: this matches quad.vert.
layout(location = 0, component = 0) in vec2 v;
layout(location = 0) out vec4 o;
void main() { o = vec4(v, 0.0, 1.0); }
