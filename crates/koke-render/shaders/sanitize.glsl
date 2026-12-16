// SPDX-License-Identifier: GPL-3.0-or-later
// NaN and ±Inf to 0 (koke-color's sanitize; ADR-029 decision 6): where a stage samples a
// client's texture or a window's layer, so that no non-finite value reaches the scene
// (CP-M5b-3 J3-2: a client's half floats, untagged ones too). A finite value stays as it is
// (a select, not arithmetic), so a UNORM texture's samples are unchanged. Included by
// texture.frag, plane.frag, crossfade.frag, crossfade_adapt.frag and tonemap.glsl.
#ifndef KOKE_SANITIZE_GLSL
#define KOKE_SANITIZE_GLSL

vec4 sanitized(vec4 v) {
    return mix(mix(v, vec4(0.0), isnan(v)), vec4(0.0), isinf(v));
}

#endif
