// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// Components 2-3 of location 0; quad.vert writes components 0-1 there.
layout(location = 0, component = 2) in vec2 v;
layout(location = 0) out vec4 o;
void main() { o = vec4(v, 0.0, 1.0); }
