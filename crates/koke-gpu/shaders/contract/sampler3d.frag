// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(set = 0, binding = 0) uniform sampler3D tex;
layout(location = 0) out vec4 o;
void main() { o = texelFetch(tex, ivec3(gl_FragCoord.xyz), 0); }
