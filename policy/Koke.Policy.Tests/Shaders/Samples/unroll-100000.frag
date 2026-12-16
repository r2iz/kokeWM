// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// P0-2's sample: 100,000 iterations of an [[unroll]] loop, which `glslc -O` once took to 46 GB.
// The SDK's helper compiles at -O0, which leaves the loop for kokeWM's checker (its unrolling
// runs under the checker's limits: UNROLL_BUDGET).
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "koke/plane.glsl"

void main() {
    float acc = v_local.x;
    [[unroll]] for (int i = 0; i < 100000; i++) {
        acc = fma(acc, 1.0001, sin(acc + float(i)));
    }
    koke_out = vec4(acc, 0.0, 0.0, 1.0);
}
