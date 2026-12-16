// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// A block member placed at location 1, where block_out.vert writes nothing.
layout(location = 0) in Block { layout(location = 1) vec2 uv; } b;
layout(location = 0) out vec4 o;
void main() { o = vec4(b.uv, 0.0, 1.0); }
