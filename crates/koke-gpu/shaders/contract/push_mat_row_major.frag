// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// push_mat.vert's block with the matrix row-major.
layout(push_constant) uniform PC { layout(row_major) mat4 m; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.m * gl_FragCoord; }
