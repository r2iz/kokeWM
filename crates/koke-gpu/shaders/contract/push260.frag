// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(push_constant) uniform PC { vec4 v[16]; float f; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.v[int(gl_FragCoord.x) % 16] * pc.f; }
