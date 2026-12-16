// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// The second input of dual-source blending, which the shared pipeline does not use.
layout(location = 0, index = 1) out vec4 o;
void main() { o = vec4(1.0); }
