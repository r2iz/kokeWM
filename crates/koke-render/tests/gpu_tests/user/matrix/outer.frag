// SPDX-License-Identifier: GPL-3.0-or-later
// J-7205 (G5): a matrix-heavy user's window effect on a plane (ABI v1) for koke-render's GPU
// measurement of the expanding instructions' weights. Sums OpOuterProduct (weight 4) of vectors that change at each step.
// Compiled by gen.sh (glslc -O0, then kokeWM's R2S with spirv-opt, then spirv-val).
#version 450
#extension GL_EXT_control_flow_attributes : require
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
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    vec4 s = texture(window, v_local / pc.koke_size.zw);
    mat4 m = mat4(s + pc.p[0], pc.p[1], pc.p[2] + s.yzwx, pc.p[3] + vec4(1.0));
    vec4 u = s + pc.p[0];
    vec4 w = pc.p[1];
    [[unroll]] for (int i = 0; i < 180; i++) {
        m += outerProduct(u, w);
        u = u * 1.0001;
    }
    // Every column is live: the driver may not drop any of the sums.
    o = (m * s) * 0.001 + s;
}
