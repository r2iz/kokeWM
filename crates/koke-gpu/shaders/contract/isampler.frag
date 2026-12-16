// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(set = 0, binding = 0) uniform isampler2D tex;
layout(location = 0) out vec4 o;
void main() { o = vec4(texelFetch(tex, ivec2(gl_FragCoord.xy), 0)); }
