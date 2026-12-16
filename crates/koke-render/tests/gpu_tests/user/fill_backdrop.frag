// SPDX-License-Identifier: GPL-3.0-or-later
// A user's UI fill that reads binding 1, the copy of what lies under its node (the UI fill
// ABI v1): that copy's colors swapped red for blue, at the point the node's pixel lies on.
// Compiled by gen.sh (glslc -O0 only).
#version 450
layout(push_constant) uniform KokeUiFill {
    vec4 koke_corner[4];
    vec4 koke_drawn;
    vec4 koke_size;
    vec4 koke_tsx;
    uvec4 koke_state;
    vec4 p[4];
};
layout(set = 0, binding = 1) uniform sampler2D koke_backdrop;
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    o = texture(koke_backdrop, v_local / koke_size.zw).bgra;
}
