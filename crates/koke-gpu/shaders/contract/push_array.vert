// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// std430 (the push constant default): an ArrayStride of 4.
layout(push_constant) uniform PC { float a[4]; } pc;
void main() { gl_Position = vec4(pc.a[gl_VertexIndex % 4], 0.0, 0.0, 1.0); }
