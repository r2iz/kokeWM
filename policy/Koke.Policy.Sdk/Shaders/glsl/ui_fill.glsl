// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// kokeWM's UI fill ABI v1 (SHADER_KIND_UI_FILL; m7-plan 4.7, m7-stage4-freeze 1.5): a
// decoration node's fill. kokeWM draws it with its own plane.vert into a cache of the node's
// physical size (RGBA16F) and composites that as an image fill (the node's shape, corners, clip
// and opacity are kokeWM's): the shader fills its whole rectangle. There is no window image
// (binding 0 is refused). Write `#include "koke/ui_fill.glsl"` and a main() that writes koke_out.
//
// Define KOKE_BACKDROP before the include to read binding 1, the copy of what is under the node
// (a shader that reads it is drawn again in every frame that draws its node; a transparent 1x1
// on a bent or offscreen layer).
#ifndef KOKE_UI_FILL_GLSL
#define KOKE_UI_FILL_GLSL

// The push block, 256 bytes: 0-79 plane.vert's, 80 koke_size, 96 koke_tsx, 112 koke_state,
// 128 p[4], 192-255 reserved (0).
layout(push_constant) uniform KokeUiFill {
    vec4 koke_corner[4];  // clip x, y, 0, w of the cache's corners (plane.vert's)
    vec4 koke_drawn;      // the node's rectangle in logical px from its top-left: 0, 0, width, height
    vec4 koke_size;       // physical width and height, logical width and height of the node
    vec4 koke_tsx;        // time (seconds since the node showed, when animated; else 0), scale, 0, 0
    uvec4 koke_state;     // the state word's version (1), its bits (bit n-1: UiStateAtom n holds), 0, 0
    vec4 p[4];            // UiShaderFill.params; 0 past them
};

#ifdef KOKE_BACKDROP
layout(set = 0, binding = 1) uniform sampler2D koke_backdrop;
#endif

// The point being drawn, in logical px from the node's top-left (0 to its logical size).
layout(location = 0) in vec2 v_local;
// The premultiplied color.
layout(location = 0) out vec4 koke_out;

// The UiStateAtom numbers of the state word's bits (version 1).
const uint KOKE_HOVERED = 1u;
const uint KOKE_PRESSED = 2u;

// Whether the node's window holds UiStateAtom `atom` (1 HOVERED to 13 XWAYLAND).
bool koke_holds(uint atom) {
    return (koke_state.y & (1u << (atom - 1u))) != 0u;
}

// The seconds since the node showed (0 unless the fill is animated).
float koke_time() {
    return koke_tsx.x;
}

#endif
