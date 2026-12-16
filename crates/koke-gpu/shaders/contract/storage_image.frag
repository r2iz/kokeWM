// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(rgba8, set = 0, binding = 0) uniform readonly image2D img;
layout(location = 0) out vec4 o;
void main() { o = imageLoad(img, ivec2(gl_FragCoord.xy)); }
