#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Per stage dir: align kokewm's protocol clock with sway -d's clock (the import of the
1280x800 buffer) and print, in sway ms: frame commits, frame-4 callback, first capture lock,
first composite (scene 'Direct scan-out disabled'), and the capture verdict."""
import os
import re
import sys


def ms(t):
    h, m, s = t.split(":")
    return (int(h) * 3600 + int(m) * 60 + float(s)) * 1000


def stage(d):
    k = open(os.path.join(d, "kokewm.log"), errors="replace").read().splitlines()
    s = open(os.path.join(d, "sway.log"), errors="replace").read().splitlines()
    t_imp_k = None
    commits = []
    cur = {}
    cbs = {}
    for l in k:
        m = re.match(r"\[\s*(\d+\.\d+)\]\[rs\] (->|<-) (.*)", l)
        if not m:
            continue
        t = float(m.group(1)); msg = m.group(3)
        if msg.startswith("wl_surface@10.commit()") and t_imp_k is None and cur.get("buf") == "wl_buffer@12":
            t_imp_k = t
        a = re.match(r"wl_surface@10\.attach\((wl_buffer@\d+)", msg)
        if a:
            cur["buf"] = a.group(1)
        f = re.match(r"wl_surface@10\.frame\((wl_callback@\d+)\)", msg)
        if f:
            cur["cb"] = f.group(1)
        if msg.startswith("wl_surface@10.commit()"):
            if "buf" in cur:
                cur["t"] = t
                commits.append(cur)
                if "cb" in cur:
                    cbs[cur["cb"]] = cur
            cur = {}
        dn = re.match(r"(wl_callback@\d+)\.done", msg)
        if dn and dn.group(1) in cbs:
            c = cbs.pop(dn.group(1))
            c.setdefault("done", t)
    t_imp_s = lock = comp = None
    for l in s:
        t = l[:12]
        if t_imp_s is None and ("Created GL FBO for buffer 1280x800" in l or "committing with 3 instructions" in l):
            t_imp_s = ms(t)
        if lock is None and "Disabling direct scan-out" in l:
            lock = ms(t)
        if comp is None and "wlr_scene.c" in l and "Direct scan-out disabled" in l:
            comp = ms(t)
    if t_imp_k is None or t_imp_s is None:
        return None
    off = t_imp_s - t_imp_k
    cs = [(c["buf"].split("@")[1], c["t"] + off, c.get("done", float("nan")) + off) for c in commits[:5]]
    verdict = "?"
    cap = os.path.join(d, "captures.txt")
    if os.path.exists(cap):
        verdict = open(cap).read().split()[1]
    return cs, lock, comp, verdict


for d in sys.argv[1:]:
    r = stage(d)
    if r is None:
        print(d, "no alignment")
        continue
    cs, lock, comp, verdict = r
    f4 = cs[3] if len(cs) > 3 else None
    parts = " ".join(f"f{i+1}@{c[1]:.1f}(cb{c[2]-c[1]:+.1f})" for i, c in enumerate(cs))
    rel = ""
    if f4 and lock and comp:
        rel = f"lock-f4={lock - f4[1]:+.1f} comp-f4={comp - f4[1]:+.1f}"
    print(f"{verdict} {'/'.join(d.rstrip('/').split('/')[-3:])} {rel} | {parts} lock@{lock} comp@{comp}")


def fence4(d):
    """ms from frame 4's commit to its fence (the second fence line of the id frame 4 used)."""
    p = os.path.join(d, "flake-thread.log")
    if not os.path.exists(p):
        return None
    k = open(os.path.join(d, "kokewm.log"), errors="replace").read()
    ids = re.findall(r"FLAKE commit id=HostBufferId\((\d)\)", k)
    if len(ids) < 4:
        return None
    want = ids[3]
    nth = ids[:4].count(want)
    seen = 0
    for l in open(p):
        m = re.search(r"fence signaled id=HostBufferId\((\d)\).*after_commit_ms=([0-9.]+)", l)
        if m and m.group(1) == want:
            seen += 1
            if seen == nth:
                return float(m.group(2))
    return None


if os.environ.get("FENCE4"):
    for d in sys.argv[1:]:
        r = stage(d)
        if r is None:
            continue
        cs, lock, comp, verdict = r
        if len(cs) < 4 or comp is None:
            continue
        f = fence4(d)
        print(f"{verdict} {'/'.join(d.rstrip('/').split('/')[-3:])} f3cb={cs[2][2]-cs[2][1]:+.1f} f4cb={cs[3][2]-cs[3][1]:+.1f} fence4={f if f is None else round(f,1)} lock={lock-cs[3][1]:+.1f} comp={comp-cs[3][1]:+.1f}")
