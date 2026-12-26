// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// kokeWM's user shader ABI v1 for a window effect on a mesh (SHADER_KIND_WINDOW_MESH; m7-plan
// 4.7, m7-stage4-freeze 1.5): the window bent by a simulation (or squeezed), drawn with
// kokeWM's mesh.vert and this fragment stage. The push block's first 240 bytes are mesh.vert's;
// the shader has 4 user values (p0). Write `#include "koke/mesh.glsl"` and a main() that writes
// koke_out.
//
// Define KOKE_SECOND before the include to read binding 1.
#ifndef KOKE_MESH_GLSL
#define KOKE_MESH_GLSL

// The push block, 256 bytes: 0-239 mesh.vert's, 240 p0.
layout(push_constant) uniform KokeMesh {
    vec4 koke_points_a[4]; // mesh.vert's surface: control points 0-7, or a squeeze's rectangles
    vec4 koke_ndc;         // framebuffer pixels to clip
    vec4 koke_plane;       // the texture's rectangle in plane units: left, top, right, bottom
    vec4 koke_radii;       // its corner radii
    vec4 koke_tint;        // what kokeWM's own plane multiplies the texture by
    vec2 koke_uv_origin;   // texture coordinates at the plane's top-left corner
    vec2 koke_uv_s;        // their change across the plane's width
    vec2 koke_uv_t;        // their change down its height
    vec4 koke_points_b[4]; // control points 8-15, or a squeeze's map onto the framebuffer
    uint koke_mesh_kind;   // 0: the Bezier patch, 1: the squeeze
    float koke_mesh_t;     // the squeeze's progress
    float koke_margin;     // pixels the boundary vertices reach past the surface
    uint koke_cells;       // the grid's cells across and down
    vec4 p0;               // the user values: EffectShader.params, then the SHADER_PARAM outputs; 0 past them
};

// binding 0: the window's layer (or its last picture), premultiplied, decoded. The shader also
// draws each glass of the decoration by itself: the glass's shape, opaque, in the window's place;
// the blur behind the window shows by the alpha it writes. gl_FragCoord is not the output's
// pixel in that draw: take a pattern from v_local.
layout(set = 0, binding = 0) uniform sampler2D koke_window;
#ifdef KOKE_SECOND
// binding 1: the old content or the copy of what is behind the window (a bent layer has no
// backdrop: a transparent 1x1).
layout(set = 0, binding = 1) uniform sampler2D koke_second;
#endif

// The point being drawn, in plane units.
layout(location = 0) in vec2 v_local;
// The premultiplied color.
layout(location = 0) out vec4 koke_out;

// The texture coordinates of `local` (plane units) in koke_window.
vec2 koke_uv(vec2 local) {
    vec2 t = (local - koke_plane.xy) / (koke_plane.zw - koke_plane.xy);
    return koke_uv_origin + koke_uv_s * t.x + koke_uv_t * t.y;
}

#endif
