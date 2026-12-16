// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// kokeWM's user shader ABI v1 for a window effect on a plane (SHADER_KIND_WINDOW_PLANE;
// m7-plan 4.7, m7-stage4-freeze 1.5). kokeWM draws the window's layer (or its last picture)
// with its own plane.vert and this fragment stage: the shader fills its whole rectangle
// (premultiplied RGBA) and kokeWM keeps the push block's first 152 bytes as plane.vert has
// them. Write `#include "koke/plane.glsl"` (GL_GOOGLE_include_directive) and a main() that
// writes koke_out.
//
// Define KOKE_SECOND before the include to read binding 1 (the effect's EffectSecond: the old
// content, or the copy of what is behind the window).
#ifndef KOKE_PLANE_GLSL
#define KOKE_PLANE_GLSL

// The push block, 256 bytes: 0-151 plane.vert's and plane.frag's head, 152-159 padding,
// 160 koke_tpsx, 176 koke_size, 192 p[4].
layout(push_constant) uniform KokePlane {
    vec4 koke_corner[4];   // clip x, y, 0, w of the drawn quad's corners (plane.vert's)
    vec4 koke_drawn;       // the drawn quad in plane units: left, top, right, bottom
    vec4 koke_plane;       // the texture's rectangle in plane units: left, top, right, bottom
    vec4 koke_radii;       // its corner radii: top-left, top-right, bottom-right, bottom-left
    vec4 koke_tint;        // what kokeWM's own plane multiplies the texture by
    vec2 koke_uv_origin;   // texture coordinates at the plane's top-left corner
    vec2 koke_uv_s;        // their change across the plane's width
    vec2 koke_uv_t;        // their change down its height
    layout(offset = 160) vec4 koke_tpsx; // time (seconds since the effect started), 0 (reserved), scale, 0 (reserved)
    vec4 koke_size;        // physical width and height, logical width and height of the window's layer
    vec4 p[4];             // the user values: EffectShader.params, then the SHADER_PARAM outputs; 0 past them
};

// binding 0: the window's layer (or its last picture), premultiplied, decoded.
layout(set = 0, binding = 0) uniform sampler2D koke_window;
#ifdef KOKE_SECOND
// binding 1: the old content or the copy of what is behind the window (a transparent 1x1 on a
// bent or offscreen layer).
layout(set = 0, binding = 1) uniform sampler2D koke_second;
#endif

// The point being drawn, in plane units (logical pixels of the window's layer).
layout(location = 0) in vec2 v_local;
// The premultiplied color.
layout(location = 0) out vec4 koke_out;

// The texture coordinates of `local` (plane units) in koke_window.
vec2 koke_uv(vec2 local) {
    vec2 t = (local - koke_plane.xy) / (koke_plane.zw - koke_plane.xy);
    return koke_uv_origin + koke_uv_s * t.x + koke_uv_t * t.y;
}

// The seconds since the effect started.
float koke_time() {
    return koke_tpsx.x;
}

// The output's scale.
float koke_scale() {
    return koke_tpsx.z;
}

#endif
