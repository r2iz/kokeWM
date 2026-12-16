#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Per run: for each buffer commit, ms from commit to its frame callback done (host
protocol clock), and ms from commit to kokeWM's fence signal (FLAKE log)."""
import re
import sys

def parse(path):
    lines = open(path, errors="replace").read().splitlines()
    frames = []  # dicts: t_commit, cb, t_done, buf, damage
    pending = {}
    cur = {}
    flake = []
    for l in lines:
        m = re.match(r"\[\s*(\d+\.\d+)\]\[rs\] (->|<-) (.*)", l)
        if m:
            t = float(m.group(1)); d = m.group(2); msg = m.group(3)
            a = re.match(r"wl_surface@10\.attach\((wl_buffer@\d+)", msg)
            if a: cur["buf"] = a.group(1)
            dm = re.match(r"wl_surface@10\.damage_buffer\((.*)\)", msg)
            if dm: cur["damage"] = dm.group(1)
            f = re.match(r"wl_surface@10\.frame\((wl_callback@\d+)\)", msg)
            if f: cur["cb"] = f.group(1)
            if msg.startswith("wl_surface@10.commit()"):
                if "buf" in cur:
                    cur["t_commit"] = t
                    frames.append(cur)
                    if "cb" in cur:
                        pending[cur["cb"]] = cur
                cur = {}
            dn = re.match(r"(wl_callback@\d+)\.done", msg)
            if dn and d == "<-" and dn.group(1) in pending:
                pending.pop(dn.group(1))["t_done"] = t
            continue
        m = re.search(r"FLAKE fence signaled id=HostBufferId\((\d+)\) done=\S+ after_commit_ms=([0-9.]+)", l)
        if m:
            flake.append(float(m.group(2)))
        m = re.search(r"FLAKE commit .*reached_before=(\w+) reached_after=(\w+) resv_read_pending=(\S+)", l)
        if m:
            pass
    return frames, flake

for path in sys.argv[1:]:
    frames, flake = parse(path)
    out = []
    for i, f in enumerate(frames):
        done = f.get("t_done")
        cb = f"{done - f['t_commit']:.1f}" if done else "-"
        out.append(f"f{i+1}:{f['buf'].split('@')[1]}[{f.get('damage','')}] cb+{cb}")
    print(path.split("/")[-3] if path.count("/") > 2 else path, " ".join(out), "fences+", ",".join(f"{x:.0f}" for x in flake))
