// SPDX-License-Identifier: GPL-3.0-or-later
// A premultiplied color; cleared (replace) or blended (premultiplied over) by the pipeline.
#version 450

layout(push_constant) uniform Quad {
    vec4 dst;
    vec4 color;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
} pc;

layout(location = 0) out vec4 o;

void main() {
    o = pc.color;
}
