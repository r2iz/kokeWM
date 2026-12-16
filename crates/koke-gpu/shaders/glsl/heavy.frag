// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// A bounded busy loop per fragment: the "heavy pass" of the second device before it reads a
// dmabuf. Each fragment runs a dependent integer hash chain of min(iterations, MAX_ITERATIONS)
// steps, so the pass never runs long enough to trip the kernel's preemption timeout.
layout(push_constant) uniform PC { uint iterations; } pc;
layout(location = 0) out vec4 o;
const uint MAX_ITERATIONS = 1u << 21;
void main() {
    uint h = uint(gl_FragCoord.x) * 73856093u ^ uint(gl_FragCoord.y);
    uint n = min(pc.iterations, MAX_ITERATIONS);
    for (uint i = 0u; i < n; ++i) {
        h = h * 1664525u + 1013904223u;
        h ^= h >> 13;
    }
    o = vec4(float(h & 255u) / 255.0, 0.0, 0.0, 1.0);
}
