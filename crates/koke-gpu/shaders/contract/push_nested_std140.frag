// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// push_nested.vert's block in std140: Inner is at offset 16 of S (a struct aligns to 16).
struct Inner { float x; };
struct S { float a; Inner i; };
layout(push_constant, std140) uniform PC { S s; } pc;
layout(location = 0) out vec4 o;
void main() { o = vec4(pc.s.a, pc.s.i.x, 0.0, 1.0); }
