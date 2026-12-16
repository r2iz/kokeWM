// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// MatrixStride is the row stride of a row-major matrix: the mat2x4 at 112 has 4 rows of 2
// floats, 8 bytes apart, and ends at 112 + 3 * 8 + 2 * 4 = 144.
layout(push_constant) uniform PC { vec4 v[7]; layout(row_major) mat2x4 m; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.v[int(gl_FragCoord.x) % 7] + pc.m * gl_FragCoord.xy; }
