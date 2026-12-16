// SPDX-License-Identifier: GPL-3.0-or-later
// A shape by its signed distance, in the scene's own units (koke-render's `plan::SdfPush`
// and `reference::shapes`): a filled or bordered rounded rectangle and a line segment,
// covered at their edges by the screen-space distance to the edge; and the Gaussian shadow
// of a rounded rectangle, the square rectangle's exactly (erf) less what each corner rounds
// off (Gauss-Legendre over the arc), outside an optional cut-out; all of them within an
// optional clip, covered at its edge as the shapes are.
#version 450

layout(push_constant) uniform Plane {
    vec4 corner[4];
    vec4 drawn;
    vec4 color;     // premultiplied
    vec4 rect;      // the shape: left, top, right, bottom; a segment's ends x0, y0, x1, y1
    vec4 radii;     // its corner radii (fitted): top-left, top-right, bottom-right, bottom-left
    vec4 cut_rect;  // a shadow's cut-out
    vec4 cut_radii;
    float width;    // a border's or segment's width
    float sigma;    // a shadow's standard deviation
    uint kind;      // 0 fill, 1 border, 2 shadow, 3 segment
    uint cut;       // 1 if the shadow has a cut-out
    vec4 clip;      // where the shape is drawn at all (a cube's face); none if left > right
} pc;

layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;

const uint FILL = 0u;
const uint BORDER = 1u;
const uint SHADOW = 2u;
const uint SEGMENT = 3u;
// SHADOW_CORNER_SAMPLES (the nodes of a piece) and SHADOW_SAMPLE_REACH of reference::shapes.
const int CORNER_SAMPLES = 8;
const float CORNER_SKIP = 1e-4; // SHADOW_CORNER_SKIP
const float SAMPLE_REACH = 4.0;

vec3 rounded_rect(vec2 p, vec4 r, vec4 radii) {
    vec2 half_size = (r.zw - r.xy) * 0.5;
    vec2 q = p - (r.xy + half_size);
    float rad = q.x < 0.0 ? (q.y < 0.0 ? radii.x : radii.w) : (q.y < 0.0 ? radii.y : radii.z);
    vec2 s = vec2(q.x < 0.0 ? -1.0 : 1.0, q.y < 0.0 ? -1.0 : 1.0);
    vec2 k = abs(q) - half_size + rad;
    if (k.x > 0.0 && k.y > 0.0) {
        float len = length(k);
        return vec3(len - rad, k / len * s);
    }
    return k.x > k.y ? vec3(k.x - rad, s.x, 0.0) : vec3(k.y - rad, 0.0, s.y);
}

vec3 segment(vec2 p, vec2 a, vec2 b, float width) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float len2 = dot(ba, ba);
    float h = len2 > 0.0 ? clamp(dot(pa, ba) / len2, 0.0, 1.0) : 0.0;
    vec2 v = pa - ba * h;
    float len = length(v);
    return vec3(len - width * 0.5, len > 0.0 ? v / len : vec2(0.0));
}

vec3 border(vec2 p) {
    vec3 outer = rounded_rect(p, pc.rect, pc.radii);
    vec4 inner_rect = pc.rect + vec4(pc.width, pc.width, -pc.width, -pc.width);
    if (inner_rect.z <= inner_rect.x || inner_rect.w <= inner_rect.y) {
        return outer;
    }
    vec3 inner = rounded_rect(p, inner_rect, max(pc.radii - pc.width, 0.0));
    return outer.x >= -inner.x ? outer : vec3(-inner.x, -inner.yz);
}

float coverage(vec3 d) {
    vec2 g = d.yz;
    float s = length(vec2(dot(g, dFdx(v_local)), dot(g, dFdy(v_local))));
    return clamp(0.5 - d.x / max(s, 1e-9), 0.0, 1.0);
}

// Abramowitz and Stegun 7.1.26.
float erf_as(float x) {
    float a = abs(x);
    float t = 1.0 / (1.0 + 0.3275911 * a);
    float poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
        + 0.254829592) * t;
    return sign(x) * (1.0 - poly * exp(-a * a));
}

float phi(float z) {
    return 0.5 + 0.5 * erf_as(z * 0.70710678118654752);
}

// Eight-point Gauss-Legendre on [-1, 1]: the positive nodes (each also negative) and their
// weights.
const float GL_X[4] = float[4](0.1834346424956498, 0.5255324099163290, 0.7966664774136267,
    0.9602898564975363);
const float GL_W[4] = float[4](0.3626837833783620, 0.3137066458778873, 0.2223810344533745,
    0.1012285362903763);
// Four-point Gauss-Legendre, for a corner no larger than the blur.
const float GL4_X[2] = float[2](0.3399810435848563, 0.8611363115940526);
const float GL4_W[2] = float[2](0.6521451548625461, 0.3478548451374539);
const int MAX_PIECES = 4; // MAX_CORNER_PIECES of reference::shapes
const float HALF_PI = 1.5707963267948966;

// The shadow at q (relative to the center of a rectangle of half size half_size) of what its
// corner of radius r at side (each -1 or 1) rounds off: each corner row's strip between the
// edge and the arc, blurred across exactly and down by Gauss-Legendre over the arc's angle
// (four nodes for a corner no larger than the blur, else eight on each piece;
// reference::shapes::corner_deficit).
float corner_deficit(vec2 q, vec2 half_size, float r, vec2 side, float sigma) {
    if (r <= 0.0) {
        return 0.0;
    }
    float reach = SAMPLE_REACH * sigma;
    float edge_x = side.x * half_size.x;
    float inner_x = side.x * (half_size.x - r);
    if (q.x < min(edge_x, inner_x) - reach || q.x > max(edge_x, inner_x) + reach) {
        return 0.0;
    }
    float inner_y = side.y * (half_size.y - r);
    float edge_y = side.y * half_size.y;
    float dx = max(max(min(edge_x, inner_x) - q.x, q.x - max(edge_x, inner_x)), 0.0);
    float dy = max(max(min(edge_y, inner_y) - q.y, q.y - max(edge_y, inner_y)), 0.0);
    float area = r * r * (1.0 - 0.78539816339744831);
    float most = area / (6.2831853071795865 * sigma * sigma)
        * exp(-(dx * dx + dy * dy) / (2.0 * sigma * sigma));
    if (most < CORNER_SKIP) {
        return 0.0;
    }
    float near_s = clamp((q.y - reach - inner_y) * side.y / r, 0.0, 1.0);
    float far_s = clamp((q.y + reach - inner_y) * side.y / r, 0.0, 1.0);
    float a0 = asin(side.y > 0.0 ? near_s : far_s);
    float a1 = asin(side.y > 0.0 ? far_s : near_s);
    float past = clamp((q.x + side.x * reach - inner_x) * side.x / r, -1.0, 1.0);
    a0 = max(a0, min(acos(past), HALF_PI));
    if (a1 <= a0) {
        return 0.0;
    }
    float pieces = clamp(ceil(r / (3.0 * sigma)), 1.0, float(MAX_PIECES));
    float width = (a1 - a0) / pieces;
    float at_edge = phi((q.x - edge_x) / sigma);
    bool soft = r <= sigma;
    int nodes = soft ? 4 : CORNER_SAMPLES;
    float weight = 0.0;
    float weighted = 0.0;
    for (int k = 0; k < MAX_PIECES; k++) {
        if (float(k) >= pieces) {
            break;
        }
        float mid = a0 + (float(k) + 0.5) * width;
        float half_width = 0.5 * width;
        for (int n = 0; n < CORNER_SAMPLES; n++) {
            if (n >= nodes) {
                break;
            }
            float x = soft ? GL4_X[n >> 1] : GL_X[n >> 1];
            float node = (n & 1) == 0 ? -x : x;
            float a = mid + half_width * node;
            float da = half_width * (soft ? GL4_W[n >> 1] : GL_W[n >> 1]);
            float y = inner_y + side.y * r * sin(a);
            float inset = r * (1.0 - cos(a));
            float z = (q.y - y) / sigma;
            float g = exp(-0.5 * z * z) / (sigma * 2.5066282746310002) * (r * cos(a) * da);
            weight += g;
            weighted += g * phi((q.x - edge_x + side.x * inset) / sigma);
        }
    }
    return -side.x * (at_edge * weight - weighted);
}

float shadow(vec2 p) {
    float sigma = pc.sigma;
    vec2 half_size = (pc.rect.zw - pc.rect.xy) * 0.5;
    vec2 q = p - (pc.rect.xy + half_size);
    float square = (phi((q.x + half_size.x) / sigma) - phi((q.x - half_size.x) / sigma))
        * (phi((q.y + half_size.y) / sigma) - phi((q.y - half_size.y) / sigma));
    float value = square
        - corner_deficit(q, half_size, pc.radii.x, vec2(-1.0, -1.0), sigma)
        - corner_deficit(q, half_size, pc.radii.y, vec2(1.0, -1.0), sigma)
        - corner_deficit(q, half_size, pc.radii.z, vec2(1.0, 1.0), sigma)
        - corner_deficit(q, half_size, pc.radii.w, vec2(-1.0, 1.0), sigma);
    return clamp(value, 0.0, 1.0);
}

void main() {
    float alpha;
    if (pc.kind == FILL) {
        alpha = coverage(rounded_rect(v_local, pc.rect, pc.radii));
    } else if (pc.kind == BORDER) {
        alpha = coverage(border(v_local));
    } else if (pc.kind == SHADOW) {
        float outside = pc.cut == 1u
            ? 1.0 - coverage(rounded_rect(v_local, pc.cut_rect, pc.cut_radii))
            : 1.0;
        // Inside the cut-out the shadow is not evaluated (most of a window's pixels).
        alpha = outside > 0.0 ? shadow(v_local) * outside : 0.0;
    } else {
        alpha = coverage(segment(v_local, pc.rect.xy, pc.rect.zw, pc.width));
    }
    if (pc.clip.z >= pc.clip.x) {
        alpha *= coverage(rounded_rect(v_local, pc.clip, vec4(0.0)));
    }
    o = pc.color * alpha;
}
