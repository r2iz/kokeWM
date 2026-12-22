// SPDX-License-Identifier: GPL-3.0-or-later
// The PQ encode of linear light in units of 10000 cd/m². Included by encode.frag and
// scanout_texture.frag.
#ifndef KOKE_PQ_GLSL
#define KOKE_PQ_GLSL

// SMPTE ST 2084's constants, exact in binary.
const float M1 = 2610.0 / 16384.0;
const float M2 = 2523.0 / 4096.0 * 128.0;
const float C1 = 3424.0 / 4096.0;
const float C2 = 2413.0 / 4096.0 * 32.0;
const float C3 = 2392.0 / 4096.0 * 32.0;

vec3 pq_encode(vec3 linear) {
    vec3 ym = pow(clamp(linear, 0.0, 1.0), vec3(M1));
    return pow((C1 + C2 * ym) / (1.0 + C3 * ym), vec3(M2));
}

#endif
