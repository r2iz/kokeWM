// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
// SDR encode (ADR-004 draft): the scene holds BT.709 signed-gamma-2.2 values with 1.0 = reference
// white. For an SDR BT.709 gamma 2.2 target, decode and encode cancel: only the NaN scrub and the
// clamp remain. flags.x != 0 writes alpha = 1 (X formats).
layout(push_constant) uniform PC { vec4 dst; vec4 uv; vec4 flags; } pc;
layout(set = 0, binding = 0) uniform sampler2D scene;
layout(location = 0) out vec4 o;
void main() {
    vec4 c = texelFetch(scene, ivec2(gl_FragCoord.xy), 0);
    c = mix(c, vec4(0.0), isnan(c));
    o = clamp(c, 0.0, 1.0);
    if (pc.flags.x != 0.0) {
        o.a = 1.0;
    }
}
