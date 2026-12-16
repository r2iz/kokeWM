// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(std140, set = 0, binding = 0) uniform U { vec4 color; } u;
layout(location = 0) out vec4 o;
void main() { o = u.color; }
