// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
out float gl_ClipDistance[1];
void main() {
    gl_Position = vec4(0.0, 0.0, 0.0, 1.0);
    gl_ClipDistance[0] = float(gl_VertexIndex);
}
