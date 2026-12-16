// SPDX-License-Identifier: GPL-3.0-or-later
// A push block of an array nested 24 deep: past the type walks' depth of 16.
#version 450
layout(push_constant) uniform P { float a[1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1][1]; } pc;
layout(location = 0) out vec4 o;
void main() { o = vec4(pc.a[0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0][0]); }
