// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// Red from binding 0 and green from binding 1, at the quad's texture coordinates.
layout(set = 0, binding = 0) uniform sampler2D red;
layout(set = 0, binding = 1) uniform sampler2D green;
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;
void main() { o = vec4(texture(red, v_uv).r, texture(green, v_uv).g, 0.0, 1.0); }
