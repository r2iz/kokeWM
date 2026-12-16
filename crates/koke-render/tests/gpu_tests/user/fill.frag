// SPDX-License-Identifier: GPL-3.0-or-later
// A user's UI fill for koke-render's GPU tests (the UI fill ABI v1, m7-plan 4.7): p[0] when
// the window is not hovered (state bit 0), p[1] when it is, plus p[2] times the time.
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
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() {
    bool hovered = (koke_state.y & 1u) != 0u && koke_state.x == 1u;
    o = (hovered ? p[1] : p[0]) + p[2] * koke_tsx.x;
}
