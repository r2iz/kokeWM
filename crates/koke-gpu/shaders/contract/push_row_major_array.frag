// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// Two row-major mat2x4 of 32 bytes each.
layout(push_constant) uniform PC { layout(row_major) mat2x4 m[2]; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.m[int(gl_FragCoord.x) % 2] * gl_FragCoord.xy; }
