// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// std430: the nested struct Inner is at offset 4 of S.
struct Inner { float x; };
struct S { float a; Inner i; };
layout(push_constant) uniform PC { S s; } pc;
void main() { gl_Position = vec4(pc.s.a, pc.s.i.x, 0.0, 1.0); }
