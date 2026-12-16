// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// A row-major mat2x4: 4 rows of 2 floats, 8 bytes apart, so 32 bytes.
layout(push_constant) uniform PC { layout(row_major) mat2x4 m; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.m * gl_FragCoord.xy; }
