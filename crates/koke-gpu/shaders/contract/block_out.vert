// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// A vec2 at location 0 in an output block.
layout(location = 0) out Block { vec2 uv; } b;
void main() {
    b.uv = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));
    gl_Position = vec4(b.uv * 2.0 - 1.0, 0.0, 1.0);
}
