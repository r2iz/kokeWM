// SPDX-License-Identifier: GPL-3.0-or-later
// ABI v1 draft, HLSL form (P0-2 spike). glslang's HLSL front end.
struct KokePush {
    float4 corner[4]; float4 drawn; float4 plane; float4 radii; float4 tint;
    float2 uv_origin; float2 uv_s; float2 uv_t;
    float4 koke_tpsx; float4 koke_size; float4 p[4];
};
[[vk::push_constant]] ConstantBuffer<KokePush> pc;
struct KokeIn { float2 local; float2 st; float2 uv; };
