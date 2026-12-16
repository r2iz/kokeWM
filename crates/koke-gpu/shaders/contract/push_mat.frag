// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(push_constant) uniform PC { mat4 m; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.m * gl_FragCoord; }
