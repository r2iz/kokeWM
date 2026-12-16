// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// quad.vert writes nothing at location 1.
layout(location = 1) in vec2 v;
layout(location = 0) out vec4 o;
void main() { o = vec4(v, 0.0, 1.0); }
