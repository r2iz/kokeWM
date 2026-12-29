// SPDX-License-Identifier: GPL-3.0-or-later
// A rounded rectangle filled by an image (koke-render's `ops::Paint::Image`,
// `plan::aero::PaintPush`, `reference::paint`), covered at its edges as an SDF fill's and
// within an optional clip: the image's copy is stretched over `data[0]`, repeated when it
// tiles and else covered at the copy's edge, its sample (kept half a texel inside the
// sampled rectangle) times the tint, NaN and ±Inf read as 0. An image fixed to the target
// (`meta.w`) lies in the target's units: it is read where the shape's map (`data[4..6]`, a
// row a word) puts the shape's point, so it stays while the map moves the shape. Over black
// (`meta.y`) the shape is opaque, whatever the image shows there.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "plane_edge.glsl"
#include "sanitize.glsl"

layout(push_constant) uniform Paint {
    vec4 corner[4];
    vec4 drawn;
    vec4 rect;
    vec4 radii;
    vec4 clip;
    uvec4 meta;     // 2 (an image), black lies under it, it tiles, it is fixed to the target
    uvec4 data[7];
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

vec4 floats(uvec4 v) {
    return uintBitsToFloat(v);
}

vec4 image(vec2 p) {
    vec4 copy = floats(pc.data[0]);
    vec4 tint = floats(pc.data[1]);
    vec4 uv0 = floats(pc.data[2]);
    vec2 uv_t = floats(pc.data[3]).xy;
    vec2 f = (p - copy.xy) / (copy.zw - copy.xy);
    float edge = 1.0;
    if (pc.meta.z == 1u) {
        f = fract(f);
    } else {
        edge = coverage(rounded_rect(p, copy, vec4(0.0)), p);
        f = clamp(f, 0.0, 1.0);
    }
    vec2 uv = uv0.xy + f.x * uv0.zw + f.y * uv_t;
    uv = within_sampled(uv, uv0.xy, uv0.zw, uv_t, textureSize(tex, 0));
    return sanitized(texture(tex, uv)) * tint * edge;
}

// Where the shape's map puts `p`, a point of the shape's units.
vec2 on_target(vec2 p) {
    vec3 q = vec3(p, 1.0);
    vec3 m = vec3(dot(floats(pc.data[4]).xyz, q), dot(floats(pc.data[5]).xyz, q),
                  dot(floats(pc.data[6]).xyz, q));
    return m.xy / m.z;
}

void main() {
    float alpha = coverage(rounded_rect(v_local, pc.rect, pc.radii), v_local);
    if (pc.clip.z >= pc.clip.x) {
        alpha *= coverage(rounded_rect(v_local, pc.clip, vec4(0.0)), v_local);
    }
    vec2 at = pc.meta.w == 1u ? on_target(v_local) : v_local;
    vec4 color = image(at);
    if (pc.meta.y == 1u) {
        color.a = 1.0;
    }
    o = color * alpha;
}
