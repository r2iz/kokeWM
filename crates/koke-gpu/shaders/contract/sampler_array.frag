// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(set = 0, binding = 0) uniform sampler2D tex[2];
layout(location = 0) out vec4 o;
void main() { o = texelFetch(tex[int(gl_FragCoord.x) & 1], ivec2(gl_FragCoord.xy), 0); }
