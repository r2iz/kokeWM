// SPDX-License-Identifier: GPL-3.0-or-later
// A window effect on a plane (ABI v1) that draws the window as it is, wherever it lies.
#version 450
layout(push_constant) uniform Plane {
    vec4 corner[4];
    vec4 drawn;
    vec4 plane;
    vec4 radii;
    vec4 tint;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
} pc;
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec2 t = (v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy);
    o = texture(tex, pc.uv_origin + pc.uv_s * t.x + pc.uv_t * t.y);
}
