#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Golden values of koke-color's tests, computed independently of the crate.

Run `python3 crates/koke-color/tests/goldens.py`; the tests in `goldens.rs` hold its output.
Everything is computed with Python's `decimal` at 50 digits, straight from the published
definitions, sharing no code with the crate:
  - PQ: SMPTE ST 2084 (= ITU-R BT.2100 table 4), its rational constants m1, m2, c1, c2, c3.
  - Primaries: ITU-R BT.709 and BT.2020 chromaticities, both with the D65 white
    (0.3127, 0.3290); RGB -> XYZ from the primaries' xy (SMPTE RP 177).
  - Signed gamma 2.2: sign(x)|x|^2.2 (ADR-004 decision 1).
  - The HDR10 encode of kokeWM's plan (m1b-plan.md 3, 6.2): blend -> signed gamma 2.2
    decode -> BT.709 -> BT.2020 -> x reference white / 10000 -> clamp [0, 1] -> PQ.
  - ICtCp: ITU-R BT.2100 (LMS from BT.2020, PQ, the I/Ct/Cp matrix); dE_ITP: ITU-R BT.2124.
    The hue angle is atan2(Cp, Ct) in degrees (math.atan2 on the 50-digit values).
  - M5b's surface transfer functions (K1), from the normative appendix of
    color-management-v1 (appendix.md; docs/research/m5b-cm-appendix.md AP-4 to AP-16):
    gamma22 and ext_linear L = (L_W - L_B) O + L_B, compound_power_2_4 IEC 61966-2-1's
    piecewise function, st2084_pq L = 10000 O + L_B, bt1886 L = a max(E + b, 0)^2.4 (ITU-R
    BT.1886), and the relative value rel = (L - L_B) / (L_ref - L_B) (ADR-029 decision 5).
  - Named primaries (K2): Display P3 (SMPTE EG 432-1) and DCI-P3 (SMPTE RP 431-2), and the
    Bradford chromatic adaptation (Lam 1985's cone matrix, von Kries scaling in its space).
  - Headroom (K3): (content peak - L_B) / (L_ref - L_B) (m5b-tables 4.5.3, reading B).
  - The surface decode (K4; ADR-029 decision 9): YCbCr (H.273) -> alpha by its mode
    (electrical rel(rgb / a), optical rel(rgb) / a, straight rel(rgb)) -> to BT.709 ->
    signed gamma 2.2 -> times a.
  - The adaptation (K5; ADR-029 decisions 10, 11): the closed-form curve
    T(m) = k + h (m - k) / (h + m - k) above k = 0.8 Lt (h = Lt - k) on BT.2020's linear
    maxRGB, its ratio on every channel, then the gamut map of the target's primaries: Y <= 0
    black, Y >= Lt white, else toward (Y, Y, Y) by the least move into [0, Lt].
  - BT.2390's EETF (section 5.4.1) for the comparison, written from memory (no copy of the
    report here; m5b-tables 4.6.2).
  - FP16 rounding (IEEE 754 binary16, round to nearest even) by Python's struct format 'e'.
  - ColorChecker's 24 patches as the widely quoted sRGB codes, remembered (not checked
    against X-Rite's data; no network): natural colors for a regression guard, not a
    standard.
"""
import struct
import math
from decimal import Decimal as D, getcontext

getcontext().prec = 50

M1 = D(2610) / D(16384)
M2 = D(2523) / D(4096) * D(128)
C1 = D(3424) / D(4096)
C2 = D(2413) / D(4096) * D(32)
C3 = D(2392) / D(4096) * D(32)


def pq_encode(y):
    """ST 2084 inverse EOTF: normalized luminance (1 = 10000 cd/m2) -> code in [0, 1]."""
    y = min(max(y, D(0)), D(1))
    ym = y**M1 if y > 0 else D(0)
    return ((C1 + C2 * ym) / (1 + C3 * ym)) ** M2


def pq_decode(n):
    """ST 2084 EOTF: code in [0, 1] -> normalized luminance."""
    p = n ** (1 / M2)
    num = max(p - C1, D(0))
    return (num / (C2 - C3 * p)) ** (1 / M1) if num > 0 else D(0)


def gamma22_decode(x):
    return (abs(x) ** D("2.2")).copy_sign(x) if x != 0 else D(0)


def solve3(a, b):
    """Solves a x = b (3x3) by Cramer's rule."""
    def det(m):
        return (m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
                - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
                + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]))
    d = det(a)
    out = []
    for i in range(3):
        m = [row[:] for row in a]
        for r in range(3):
            m[r][i] = b[r]
        out.append(det(m) / d)
    return out


def inverse(a):
    cols = [solve3(a, [D(int(r == c)) for r in range(3)]) for c in range(3)]
    return [[cols[c][r] for c in range(3)] for r in range(3)]


def mul(a, b):
    return [[sum(a[r][k] * b[k][c] for k in range(3)) for c in range(3)] for r in range(3)]


def apply(m, v):
    return [sum(m[r][k] * v[k] for k in range(3)) for r in range(3)]


def rgb_to_xyz(prim):
    (xr, yr), (xg, yg), (xb, yb), (xw, yw) = [(D(x), D(y)) for x, y in prim]
    p = [[xr / yr, xg / yg, xb / yb],
         [D(1), D(1), D(1)],
         [(1 - xr - yr) / yr, (1 - xg - yg) / yg, (1 - xb - yb) / yb]]
    w = [xw / yw, D(1), (1 - xw - yw) / yw]
    s = solve3(p, w)
    return [[p[r][c] * s[c] for c in range(3)] for r in range(3)]


D65 = ("0.3127", "0.3290")
BT709 = [("0.640", "0.330"), ("0.300", "0.600"), ("0.150", "0.060"), D65]
BT2020 = [("0.708", "0.292"), ("0.170", "0.797"), ("0.131", "0.046"), D65]
M709_2020 = mul(inverse(rgb_to_xyz(BT2020)), rgb_to_xyz(BT709))
M2020_709 = inverse(M709_2020)


def hdr10_encode(blend, reference_white):
    lin = apply(M709_2020, [gamma22_decode(D(x)) for x in blend])
    return [pq_encode(v * D(reference_white) / D(10000)) for v in lin]


LMS = [[D(1688), D(2146), D(262)], [D(683), D(2951), D(462)], [D(99), D(309), D(3688)]]
ICTCP = [[D(2048), D(2048), D(0)], [D(6610), D(-13613), D(7003)], [D(17933), D(-17390), D(-543)]]


def ictcp(nits2020):
    lms = [v / D(4096) for v in apply(LMS, [D(x) / D(10000) for x in nits2020])]
    lms_ = [pq_encode(v) for v in lms]
    return [v / D(4096) for v in apply(ICTCP, lms_)]


def delta_e_itp(a, b):
    di, dt, dp = a[0] - b[0], (a[1] - b[1]) / 2, a[2] - b[2]
    return D(720) * (di * di + dt * dt + dp * dp).sqrt()


def hue(c):
    return math.degrees(math.atan2(float(c[2]), float(c[1])))


def f(x):
    """The f64 nearest to x, in the shortest form that reads back as it."""
    return repr(float(x))


print("// PQ encode of L cd/m2 (normalized L / 10000)")
for nits in ["0", "0.1", "1", "100", "203", "1000", "10000"]:
    print(f"({nits}, {f(pq_encode(D(nits) / D(10000)))}),")
print("// PQ decode of codes")
for code in ["0.25", "0.5", "0.75"]:
    print(f"({code}, {f(pq_decode(D(code)))}),")
print("// BT.709 -> BT.2020")
for row in M709_2020:
    print("[" + ", ".join(f(v) for v in row) + "],")
print("// BT.2020 -> BT.709")
for row in M2020_709:
    print("[" + ", ".join(f(v) for v in row) + "],")
print("// signed gamma 2.2 decode")
for x in ["-2", "-0.5", "0.5", "1.5"]:
    print(f"({x}, {f(gamma22_decode(D(x)))}),")
print("// HDR10 encode, reference white 203")
for blend in [["1", "1", "1"], ["0", "0", "0"], ["1", "0", "0"], ["0", "1", "0"], ["0", "0", "1"],
              ["-0.25", "0.5", "2"], ["5", "5", "5"]]:
    print(f"([{', '.join(blend)}], [{', '.join(f(v) for v in hdr10_encode(blend, 203))}]),")
print("// ICtCp of BT.2020 linear cd/m2, hue in degrees")
colors = [["100", "100", "100"], ["1000", "0", "0"], ["0", "1000", "0"], ["50", "20", "5"]]
for c in colors:
    v = ictcp(c)
    print(f"([{', '.join(c)}], [{', '.join(f(x) for x in v)}], {f(hue(v))}),")
print("// dE_ITP")
for a, b in [(colors[0], colors[3]), (colors[1], colors[2])]:
    print(f"([{', '.join(a)}], [{', '.join(b)}], {f(delta_e_itp(ictcp(a), ictcp(b)))}),")


# M5b K1: the surface transfer functions of color-management-v1's appendix.
GAMMA22 = D("2.2")


def gamma22_light(e, lb, lw):
    """gamma22 (signed beyond [0, 1], kokeWM's choice): L = (L_W - L_B) O + L_B."""
    return (lw - lb) * gamma22_decode(e) + lb


def compound(e):
    """IEC 61966-2-1's piecewise decode, on [0, 1] (clamped first)."""
    e = min(max(e, D(0)), D(1))
    if e < D("0.04045"):
        return e / D("12.92")
    return ((e + D("0.055")) / D("1.055")) ** D("2.4")


def compound_inverse(o):
    o = min(max(o, D(0)), D(1))
    if o <= D("0.0031308"):
        return o * D("12.92")
    return D("1.055") * o ** (1 / D("2.4")) - D("0.055")


def bt1886_ab(lb, lw):
    g = 1 / D("2.4")
    span = lw**g - lb**g
    return span ** D("2.4"), lb**g / span


def bt1886_light(e, lb, lw):
    a, b = bt1886_ab(lb, lw)
    base = max(e + b, D(0))
    return a * base ** D("2.4") if base > 0 else D(0)


def pq_light(e, lb):
    return D(10000) * pq_decode(min(max(e, D(0)), D(1))) + lb


def rel(light, lb, ref):
    return (light - lb) / (ref - lb)


print("// M5b K1: bt1886 (L_B, L_W) -> (a, b)")
for lb, lw in [("0.01", "100"), ("0.1", "200")]:
    a, b = bt1886_ab(D(lb), D(lw))
    print(f"(({lb}, {lw}), ({f(a)}, {f(b)})),")
print("// M5b K1: bt1886 (L_B, L_W, ref): E -> (L, rel)")
for (lb, lw, ref), es in [(("0.01", "100", "100"), ["0", "0.5", "1", "-0.01", "-0.1", "1.1"]),
                          (("0.1", "200", "200"), ["0", "0.5", "1"])]:
    for e in es:
        light = bt1886_light(D(e), D(lb), D(lw))
        print(f"(({lb}, {lw}, {ref}), {e}, {f(light)}, {f(rel(light, D(lb), D(ref)))}),")
print("// M5b K1: compound_power_2_4: E -> O")
for e in ["0", "0.04", "0.04045", "0.0405", "0.5", "1"]:
    print(f"({e}, {f(compound(D(e)))}),")
print("// M5b K1: compound_power_2_4 inverse: O -> E")
for o in ["0.0031308", "0.21404114048223255", "0.5"]:
    print(f"({o}, {f(compound_inverse(D(o)))}),")
print("// M5b K1: gamma22 (L_B, L_W, ref): E -> (L, rel)")
for (lb, lw, ref), es in [(("0.2", "80", "80"), ["0", "0.5", "1", "-0.5", "1.5"]),
                          (("0.2", "400", "200"), ["0", "0.5", "1"])]:
    for e in es:
        light = gamma22_light(D(e), D(lb), D(lw))
        print(f"(({lb}, {lw}, {ref}), {e}, {f(light)}, {f(rel(light, D(lb), D(ref)))}),")
# The signal of the reference white under set_luminances(0.2, 400, 200): O = (200 - 0.2) / 399.8.
o_ref = (D(200) - D("0.2")) / (D(400) - D("0.2"))
print(f"// M5b K1: gamma22 (0.2, 400, 200): the reference white's signal {f(o_ref ** (1 / GAMMA22))}")
print("// M5b K1: ext_linear (L_B, L_W, ref): E -> (L, rel)")
for (lb, lw, ref), es in [(("0.2", "80", "80"), ["-0.5", "0", "1", "2"]),
                          (("0", "80", "203"), ["-0.5", "1", "2.5375", "125"])]:
    for e in es:
        light = (D(lw) - D(lb)) * D(e) + D(lb)
        print(f"(({lb}, {lw}, {ref}), {e}, {f(light)}, {f(rel(light, D(lb), D(ref)))}),")
print("// M5b K1: st2084_pq (L_B, ref): light L -> (E, rel), E = PQ^-1((L - L_B) / 10000)")
for lb, ref in [("0.005", "203")]:
    for light in ["0.005", "203", "1000", "10000.005"]:
        e = pq_encode((D(light) - D(lb)) / D(10000))
        back = pq_light(e, D(lb))
        print(f"(({lb}, {ref}), {light}, {f(e)}, {f(rel(back, D(lb), D(ref)))}),")
print("// M5b K1: st2084_pq (L_B 0.005): E -> L")
for e in ["0", "0.25", "0.5", "0.75", "1"]:
    print(f"({e}, {f(pq_light(D(e), D('0.005')))}),")

# M5b K2: named primaries and Bradford.
DISPLAY_P3 = [("0.680", "0.320"), ("0.265", "0.690"), ("0.150", "0.060"), D65]
DCI_WHITE = ("0.314", "0.351")
DCI_P3 = [("0.680", "0.320"), ("0.265", "0.690"), ("0.150", "0.060"), DCI_WHITE]
BRADFORD = [[D("0.8951"), D("0.2664"), D("-0.1614")],
            [D("-0.7502"), D("1.7135"), D("0.0367")],
            [D("0.0389"), D("-0.0685"), D("1.0296")]]


def xyz_of(white):
    x, y = D(white[0]), D(white[1])
    return [x / y, D(1), (1 - x - y) / y]


def bradford(src, dst):
    s = apply(BRADFORD, xyz_of(src))
    d = apply(BRADFORD, xyz_of(dst))
    scale = [[d[r] / s[r] if r == c else D(0) for c in range(3)] for r in range(3)]
    return mul(inverse(BRADFORD), mul(scale, BRADFORD))


def adapted(src_prim, dst_prim):
    adapt = bradford(src_prim[3], dst_prim[3])
    return mul(inverse(rgb_to_xyz(dst_prim)), mul(adapt, rgb_to_xyz(src_prim)))


def print_matrix(name, m):
    print(f"// M5b K2: {name}")
    for row in m:
        print("[" + ", ".join(f(v) for v in row) + "],")


print_matrix("Display P3 -> BT.709", adapted(DISPLAY_P3, BT709))
print_matrix("BT.709 -> Display P3", adapted(BT709, DISPLAY_P3))
print_matrix("DCI-P3 -> BT.709 (Bradford to D65)", adapted(DCI_P3, BT709))
print_matrix("Bradford DCI white -> D65 (XYZ)", bradford(DCI_WHITE, D65))
D50 = ("0.3457", "0.3585")
BT709_D50 = [("0.640", "0.330"), ("0.300", "0.600"), ("0.150", "0.060"), D50]
print_matrix("BT.709 primaries with a D50 white -> BT.709 (Bradford to D65)", adapted(BT709_D50, BT709))

# M5b K3: headroom (content peak - L_B) / (L_ref - L_B).
print("// M5b K3: headroom (peak, L_B, ref)")
for peak, lb, ref in [("80", "0.2", "80"), ("400", "0.2", "200"), ("100", "0.01", "100"),
                      ("10000", "0", "203"), ("10000.005", "0.005", "203"), ("1000", "0.005", "203"),
                      ("4000", "0.005", "203"), ("10000.005", "0.005", "100")]:
    print(f"(({peak}, {lb}, {ref}), {f(rel(D(peak), D(lb), D(ref)))}),")


# M5b K4: the surface decode.
def spow(x, p):
    """Signed power."""
    if x == 0:
        return D(0)
    return (abs(x) ** p).copy_sign(x)


def blend_encode(x):
    return spow(x, 1 / GAMMA22)


def gamma22_rel(e, lb, lw, ref):
    return (lw - lb) / (ref - lb) * spow(e, GAMMA22)


print("// M5b K4: alpha forms, gamma22 (0.2, 400, 200), BT.709, rgb (0.25, 0.5, 0.8), a 0.5")
rgb, a = [D("0.25"), D("0.5"), D("0.8")], D("0.5")
lb, lw, ref = D("0.2"), D(400), D(200)
modes = {
    "electrical": [gamma22_rel(c / a, lb, lw, ref) for c in rgb],
    "optical": [gamma22_rel(c, lb, lw, ref) / a for c in rgb],
    "straight": [gamma22_rel(c, lb, lw, ref) for c in rgb],
}
for name, lin in modes.items():
    print(f"({name}, [{', '.join(f(blend_encode(v) * a) for v in lin)}]),")

print("// M5b K4: st2084_pq on BT.2020 (0.005, 203), UNORM8 codes -> blend (opaque)")
for codes in [(148, 148, 148), (200, 0, 0), (255, 255, 255)]:
    lin2020 = [D(10000) * pq_decode(D(c) / D(255)) / (D(203) - D("0.005")) for c in codes]
    lin709 = apply(M2020_709, lin2020)
    print(f"({codes}, [{', '.join(f(blend_encode(v)) for v in lin709)}]),")


def ycbcr_rgb(codes, kr, kb, limited, bits):
    """H.273 YCbCr codes -> R'G'B' (unclamped)."""
    m = D(2) ** (bits - 8)
    mx = D(2) ** bits - 1
    y, cb, cr = [D(c) for c in codes]
    if limited:
        ey, epb, epr = (y - 16 * m) / (219 * m), (cb - 128 * m) / (224 * m), (cr - 128 * m) / (224 * m)
    else:
        ey, epb, epr = y / mx, (cb - D(2) ** (bits - 1)) / mx, (cr - D(2) ** (bits - 1)) / mx
    kg = 1 - kr - kb
    r = ey + 2 * (1 - kr) * epr
    b = ey + 2 * (1 - kb) * epb
    g = (ey - kr * r - kb * b) / kg
    return [r, g, b]


print("// M5b K4: NV12 bt709 limited, untagged: codes -> blend")
for codes in [(16, 128, 128), (235, 128, 128), (81, 90, 240), (255, 128, 128)]:
    rgb_ = ycbcr_rgb(codes, D("0.2126"), D("0.0722"), True, 8)
    print(f"({codes}, [{', '.join(f(v) for v in rgb_)}]),")
print("// M5b K4: P010 bt2020 limited, st2084_pq on BT.2020 (0.005, 203): 10-bit codes -> blend")
for codes in [(64, 512, 512), (940, 512, 512), (502, 512, 512)]:
    e = ycbcr_rgb(codes, D("0.2627"), D("0.0593"), True, 10)
    lin2020 = [D(10000) * pq_decode(min(max(v, D(0)), D(1))) / (D(203) - D("0.005")) for v in e]
    lin709 = apply(M2020_709, lin2020)
    print(f"({codes}, [{', '.join(f(blend_encode(v)) for v in lin709)}]),")


# M5b K5: the curve, the gamut map and the adaptation.
def tone(m, lt):
    k = D("0.8") * lt
    h = lt - k
    return m if m <= k else k + h * (m - k) / (h + m - k)


Y709 = rgb_to_xyz(BT709)[1]
Y2020 = rgb_to_xyz(BT2020)[1]


def gamut_map(rgb, yrow, upper):
    y = sum(p * q for p, q in zip(yrow, rgb))
    if y <= 0:
        return [D(0)] * 3
    if y >= upper:
        return [upper] * 3
    t = D(1)
    for c in rgb:
        if c < 0:
            t = min(t, y / (y - c))
        elif c > upper:
            t = min(t, (upper - y) / (c - y))
    return [min(max(y + t * (c - y), D(0)), upper) for c in rgb]


def adapt(blend, alpha, lt, hdr, curve):
    """OutputAdapt::apply on a premultiplied blend pixel (curve: Curve, else ClampOnly)."""
    if alpha == 0:
        return [D(0)] * 4
    lin709 = [spow(c / alpha, GAMMA22) for c in blend]
    lin2020 = apply(M709_2020, lin709)
    m = max(max(lin2020), D(0))
    if m > 0:
        s_ = tone(m, lt) / m if curve else (lt / m if m > lt else D(1))
        lin2020 = [v * s_ for v in lin2020]
    if hdr:
        out709 = apply(M2020_709, gamut_map(lin2020, Y2020, lt))
    else:
        out709 = gamut_map(apply(M2020_709, lin2020), Y709, lt)
    return [blend_encode(v) * alpha for v in out709] + [alpha]


print("// M5b K5: T(m, Lt)")
for lt in [D(1), D(1000) / 203, D(600) / 203, D(400) / 203]:
    for m in [D("0.5"), D("0.8") * lt, lt, 2 * lt, D(1000) / 203, D(4000) / 203, D(10000) / 203,
              D(65504)]:
        print(f"({f(lt)}, {f(m)}, {f(tone(m, lt))}),")
print("// M5b K5: gamut map (rgb, target, upper) -> out")
cases = [
    (apply(M2020_709, [D(1), 0, 0]), "709", D(1)),
    (apply(M2020_709, [0, D(1), 0]), "709", D(1)),
    (apply(M2020_709, [0, 0, D(1)]), "709", D(1)),
    (apply(M2020_709, [D("0.5"), 0, 0]), "709", D(1)),
    ([D("0.5"), D("0.4"), D("0.3")], "709", D(1)),
    (apply(M709_2020, [D("-0.6"), D("1.3"), D("-0.2")]), "2020", D(1000) / 203),
    ([D("-0.6"), D("1.3"), D("-0.2")], "709", D(1)),
    ([D("-0.1")] * 3, "709", D(1)),
    ([D(2), D(2), D("0.5")], "709", D(1)),
    ([D(3), D("0.9"), D("0.9")], "709", D(1)),
]
for rgb_, target, upper in cases:
    out = gamut_map(rgb_, Y709 if target == "709" else Y2020, upper)
    print(f"([{', '.join(f(v) for v in rgb_)}], {target}, {f(upper)}, [{', '.join(f(v) for v in out)}]),")

print("// M5b K5: OutputAdapt on blend pixels (blend, alpha, Lt, hdr, curve) -> blend")
red4000 = [blend_encode(v) for v in apply(M2020_709, [(D(4000) - D("0.005")) / (D(203) - D("0.005")), 0, 0])]
scrgb = [blend_encode(v * D(80) / D(203)) for v in [D("-0.6"), D("1.3"), D("-0.2")]]
adapt_cases = [
    (red4000, D(1), D(1), False, True),
    (red4000, D(1), D(1000) / 203, True, True),
    (scrgb, D(1), D(1), False, False),
    ([D(1), D(1), D(1)], D(1), D(1), False, True),
    ([D("0.5"), D("0.4"), D("0.3")], D("0.5"), D(1), False, False),
]
for blend, alpha, lt, hdr, curve in adapt_cases:
    out = adapt(blend, alpha, lt, hdr, curve)
    print(f"([{', '.join(f(v) for v in blend)}], {alpha}, {f(lt)}, {hdr}, {curve}, "
          f"[{', '.join(f(v) for v in out)}]),")
white = adapt([D(1)] * 3, D(1), D(1), False, True)[0]
print(f"// M5b K5: the capture's SDR white: {f(white)} -> 8-bit {f(white * 255)}")
# ADR-029 decision 10's example: blend gray 2.0 at a 0.5 over opaque black, SDR curve.
first = adapt([D(1)] * 3, D("0.5"), D(1), False, True)[0]
after = adapt([D(1)] * 3, D(1), D(1), False, True)[0]
print(f"// M5b K5: adapt then composite {f(first)} -> {f(first * 255)}; composite then adapt"
      f" {f(after)} -> {f(after * 255)}")


def eetf_2390(l, src_max, dst_max):
    """BT.2390's EETF with black 0 at both ends, from memory (m5b-tables 4.6.2)."""
    pq = lambda x: pq_encode(D(x) / D(10000))
    lw = pq(src_max)
    e1 = pq(l) / lw
    max_lum = pq(dst_max) / lw
    ks = D("1.5") * max_lum - D("0.5")
    if e1 < ks or ks >= 1:
        e2 = e1
    else:
        t = (e1 - ks) / (1 - ks)
        e2 = ((2 * t**3 - 3 * t**2 + 1) * ks + (t**3 - 2 * t**2 + t) * (1 - ks)
              + (-2 * t**3 + 3 * t**2) * max_lum)
    return D(10000) * pq_decode(min(max(e2 * lw, D(0)), D(1)))


print("// M5b K5: BT.2390 EETF (input, source peak, target peak) -> cd/m2")
for l in [100, 203, 300, 400, 500, 600, 800, 1000, 2000, 4000, 10000]:
    for t, src in [(1000, 10000), (1000, 4000), (1000, 1000), (600, 10000), (400, 10000),
                   (203, 10000), (203, 1000)]:
        if l <= src:
            print(f"({l}, {src}, {t}, {f(eetf_2390(D(l), D(src), D(t)))}),")


def map_curve_nits(c, lt_nits):
    m = max(max(c), D(0))
    if m == 0:
        return c
    s_ = tone(m / 203, D(lt_nits) / 203) * 203 / m
    return [v * s_ for v in c]


print("// M5b K5: T7, the curve alone on BT.2020 cd/m2 (color, target) -> (dE_ITP, hue shift)")
T7 = [
    [203, 203, 203], [1000, 1000, 1000], [4000, 4000, 4000], [10000, 10000, 10000],
    [4000, 0, 0], [0, 4000, 0], [0, 0, 4000], [4000, 4000, 0], [0, 4000, 4000], [4000, 0, 4000],
    [v * 1000 for v in apply(M709_2020, [D(1), 0, 0])],
    [v * 1000 for v in apply(M709_2020, [0, D(1), 0])],
    [v * 1000 for v in apply(M709_2020, [0, 0, D(1)])],
    [v * 2000 for v in apply(M709_2020, [D("0.9"), D("0.55"), D("0.35")])],
    [10000, 0, 0], [0, 800, 0],
]


def hue_shift(a, b):
    return (hue(b) - hue(a) + 180) % 360 - 180


for t in [1000, 203]:
    for c in T7:
        c = [D(v) for v in c]
        out = map_curve_nits(c, t)
        i0, i1 = ictcp(c), ictcp(out)
        grey = c[0] == c[1] == c[2]
        print(f"({t}, [{', '.join(f(v) for v in c)}], {f(delta_e_itp(i0, i1))}, "
              f"{'None' if grey else f(hue_shift(i0, i1))}),")

COLORCHECKER = [
    (115, 82, 68), (194, 150, 130), (98, 122, 157), (87, 108, 67), (133, 128, 177),
    (103, 189, 170), (214, 126, 44), (80, 91, 166), (193, 90, 99), (94, 60, 108),
    (157, 188, 64), (224, 163, 46), (56, 61, 150), (70, 148, 73), (175, 54, 60),
    (231, 199, 31), (187, 86, 149), (8, 133, 161), (243, 243, 242), (200, 200, 200),
    (160, 160, 160), (122, 122, 121), (85, 85, 85), (52, 52, 52),
]
print("// M5b K5: ColorChecker through OutputAdapt (Curve): (patch, exposure, target) -> (dE_ITP, hue shift)")
for exposure in [1000, 4000]:
    for t, hdr in [(1000, True), (203, False)]:
        lt = D(t) / 203
        for i, codes in enumerate(COLORCHECKER):
            lin709 = [compound(D(c) / 255) for c in codes]
            orig2020 = [v * exposure for v in apply(M709_2020, lin709)]
            blend = [blend_encode(v * exposure / D(203)) for v in lin709]
            out = adapt(blend, D(1), lt, hdr, True)[:3]
            out2020 = [v * 203 for v in apply(M709_2020, [spow(v, GAMMA22) for v in out])]
            i0, i1 = ictcp(orig2020), ictcp(out2020)
            print(f"({i + 1}, {exposure}, {t}, {f(delta_e_itp(i0, i1))}, {f(hue_shift(i0, i1))}),")


def fp16(x):
    return D(struct.unpack("e", struct.pack("e", float(x)))[0])


print("// M5b K5: FP16 leak, st2084_pq BT.2020 10-bit full-range codes of a primary -> the light"
      " the HDR output (sdr_white 203) shows in the zero channels, cd/m2 (no FP16, FP16), and its"
      " 10-bit PQ code")
for i, name in enumerate(["red", "green", "blue"]):
    for nits in [100, 203, 1000, 4000, 10000]:
        code = int((pq_encode(D(nits) / D(10000)) * 1023).to_integral_value())
        e = D(code) / 1023
        lin2020 = [D(0)] * 3
        lin2020[i] = D(10000) * pq_decode(e) / (D(203) - D("0.005"))
        blend = [blend_encode(v) for v in apply(M2020_709, lin2020)]
        shown = []
        for scene in [blend, [fp16(v) for v in blend]]:
            back = apply(M709_2020, [spow(v, GAMMA22) for v in scene])
            shown.append([D(10000) * pq_decode(pq_encode(min(max(v * 203 / D(10000), D(0)), D(1)))) for v in back])
        leak = lambda light: max(v for j, v in enumerate(light) if j != i)
        leak_code = int((pq_encode(leak(shown[1]) / D(10000)) * 1023).to_integral_value())
        print(f"({name}, {nits}, {code}, {f(leak(shown[0]))}, {f(leak(shown[1]))}, {leak_code}),")
