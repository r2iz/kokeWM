#!/usr/bin/env python3
# Exact comparison of two binary PPMs (expected from the spike, actual from grim).
import sys


def read(path):
    data = open(path, 'rb').read()
    parts = data.split(b'\n', 3)
    w, h = map(int, parts[1].split())
    return w, h, parts[3]


ew, eh, e = read(sys.argv[1])
aw, ah, a = read(sys.argv[2])
if (ew, eh) != (aw, ah):
    print(f"size mismatch expected {ew}x{eh} grim {aw}x{ah}")
    sys.exit(0)
bad = [i for i in range(0, len(e), 3) if e[i:i + 3] != a[i:i + 3]]
if not bad:
    print(f"exact {ew}x{eh} (0 of {ew * eh} pixels differ)")
else:
    maxd = max(abs(x - y) for x, y in zip(e, a))
    first = [(i // 3 % ew, i // 3 // ew, tuple(e[i:i + 3]), tuple(a[i:i + 3])) for i in bad[:3]]
    print(f"{len(bad)} of {ew * eh} pixels differ, max channel diff {maxd}, first (x,y,expected,grim) {first}")
