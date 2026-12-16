// SPDX-License-Identifier: GPL-3.0-or-later
// The bounded loop of koke-render's `hang::BoundedLoop` (feature s7-hang; the S7 acceptance
// run's GPU hang, m3-plan 7.2): each fragment runs a dependent integer hash chain of
// min(iterations, MAX_ITERATIONS) steps, as delay.frag does, without delay.frag's per-frame
// cap. The bound makes every pass end by itself, even when no GPU reset comes: at the A770's
// measured rate (about 20 400 iterations a millisecond on 64x64 pixels) MAX_ITERATIONS is
// about 26 s. The hash is written, so that the loop cannot be optimized away. The push
// constants are koke-render's `plan::Push::Delay` (one uint).
#version 450

layout(push_constant) uniform BoundedLoop {
    uint iterations;
} pc;

layout(location = 0) out vec4 o;

const uint MAX_ITERATIONS = 1u << 29;

void main() {
    uint h = uint(gl_FragCoord.x) * 73856093u ^ uint(gl_FragCoord.y);
    uint n = min(pc.iterations, MAX_ITERATIONS);
    for (uint i = 0u; i < n; ++i) {
        h = h * 1664525u + 1013904223u;
        h ^= h >> 13;
    }
    o = vec4(float(h & 0xffu) / 255.0);
}
