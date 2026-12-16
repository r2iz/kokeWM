// SPDX-License-Identifier: GPL-3.0-or-later
// A quad drawn as a 4-vertex triangle strip without vertex buffers. The push constants
// are koke-render's `plan::QuadPush`, shared with solid.frag and texture.frag.
#version 450

layout(push_constant) uniform Quad {
    vec4 dst;       // left, top, right, bottom in normalized device coordinates
    vec4 color;     // solid: the premultiplied color; texture: multiplies it (an opacity in
                    // every channel, or a tint)
    vec2 uv_origin; // normalized texture coordinates at the top-left corner of dst
    vec2 uv_s;      // their change across the width of dst
    vec2 uv_t;      // their change across the height of dst
} pc;

layout(location = 0) out vec2 v_uv;

void main() {
    vec2 corner = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));
    v_uv = pc.uv_origin + corner.x * pc.uv_s + corner.y * pc.uv_t;
    gl_Position = vec4(mix(pc.dst.xy, pc.dst.zw, corner), 0.0, 1.0);
}
