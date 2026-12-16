// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// quad.vert writes a vec2 at location 0: the types differ.
layout(location = 0) in vec4 v;
layout(location = 0) out vec4 o;
void main() { o = v; }
