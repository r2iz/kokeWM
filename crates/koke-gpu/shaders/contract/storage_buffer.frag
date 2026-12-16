// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(std430, set = 0, binding = 0) buffer B { vec4 v[]; } b;
layout(location = 0) out vec4 o;
void main() { o = b.v[int(gl_FragCoord.x)]; }
