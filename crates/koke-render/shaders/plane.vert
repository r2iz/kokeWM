// SPDX-License-Identifier: GPL-3.0-or-later
// A plane drawn as a 4-vertex triangle strip without vertex buffers: the drawn quad's
// corners in clip coordinates, whose w carries the plane's perspective, and in the plane's
// own units, which the fragment stages receive interpolated perspective-correctly. The
// block is the prefix of the blocks of plane.frag, crossfade.frag and sdf.frag
// (koke-render's `plan::PlaneQuad`).
#version 450

layout(push_constant) uniform Plane {
    vec4 corner[4]; // clip x, y, 0, w of the corners: top-left, top-right, bottom-left, bottom-right
    vec4 drawn;     // the drawn quad in plane units: left, top, right, bottom
} pc;

layout(location = 0) out vec2 v_local;

void main() {
    vec2 corner = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));
    vec4 c = pc.corner[gl_VertexIndex];
    v_local = mix(pc.drawn.xy, pc.drawn.zw, corner);
    gl_Position = vec4(c.xy, 0.0, c.w);
}
