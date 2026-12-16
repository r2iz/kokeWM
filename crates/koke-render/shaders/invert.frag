// SPDX-License-Identifier: GPL-3.0-or-later
// The scene inverted, for koke-render's `BackdropEffect::Invert`: each color component c,
// NaN read as 0 and clamped to [0, 1], becomes 1 - c; alpha is kept. Drawn with replace
// into a backdrop, sampling the scene 1:1 (nearest). The push constants are koke-render's
// `plan::QuadPush`; only quad.vert reads them.
#version 450

layout(set = 0, binding = 0) uniform sampler2D scene;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

void main() {
    vec4 c = texture(scene, v_uv);
    vec3 v = clamp(mix(c.rgb, vec3(0.0), isnan(c.rgb)), 0.0, 1.0);
    o = vec4(1.0 - v, c.a);
}
