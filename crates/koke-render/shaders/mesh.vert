// SPDX-License-Identifier: GPL-3.0-or-later
// A plane drawn on a bent surface without vertex buffers (koke-gpu's Geometry::Grid): the
// grid of `cells` x `cells` cells over the unit square of the surface's parameters, two
// triangles to a cell, each vertex the surface's point there. The vertices on the grid's
// boundary reach `margin` pixels past it, away from their inner neighbor, their parameters
// with them, so that plane.frag covers the pixels along the edge as a plane's. The surface is
// a bicubic Bézier patch of 16 control points (wobbly), or a rectangle squeezed into another
// (squeezimize) over a part of its parameters and mapped onto the framebuffer. Its block extends the block of plane.frag, whose fragment stage it shares
// (koke-render's `ops::MeshSurface`, which computes the same in f64, and `plan::MeshPush`).
#version 450

layout(push_constant) uniform Mesh {
    vec4 points_a[4]; // control points 0-7 as (x, y) pairs; a squeeze's from and to rects,
                      // then its part of the parameters (u0, v0, u1, v1)
    vec4 ndc;         // framebuffer pixels to clip: x * ndc.x + ndc.z, y * ndc.y + ndc.w
    vec4 plane;       // plane.frag's: the plane in its units (0, 0, width, height)
    vec4 radii;
    vec4 tint;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    vec4 points_b[4]; // control points 8-15; a squeeze's map onto the framebuffer, as the
                      // rows (a, b, tx, top) and (c, d, ty, 0); top: 1 if its top rows go
                      // first, 0 if its bottom ones do (not worked out here: in floats the
                      // target may come out on the other side of the window's middle)
    uint kind;        // 0: the Bézier patch, 1: the squeeze
    float t;          // the squeeze's progress, in [0, 1]
    float margin;     // pixels the boundary vertices reach past the surface
    uint cells;       // the grid's cells across and down
} pc;

layout(location = 0) out vec2 v_local;

const uint BEZIER = 0u;

// The corners of a cell in vertex order (koke-gpu's Geometry::grid_point).
const uvec2 CORNERS[6] = uvec2[6](
    uvec2(0u, 0u), uvec2(1u, 0u), uvec2(0u, 1u), uvec2(0u, 1u), uvec2(1u, 0u), uvec2(1u, 1u));

vec2 control(uint k) {
    vec4 pair = k < 8u ? pc.points_a[k / 2u] : pc.points_b[(k - 8u) / 2u];
    return (k % 2u) == 0u ? pair.xy : pair.zw;
}

vec4 bernstein(float x) {
    float y = 1.0 - x;
    return vec4(y * y * y, 3.0 * x * y * y, 3.0 * x * x * y, x * x * x);
}

vec2 bezier(vec2 uv) {
    vec4 bu = bernstein(uv.x);
    vec4 bv = bernstein(uv.y);
    vec2 p = vec2(0.0);
    for (uint j = 0u; j < 4u; j++) {
        vec2 row = vec2(0.0);
        for (uint i = 0u; i < 4u; i++) {
            row += bu[i] * control(4u * j + i);
        }
        p += bv[j] * row;
    }
    return p;
}

float smooth01(float x) {
    return x * x * (3.0 - 2.0 * x);
}

// The rows nearer the target narrow to its width, then move into it, first: in the
// squeeze's own space, over its part of the parameters, then mapped onto the framebuffer.
vec2 squeeze(vec2 st) {
    vec4 from = pc.points_a[0];
    vec4 to = pc.points_a[1];
    vec4 part = pc.points_a[2];
    vec2 uv = mix(part.xy, part.zw, st);
    // Past the unit square a row leads no further than the edge (CP-M4-4 R1-2).
    float lead = clamp(pc.points_b[0].w == 0.0 ? uv.y : 1.0 - uv.y, 0.0, 1.0);
    float p = clamp(2.0 * pc.t - (1.0 - lead), 0.0, 1.0);
    float across = smooth01(min(1.6 * p, 1.0));
    float down = smooth01(clamp(1.25 * p - 0.25, 0.0, 1.0));
    float left = mix(from.x, to.x, across);
    float right = mix(from.z, to.z, across);
    float y0 = mix(from.y, from.w, uv.y);
    float y1 = mix(to.y, to.w, uv.y);
    vec3 q = vec3(mix(left, right, uv.x), mix(y0, y1, down), 1.0);
    return vec2(dot(pc.points_b[0].xyz, q), dot(pc.points_b[1].xyz, q));
}

vec2 surface(vec2 uv) {
    return pc.kind == BEZIER ? bezier(uv) : squeeze(uv);
}

void main() {
    uint index = uint(gl_VertexIndex);
    uint cell = index / 6u;
    uvec2 g = uvec2(cell % pc.cells, cell / pc.cells) + CORNERS[index % 6u];
    float n = float(pc.cells);
    vec2 uv = vec2(g) / n;
    vec2 p = surface(uv);
    vec2 at = p;
    vec2 local = uv;
    for (int axis = 0; axis < 2; axis++) {
        uint gi = g[axis];
        if (gi != 0u && gi != pc.cells) {
            continue;
        }
        float step = gi == 0u ? 1.0 / n : -1.0 / n;
        vec2 next = uv;
        next[axis] += step;
        vec2 d = p - surface(next);
        float len = length(d);
        if (len > 1e-6) {
            at += d / len * pc.margin;
            local[axis] -= step * pc.margin / len;
        }
    }
    v_local = mix(pc.plane.xy, pc.plane.zw, local);
    gl_Position = vec4(at * pc.ndc.xy + pc.ndc.zw, 0.0, 1.0);
}
