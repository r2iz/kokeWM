// SPDX-License-Identifier: GPL-3.0-or-later
// A user's window effect on a plane for koke-render's GPU tests (ABI v1, m7-plan 4.7, CX15-1):
// texel fetches of the window out of its bounds (coordinates and level from the values: far
// past its size, negative, a level it does not have), which a user pipeline's image
// robustness makes transparent 0, plus p[0]. Compiled by gen.sh (glslc -O0 only).
#version 450
layout(push_constant) uniform Plane {
    vec4 koke_corner[4];
    vec4 koke_drawn;
    vec4 koke_plane;
    vec4 koke_radii;
    vec4 koke_tint;
    vec2 koke_uv_origin;
    vec2 koke_uv_s;
    vec2 koke_uv_t;
    layout(offset = 160) vec4 koke_tpsx;
    vec4 koke_size;
    vec4 p[4];
} pc;
layout(set = 0, binding = 0) uniform sampler2D window;
layout(location = 0) out vec4 o;
void main() {
    o = texelFetch(window, ivec2(pc.p[1].xy), 0)
        + texelFetch(window, ivec2(pc.p[1].zw), 0)
        + texelFetch(window, ivec2(0, 0), int(pc.p[2].x))
        + pc.p[0];
}
