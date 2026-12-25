// SPDX-License-Identifier: GPL-3.0-or-later
// A color-managed texture (koke-render's `plan::Push::TextureColor`; ADR-029 decision 24):
// its samples decoded into the blend space (decode.glsl), adapted to the output
// (tonemap.glsl), then times the color (the window's opacity) as texture.frag's. The block is
// quad.vert's and from byte 64 the decode's (`plan::color::DecodePush`). A YCbCr texture's
// Y plane is binding 0 and its CbCr plane binding 1, sampled at the chroma coordinates of
// the luma ones; an RGB texture is bound to both and binding 1 is not read. The decode of a
// window's layer is the identity's, and only the adaptation changes it.
#version 450
#extension GL_GOOGLE_include_directive : require

layout(push_constant) uniform Quad {
    vec4 dst;
    vec4 color;
    vec2 uv_origin;
    vec2 uv_s;
    vec2 uv_t;
    uint picture_rows; // zero for an unpadded image
    vec4 rows[3];  // the matrix to BT.709 in xyz, the function's p0, p1, p2 in w
    ivec4 kinds;   // the function, α's form, the YUV row (0: RGB), the adaptation's flags
    vec4 levels;   // the scale s, the limit Lt, the knee k, the decode's range (0: none)
    vec4 chroma;   // the chroma coordinates of the luma ones: scale (xy), offset (zw)
} pc;

layout(set = 0, binding = 0) uniform sampler2D tex;
layout(set = 0, binding = 1) uniform sampler2D cbcr;

#include "decode.glsl"

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o;

void main() {
    vec2 uv = v_uv;
    vec2 chroma_uv = pc.chroma.xy * v_uv + pc.chroma.zw;
    // LINEAR filtering must stop at the last visible texel of each
    // plane. The sampler clamps at the allocation edge, past the crop.
    if (pc.picture_rows != 0u) {
        uv.y = min(uv.y, (float(pc.picture_rows) - 0.5) / float(textureSize(tex, 0).y));
        chroma_uv.y = min(chroma_uv.y, (float((pc.picture_rows + 1u) / 2u) - 0.5)
            / float(textureSize(cbcr, 0).y));
    }
    vec4 c = texture(tex, uv);
    vec2 chroma = vec2(0.0);
    if (pc.kinds.z > 0) {
        chroma = texture(cbcr, chroma_uv).rg;
    }
    o = decode_and_adapt(c, chroma, pc.rows, pc.kinds, pc.levels) * pc.color;
}
