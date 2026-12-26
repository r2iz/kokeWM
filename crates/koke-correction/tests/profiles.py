#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The ICC profiles of koke-correction's tests, and what LittleCMS makes of colors with them.

Run `python3 crates/koke-correction/tests/profiles.py`: it writes `profiles/*.icc`, small
profiles of made-up monitors, and `profiles/expected.txt`, the device's codes for a set of
colors of kokeWM's SDR signal (BT.709, D65, gamma 2.2: `compositor.icc`, which is only written
for the conversion). They are made by `transicc` (LittleCMS; its version is in the file):

    transicc -n -c0 -t1 -b -i compositor.icc -o <profile>.icc

that is relative colorimetric with black point compensation, computed without a precalculated
table, then clipped to the codes a device has. LittleCMS ignores `vcgt`: this script applies
it to those codes itself. The tests read the files, so that they need neither.

`matrix-curv`'s expected values are computed here instead, from the profile's own numbers:
LittleCMS inverts a sampled curve through a table of 4096 entries, which is up to several
8-bit codes off near black. How far it is from them is printed.
"""
import pathlib
import struct
import subprocess
import tempfile

import numpy as np

HERE = pathlib.Path(__file__).parent / "profiles"
D50 = np.array([0.9642, 1.0, 0.8249])
BRADFORD = np.array(
    [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]]
)
D65 = (0.3127, 0.3290)
BT709 = [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)]
# Two made-up panels: a wide one, and a narrow one with a blue a little off.
WIDE = [(0.675, 0.322), (0.262, 0.686), (0.152, 0.055)]
NARROW = [(0.620, 0.342), (0.318, 0.592), (0.153, 0.082)]


def xyz(x, y):
    return np.array([x / y, 1.0, (1 - x - y) / y])


def to_pcs(primaries, white=D65):
    """Linear RGB to XYZ relative to D50, as a profile's colorant tags hold it."""
    p, w = np.array([xyz(*c) for c in primaries]).T, xyz(*white)
    adapt = np.linalg.inv(BRADFORD) @ np.diag((BRADFORD @ D50) / (BRADFORD @ w)) @ BRADFORD
    return adapt @ (p * np.linalg.solve(p, w))


def lab_of(v):
    t = np.asarray(v) / D50
    f = np.where(t > (6 / 29) ** 3, np.cbrt(np.maximum(t, 0)), t * (29 / 6) ** 2 / 3 + 4 / 29)
    return np.stack([116 * f[..., 1] - 16, 500 * (f[..., 0] - f[..., 1]), 200 * (f[..., 1] - f[..., 2])], -1)


def xyz_of(lab):
    lab = np.asarray(lab, float)
    fy = (lab[..., 0] + 16) / 116
    f = np.stack([fy + lab[..., 1] / 500, fy, fy - lab[..., 2] / 200], -1)
    return np.where(f > 6 / 29, f**3, (f - 4 / 29) * 3 * (6 / 29) ** 2) * D50


# The parts of a profile (ICC.1:2022), each as its tag's bytes.
def s15(v):
    return struct.pack(">i", int(round(v * 65536)))


def xyz_tag(v):
    return b"XYZ \0\0\0\0" + b"".join(map(s15, v))


def para(kind, *params):
    return b"para\0\0\0\0" + struct.pack(">HH", kind, 0) + b"".join(map(s15, params))


def curv(values):
    return b"curv\0\0\0\0" + struct.pack(">I", len(values)) + u16(values)


def u16(values):
    return np.clip(np.round(np.asarray(values, float)), 0, 65535).astype(">u2").tobytes()


def u8(values):
    return np.clip(np.round(np.asarray(values, float)), 0, 255).astype("u1").tobytes()


def padded(data):
    return data + bytes(-len(data) % 4)


def grid(sizes):
    """The inputs of a color table's nodes in [0, 1], in the order it holds them: the first
    channel varies slowest."""
    return np.stack(np.meshgrid(*[np.linspace(0, 1, n) for n in sizes], indexing="ij"), -1).reshape(-1, 3)


def mft2(table, n, inputs, outputs, matrix=np.eye(3)):
    head = b"mft2\0\0\0\0" + bytes([3, 3, n, 0]) + b"".join(s15(v) for v in matrix.flatten())
    head += struct.pack(">HH", len(inputs[0]), len(outputs[0]))
    return head + u16(np.concatenate(inputs) * 65535) + u16(table * 65535) + u16(np.concatenate(outputs) * 65535)


def mft1(table, n, inputs, outputs):
    head = b"mft1\0\0\0\0" + bytes([3, 3, n, 0]) + b"".join(s15(v) for v in np.eye(3).flatten())
    return head + u8(np.concatenate(inputs) * 255) + u8(table * 255) + u8(np.concatenate(outputs) * 255)


def stages(kind, b, matrix=None, m=None, table=None, sizes=None, a=None, wide=True):
    """`mAB ` or `mBA `: its curves, a 3x4 matrix and a color table, each optional but `b`."""
    offsets, data = [0] * 5, b""

    def put(slot, part):
        nonlocal data
        offsets[slot], data = 32 + len(data), data + padded(part)

    put(0, b"".join(map(padded, b)))
    if matrix is not None:
        put(1, b"".join(s15(v) for v in np.concatenate([matrix[0].flatten(), matrix[1]])))
    if m is not None:
        put(2, b"".join(map(padded, m)))
    if table is not None:
        nodes = u16(table * 65535) if wide else u8(table * 255)
        put(3, bytes(sizes) + bytes(13) + bytes([2 if wide else 1, 0, 0, 0]) + nodes)
    if a is not None:
        put(4, b"".join(map(padded, a)))
    return kind + bytes(4) + bytes([3, 3, 0, 0]) + struct.pack(">5I", *offsets) + data


def vcgt_formula(*channels):
    return b"vcgt\0\0\0\0" + struct.pack(">I", 1) + b"".join(s15(v) for c in channels for v in c)


def vcgt_table(channels):
    head = struct.pack(">IHHH", 0, len(channels), len(channels[0]), 2)
    return b"vcgt\0\0\0\0" + head + u16(np.concatenate(channels) * 65535)


def description(version):
    text = "kokeWM test"
    if version >= 0x04000000:
        wide = text.encode("utf-16-be")
        return b"mluc\0\0\0\0" + struct.pack(">II2s2sII", 1, 12, b"en", b"US", len(wide), 28) + wide
    return b"desc\0\0\0\0" + struct.pack(">I", len(text) + 1) + text.encode() + bytes(1 + 4 + 4 + 2 + 1 + 67)


def profile(tags, version, pcs=b"XYZ "):
    tags = [(b"desc", description(version)), (b"wtpt", xyz_tag(D50))] + tags
    start, table, data = 128 + 4 + 12 * len(tags), b"", b""
    for signature, tag in tags:
        table += struct.pack(">4sII", signature, start + len(data), len(tag))
        data += padded(tag)
    head = struct.pack(">I4xI4s4s4s", start + len(data), version, b"mntr", b"RGB ", pcs)
    head += bytes(12) + b"acsp" + bytes(28) + b"".join(map(s15, D50))
    return head.ljust(128, b"\0") + struct.pack(">I", len(tags)) + table + data


def matrix_tags(primaries, curves):
    m = to_pcs(primaries)
    tags = [(c + b"XYZ", xyz_tag(m[:, i])) for i, c in enumerate([b"r", b"g", b"b"])]
    return tags + [(c + b"TRC", curve) for c, curve in zip([b"r", b"g", b"b"], curves)]


class Panel:
    """A made-up monitor: its primaries, a gamma of each channel and the light it leaks."""

    def __init__(self, primaries, gammas, leak):
        self.m, self.gammas, self.leak = to_pcs(primaries), np.array(gammas), np.array(leak)

    def xyz(self, rgb):
        light = np.asarray(rgb) ** self.gammas * (1 - self.leak) + self.leak
        return light @ self.m.T

    def rgb(self, v):
        light = (np.asarray(v) @ np.linalg.inv(self.m).T - self.leak) / (1 - self.leak)
        return np.clip(light, 0, 1) ** (1 / self.gammas)


LINEAR = [np.linspace(0, 1, 2)] * 3
# The Lab of a table's nodes: 8-bit and ICC v4 tables span 0..100 and -128..127; 16-bit
# `mft2` tables, of any version, reach a little further (0xFF00 is 100).
LAB_V4 = lambda e: e * [100, 255, 255] - [0, 128, 128]
LAB_MFT2 = lambda e: e * 65535 / 65280 * [100, 255, 255] - [0, 128, 128]
XYZ_16 = 65535 / 32768


def profiles():
    srgb = para(3, 2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045)
    # Tags of another monitor: a reader that took them instead of the tables would show.
    decoy = matrix_tags(NARROW, [para(0, 1.5)] * 3)

    # A line from 0 to 0.05, that a power goes on from smoothly.
    g, a, b, d = 2.2, 0.98, 0.02, 0.05
    c = g * a * (a * d + b) ** (g - 1)
    joined = para(4, g, a, b, c, d, c * d - (a * d + b) ** g, 0)
    yield "matrix-para", profile(matrix_tags(WIDE, [srgb, para(0, 2.4), joined]), 0x04300000)
    # Black is not dark on this one: 0.4 % of white.
    leaking = para(4, 2.2, 0.99, 0.01, 0, 0, 0.004 - 0.01**2.2, 0)
    yield "matrix-leak", profile(matrix_tags(NARROW, [leaking] * 3), 0x04300000)
    yield "matrix-gamma-vcgt", profile(
        matrix_tags(NARROW, [curv([round(g * 256)]) for g in (2.1, 2.2, 2.35)])
        + [(b"vcgt", vcgt_formula((0.95, 0.0, 0.93), (1.0, 0.0, 1.0), (1.08, 0.01, 0.88)))],
        0x02400000,
    )
    x = np.linspace(0, 1, 256)
    yield "matrix-curv", profile(matrix_tags(WIDE, [curv(65535 * x**g) for g in (2.3, 2.4, 2.5)]), 0x02400000)

    panel = Panel(WIDE, (2.3, 2.4, 2.5), (0.0035, 0.004, 0.006))
    n = 17
    shaper = [np.linspace(0, 1, 9) ** 0.8, np.linspace(0, 1, 5), np.linspace(0, 1, 5)]
    # The table is read at the shaped input, so its nodes stand where the shaper takes them.
    at = grid([n] * 3)
    at[:, 0] = np.interp(at[:, 0], shaper[0], np.linspace(0, 1, 9))
    b2a = panel.rgb(xyz_of(LAB_MFT2(at)))
    outs = [np.linspace(0, 1, 33) ** 0.9] * 3
    b2a = np.interp(b2a, outs[0], np.linspace(0, 1, 33))
    lab = lab_of(panel.xyz(grid([9] * 3)))
    a2b = (lab + [0, 128, 128]) / [100, 255, 255] * 65280 / 65535
    ramp5 = [np.linspace(0, 1, 5)] * 3
    yield "lut-mft2-lab", profile(
        [(b"B2A1", mft2(b2a, n, [np.interp(np.linspace(0, 1, 9), np.linspace(0, 1, 9), shaper[0]),
                                 np.interp(np.linspace(0, 1, 9), np.linspace(0, 1, 5), shaper[1]),
                                 np.interp(np.linspace(0, 1, 9), np.linspace(0, 1, 5), shaper[2])], outs)),
         (b"A2B1", mft2(a2b, 9, ramp5, ramp5))] + decoy,
        0x02400000, b"Lab ",
    )

    wide8 = [np.linspace(0, 1, 256)] * 3
    b2a = panel.rgb(xyz_of(LAB_V4(grid([17] * 3))))
    a2b = (lab + [0, 128, 128]) / [100, 255, 255]
    yield "lut-mft1-lab", profile(
        [(b"B2A0", mft1(b2a, 17, wide8, wide8)), (b"A2B0", mft1(a2b, 9, wide8, wide8))] + decoy,
        0x02400000, b"Lab ",
    )

    line = curv([])
    sizes = [21, 11, 13]
    b2a = panel.rgb(xyz_of(LAB_V4(grid(sizes))))
    yield "lut-mba-lab", profile(
        [(b"B2A1", stages(b"mBA ", [line] * 3, table=b2a, sizes=sizes, a=[para(0, 1.0)] * 3)),
         (b"A2B1", stages(b"mAB ", [line] * 3, table=a2b, sizes=[9] * 3, a=[line] * 3))] + decoy,
        0x04300000, b"Lab ",
    )

    # XYZ through the tag's own matrix to linear light, a curve of each channel that takes some
    # of the gamma, a table that does the rest, and curves again.
    bend, last = (0.6, 0.65, 0.55), (1.1, 0.95, 1.0)
    x = np.linspace(0, 1, 256)
    light = grid([n] * 3) ** (1 / np.array(bend))
    b2a = np.clip((light - panel.leak) / (1 - panel.leak), 0, 1) ** (1 / panel.gammas / last)
    ramp2 = [np.linspace(0, 1, 2)] * 3
    yield "lut-mft2-xyz", profile(
        [(b"B2A1", mft2(b2a, n, [x**g for g in bend], [x**g for g in last], np.linalg.inv(panel.m) * XYZ_16)),
         (b"A2B1", mft2(panel.xyz(grid([9] * 3)) / XYZ_16, 9, ramp2, ramp2))] + decoy,
        0x02400000,
    )

    # XYZ through curves, a matrix and curves to nearly the device's codes, then a table that
    # turns them a little (its axes of unequal sizes), and curves. No two curves are the same.
    gain = 1 / (1 - panel.leak)
    inverse = np.diag(gain) @ np.linalg.inv(panel.m)
    turn = lambda c: np.clip(c + 0.03 * np.sin(np.pi * c) * (c[..., [1, 2, 0]] - c), 0, 1)
    first, end = (1.03, 0.98, 1.05), (0.95, 1.1, 1.02)
    powers = lambda gammas: [para(0, g) for g in gammas]
    undone = lambda gammas: [para(0, 1 / g) for g in gammas]
    sizes = [5, 6, 7]
    back = grid([9] * 3)
    yield "lut-mba-xyz", profile(
        [(b"B2A1", stages(
            b"mBA ", powers(first), matrix=(inverse * XYZ_16, -panel.leak * gain),
            m=undone(panel.gammas), table=turn(grid(sizes)), sizes=sizes, a=powers(end))),
         (b"A2B1", stages(
             b"mAB ", undone(first), matrix=(panel.m @ np.diag(1 - panel.leak) / XYZ_16, panel.m @ panel.leak / XYZ_16),
             m=powers(panel.gammas), table=back, sizes=[9] * 3, a=undone(end)))] + decoy,
        0x04300000, b"XYZ ",
    )


def colors():
    ramp = [[v] * 3 for v in (0, 1, 2, 4, 8, 16, 32, 48, 64, 96, 128, 160, 192, 224, 240, 254, 255)]
    corners = [[r, g, b] for r in (0, 255) for g in (0, 255) for b in (0, 255)][1:-1]
    muted = [[r, g, b] for r in (64, 160) for g in (64, 160) for b in (64, 160)][1:-1]
    rest = np.random.default_rng(48).integers(0, 256, (24, 3)).tolist()
    return np.array(ramp + corners + muted + rest, float)


def transicc(source, device, codes):
    text = "\n".join(" ".join(f"{v:.0f}" for v in c) for c in codes) + "\n"
    call = ["transicc", "-n", "-c0", "-t1", "-b", f"-i{source}", f"-o{device}"]
    out = subprocess.run(call, input=text, capture_output=True, text=True, check=True).stdout
    return np.array([float(v) for v in out.split()[: codes.size]]).reshape(-1, 3)


def by_hand(codes):
    """`matrix-curv` as its own 16-bit numbers say, each curve inverted segment by segment, to
    the least code that is light enough (its first samples are all 0)."""
    fixed = lambda m: np.round(m * 65536) / 65536
    light = (codes / 255) ** 2.2 @ to_pcs(BT709).T @ np.linalg.inv(fixed(to_pcs(WIDE))).T
    x = np.linspace(0, 1, 256)
    curves = [np.round(65535 * x**g) / 65535 for g in (2.3, 2.4, 2.5)]
    light = np.clip(light, 0, 1)
    inverted = [np.where(light[:, i] > c[0], np.interp(light[:, i], c, x), 0) for i, c in enumerate(curves)]
    return 255 * np.stack(inverted, -1)


def main():
    HERE.mkdir(exist_ok=True)
    codes = colors()
    banner = subprocess.run(["transicc"], capture_output=True, text=True)
    version = next(l for l in (banner.stdout + banner.stderr).splitlines() if "LittleCMS" in l)
    lines = [f"# Written by ../profiles.py with {version.split('[')[1].rstrip(']')}: 8-bit codes, the compositor's then the device's."]
    with tempfile.TemporaryDirectory() as scratch:
        source = pathlib.Path(scratch) / "compositor.icc"
        source.write_bytes(profile(matrix_tags(BT709, [para(0, 2.2)] * 3), 0x04300000))
        for name, data in profiles():
            path = HERE / f"{name}.icc"
            path.write_bytes(data)
            device = np.clip(transicc(source, path, codes), 0, 255)
            if name == "matrix-curv":
                exact = by_hand(codes)
                print(f"{name}: LittleCMS is up to {np.abs(device - exact).max():.3f} codes off")
                device = exact
            if name == "matrix-gamma-vcgt":
                calibration = [(0.95, 0.0, 0.93), (1.0, 0.0, 1.0), (1.08, 0.01, 0.88)]
                device = 255 * np.stack(
                    [lo + (hi - lo) * (device[:, i] / 255) ** g for i, (g, lo, hi) in enumerate(calibration)], -1
                )
            lines.append(f"[{name}]")
            lines += [" ".join([*(f"{v:.0f}" for v in c), *(f"{v:.4f}" for v in d)]) for c, d in zip(codes, device)]
            print(f"{name}: {len(data)} bytes")
    (HERE / "expected.txt").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
