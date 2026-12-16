// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// Geometry::Grid: vertex i is corner i % 6 of cell i / 6 (row-major cells), the corners in
// the order of koke_gpu::Geometry::grid_point. The grid spans dst (0..1 of the target).
layout(push_constant) uniform PC { vec4 dst; vec4 uv; vec4 color; uvec4 grid; } pc;
const uvec2 CORNERS[6] = uvec2[](uvec2(0, 0), uvec2(1, 0), uvec2(0, 1), uvec2(0, 1), uvec2(1, 0), uvec2(1, 1));
void main() {
    uint vertex = uint(gl_VertexIndex);
    uint cell = vertex / 6u;
    uvec2 point = uvec2(cell % pc.grid.x, cell / pc.grid.x) + CORNERS[vertex % 6u];
    vec2 t = vec2(point) / vec2(pc.grid.xy);
    gl_Position = vec4(mix(pc.dst.xy, pc.dst.zw, t) * 2.0 - 1.0, 0.0, 1.0);
}
