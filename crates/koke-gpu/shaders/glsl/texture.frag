// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// A premultiplied texture scaled by an opacity (color.a).
layout(push_constant) uniform PC { vec4 dst; vec4 uv; vec4 color; } pc;
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;
void main() { o = texture(tex, v_uv) * pc.color.a; }
