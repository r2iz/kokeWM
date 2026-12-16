// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(push_constant) uniform PC { mat4 m; } pc;
void main() { gl_Position = pc.m * vec4(float(gl_VertexIndex), 0.0, 0.0, 1.0); }
