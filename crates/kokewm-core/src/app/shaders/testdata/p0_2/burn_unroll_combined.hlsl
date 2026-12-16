// SPDX-License-Identifier: GPL-3.0-or-later
#include "koke_effect.hlsli"
[[vk::combinedImageSampler]][[vk::binding(0, 0)]] Texture2D<float4> koke_window_t;
[[vk::combinedImageSampler]][[vk::binding(0, 0)]] SamplerState koke_window_s;
float4 koke_effect(KokeIn k) {
    float4 acc = 0;
    [unroll] for (int i = 0; i < 8; ++i) {
        acc += koke_window_t.Sample(koke_window_s, k.uv + float(i) * pc.p[0].xy);
    }
    return acc * 0.125;
}
float4 main([[vk::location(0)]] float2 v_local : TEXCOORD0) : SV_Target0 {
    float2 st = saturate((v_local - pc.plane.xy) / (pc.plane.zw - pc.plane.xy));
    KokeIn k;
    k.local = v_local;
    k.st = st;
    k.uv = pc.uv_origin + st.x * pc.uv_s + st.y * pc.uv_t;
    return koke_effect(k) * pc.tint;
}
