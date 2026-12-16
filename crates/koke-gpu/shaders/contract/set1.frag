// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(set = 1, binding = 0) uniform sampler2D tex;
layout(location = 0) out vec4 o;
void main() { o = texelFetch(tex, ivec2(gl_FragCoord.xy), 0); }
