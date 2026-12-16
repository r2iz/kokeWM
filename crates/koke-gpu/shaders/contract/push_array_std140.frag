// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// push_array.vert's block in std140: an ArrayStride of 16.
layout(push_constant, std140) uniform PC { float a[4]; } pc;
layout(location = 0) out vec4 o;
void main() { o = vec4(pc.a[int(gl_FragCoord.x) % 4]); }
