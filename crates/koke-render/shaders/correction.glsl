// SPDX-License-Identifier: GPL-3.0-or-later
// The 3D LUT of an output's correction (ADR-048; koke-color's `Lut3::apply`): binding 1 holds
// its n × n × n nodes in rows of n * n texels, red's steps fastest, then green's, a row for
// each of blue's.

layout(set = 0, binding = 1) uniform sampler2D correction;

vec3 correction_node(ivec3 at, int n) {
    return texelFetch(correction, ivec2(at.r + at.g * n, at.b), 0).rgb;
}

// What the LUT makes of the code values rgb, in [0, 1]: the tetrahedron of its cell that rgb
// lies in, from the cell's least corner a step along each axis, the one furthest along first.
vec3 corrected(vec3 rgb) {
    int n = textureSize(correction, 0).y;
    vec3 at = rgb * float(n - 1);
    ivec3 low = min(ivec3(at), ivec3(n - 2));
    vec3 f = at - vec3(low);
    ivec3 first;
    ivec3 last;
    if (f.r >= f.g) {
        first = f.r >= f.b ? ivec3(1, 0, 0) : ivec3(0, 0, 1);
        last = f.g >= f.b ? ivec3(0, 0, 1) : ivec3(0, 1, 0);
    } else {
        first = f.g >= f.b ? ivec3(0, 1, 0) : ivec3(0, 0, 1);
        last = f.r >= f.b ? ivec3(0, 0, 1) : ivec3(1, 0, 0);
    }
    float most = max(f.r, max(f.g, f.b));
    float least = min(f.r, min(f.g, f.b));
    float middle = f.r + f.g + f.b - most - least;
    return correction_node(low, n) * (1.0 - most)
        + correction_node(low + first, n) * (most - middle)
        + correction_node(low + ivec3(1) - last, n) * (middle - least)
        + correction_node(low + ivec3(1), n) * least;
}
