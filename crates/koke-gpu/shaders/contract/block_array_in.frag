// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// An arrayed input block with a struct member.
struct S { vec2 uv; };
layout(location = 0) in Block { S s; } b[2];
layout(location = 0) out vec4 o;
void main() { o = vec4(b[1].s.uv, 0.0, 1.0); }
