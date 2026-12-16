// SPDX-License-Identifier: GPL-3.0-or-later
// Keeps the GPU busy for koke-render's `FrameRecorder::delay`: each fragment runs a dependent
// integer hash chain of min(iterations, MAX_ITERATIONS) steps. The result is written as a
// zero whose sign comes from the hash, so the loop cannot be optimized away; premultiplied
// over, a transparent zero leaves the scene as it is (a zero may change its sign). The cap
// keeps a pass far below the kernel's preemption timeout. The push constants are
// koke-render's `plan::Push::Delay`.
#version 450

layout(push_constant) uniform Delay {
    uint iterations;
} pc;

layout(location = 0) out vec4 o;

const uint MAX_ITERATIONS = 1u << 21;

void main() {
    uint h = uint(gl_FragCoord.x) * 73856093u ^ uint(gl_FragCoord.y);
    uint n = min(pc.iterations, MAX_ITERATIONS);
    for (uint i = 0u; i < n; ++i) {
        h = h * 1664525u + 1013904223u;
        h ^= h >> 13;
    }
    o = vec4(uintBitsToFloat(h & 0x80000000u));
}
