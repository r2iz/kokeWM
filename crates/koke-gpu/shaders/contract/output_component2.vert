// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// quad.vert's output at location 0 and a second vec2 in components 2-3 of the same location.
layout(location = 0) out vec2 v_uv;
layout(location = 0, component = 2) out vec2 v_extra;
void main() {
    vec2 corner = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));
    v_uv = corner;
    v_extra = corner.yx;
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
