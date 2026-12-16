#!/usr/bin/env python3
"""Summarises results/<tag>/*.jsonl into the tables of README.md: analyze.py [TAG...]"""
import json
import math
import os
import sys

X4 = os.path.dirname(os.path.abspath(__file__))


def rows(tag, section):
    path = f"{X4}/results/{tag}/{section}.jsonl"
    if not os.path.exists(path):
        return []
    return [json.loads(line) for line in open(path)]


def pct(xs, p):
    xs = sorted(xs)
    return xs[max(0, min(len(xs) - 1, math.ceil(p * len(xs)) - 1))]


def s(xs):
    return f"{pct(xs, .5):.0f} / {pct(xs, .95):.0f} / {max(xs):.0f}"


def cold(tag):
    print(f"\n## cold ({tag}) — median / p95 / max ms")
    print("| roslyn | args | n | spawn→main | main→compiled(in) | emit | refs | spawn→done | RssKB at done |")
    groups = {}
    for r in rows(tag, "cold"):
        groups.setdefault((r["which"], " ".join(r["args"][1:])), []).append(r)
    for (which, args), rs in groups.items():
        main = [r["marks"]["main"] for r in rs]
        done = [r["marks"]["done"] for r in rs]
        res = [r["result"] for r in rs]
        inner = [x.get("mainToCompiledMs") or x.get("mainToReadyMs") for x in res]
        emit = [(x.get("compile") or x["step"]["compile"])["emitMs"] for x in res]
        refs = [x["refsMs"] for x in res]
        rss = [x["rss"]["VmRSS"] for x in res]
        diag = res[0].get("compile") or res[0]["step"]["compile"]
        print(f"| {which} | {args} | {len(rs)} | {s(main)} | {s(inner)} | {s(emit)} | {s(refs)} | {s(done)} | {pct(rss, .5)} "
              f"(err {diag['errors']}, warn {diag['warnings']}, refs {res[0]['refCount']}) |")
        if "step" in res[0]:
            st = [x["step"] for x in res]
            print(f"|   load/factory/probe | | | {s([x['loadMs'] for x in st])} | {s([x['factoryMs'] for x in st])} | {s([x['probeMs'] for x in st])} | | | |")


def warm(tag):
    print(f"\n## warm ({tag}) — ms")
    print("| roslyn | args | first | 2nd | 2–10 p50 | 11–50 p50/p95 | 51+ p50 / p95 / max | error p50 | throw p50 | RssKB |")
    for r in rows(tag, "warm"):
        x = r["result"]
        st = x["steady"]
        v = x["variants"]
        print(f"| {r['which']} | {' '.join(r['args'][1:])} | {x['first']['totalMs']:.0f} | {x['second']:.0f} | "
              f"{x['iter2to10']['p50']:.1f} | {x['iter11to50']['p50']:.1f}/{x['iter11to50']['p95']:.1f} | "
              f"{st['p50']:.1f} / {st['p95']:.1f} / {st['max']:.1f} | {v['error']['totalMs']['p50']:.1f} | "
              f"{v['throw-callback']['totalMs']['p50']:.1f} | {x['rss']['VmRSS']} |")
        print(f"|   error diag: {v['error']['result']['diagnostics'][:1]} |")


def slope(points):
    n = len(points)
    mx = sum(p[0] for p in points) / n
    my = sum(p[1] for p in points) / n
    return sum((p[0] - mx) * (p[1] - my) for p in points) / sum((p[0] - mx) ** 2 for p in points)


def alc(tag, section="alc"):
    print(f"\n## {section} ({tag})")
    for r in rows(tag, section):
        x = r["result"]
        gens = x["rows"]
        act = [g for g in gens if g["outcome"] == "activated"]
        rss = [g["rss"]["VmRSS"] for g in gens]
        unload = [g["unloadMs"] for g in gens if "unloadMs" in g]
        rounds = [g["unloadRounds"] for g in gens if "unloadRounds" in g]
        replace = [g["replaceMs"] for g in gens[1:]]
        print(f"- args {' '.join(r['args'][1:])}: keep={x['keep']} census={x.get('census')} activated={len(act)} "
              f"mismatches={x['mismatches']} uncollected-in-step={x['uncollected']} alive-at-end={x['aliveAtEnd']} "
              f"(sweep {x['sweepRounds']} rounds)")
        print(f"  outcomes: {[(g['gen'], g['outcome'], g['error'][:50]) for g in gens if g['outcome'] not in ('activated', 'compiled-only')]}")
        if unload:
            print(f"  unload rounds {sorted(set(rounds))}, unload ms {s(unload)}; replace ms (gen 2+) {s(replace)}")
        print(f"  RSS KB: before {x['before']['VmRSS']} gen1 {rss[0]} gen10 {rss[9] if len(rss) > 9 else '-'} "
              f"gen25 {rss[24] if len(rss) > 24 else '-'} last {rss[-1]} after {x['after']['VmRSS']}; "
              f"growth gen2→last {rss[-1] - rss[1]} KB; GC heap KB gen2 {gens[1]['rss']['GcHeapKB']} last {gens[-1]['rss']['GcHeapKB']}")
        if len(gens) >= 300:
            marks = [g for g in gens if g["gen"] in (2, 50, 100, 300, 600, 1000)]
            print("  VmRSS/RssAnon/RssShmem/GcHeap KB at gens: " + "; ".join(
                f"{g['gen']}: {g['rss']['VmRSS']}/{g['rss']['RssAnon']}/{g['rss'].get('RssShmem', '-')}/{g['rss']['GcHeapKB']}" for g in marks))
            for lo, hi in ((50, 300), (300, 600), (600, 1000)):
                pts = [(g["gen"], g["rss"]["VmRSS"]) for g in gens if lo <= g["gen"] <= hi]
                if len(pts) > 10:
                    print(f"  VmRSS slope gens {lo}-{hi}: {slope(pts):.1f} KB/gen")
        st = [g["loadMs"] for g in act[1:]]
        fa = [g["factoryMs"] for g in act[1:]]
        pr = [g["probeMs"] for g in act[1:]]
        if st:
            print(f"  load {s(st)} factory {s(fa)} probe {s(pr)} ms")


def latency(tag):
    print(f"\n## latency ({tag}) — ms, pooled over repetitions: p50 (max over runs) / p99 (max over runs) / p99.9 / max, (#>10ms, #>50ms)")
    groups = {}
    for r in rows(tag, "latency"):
        a = r["args"]
        key = " ".join(a[1:a.index("--seconds")])
        groups.setdefault(key, []).append(r["result"])

    def agg(stats):
        n = sum(x["n"] for x in stats)
        return (f"n={n} {max(x['p50'] for x in stats):.2f} / {max(x['p99'] for x in stats):.2f} / "
                f"{max(x['p999'] for x in stats):.2f} / {max(x['max'] for x in stats):.2f} "
                f"({sum(x['over10'] for x in stats)},{sum(x['over50'] for x in stats)})")

    for key, rs in groups.items():
        print(f"\n### {key}  (runs={len(rs)}; cold compile ms {[round(x['coldCompileMs']) for x in rs]}; "
              f"warm compile p50 {[x['warmCompileMs'].get('p50') for x in rs]} p99 {[x['warmCompileMs'].get('p99') for x in rs]}; "
              f"iterations {[x['iterations'] for x in rs]}; uncollected {[x['uncollected'] for x in rs]})")
        for phase in ("baseline", "idle", "cold", "warm"):
            ph = [x["phases"][phase] for x in rs if phase in x["phases"]]
            if not ph:
                continue
            peer = [x["peerRoundTripMs"][phase] for x in rs if phase in x.get("peerRoundTripMs", {})]
            gc = [p["gc"] for p in ph]
            seen = [p["gcSeen"] for p in ph]
            secs = {"baseline": 3}.get(phase)
            print(f"- {phase}: kokeWM-peer RTT {agg(peer) if peer else '-'}")
            print(f"    pool delay (from schedule) {agg([p['poolDelayMs'] for p in ph])}; from post max "
                  f"{max(p['poolDelayFromPostMs']['max'] for p in ph):.2f}")
            print(f"    GC g0/g1/g2 {sum(g.get('gen0', 0) for g in gc)}/{sum(g.get('gen1', 0) for g in gc)}/{sum(g.get('gen2', 0) for g in gc)} "
                  f"pause total {sum(g.get('pauseTotalMs', 0) for g in gc):.1f} ms; max single pause seen {max(x['maxPauseMs'] for x in seen):.1f}")


def rss(tag):
    print(f"\n## rss ({tag}) — VmRSS / RssAnon / RssFile KB, threads")
    for r in rows(tag, "rss"):
        x = r["result"]
        print(f"- refs {x['refs']}: " + "; ".join(
            f"{k} {v['VmRSS']}/{v['RssAnon']}/{v['RssFile']} t{v['Threads']} heap {v['GcHeapKB']}" for k, v in x["points"].items()))


for tag in sys.argv[1:] or ["nice19", "nice0"]:
    cold(tag)
    warm(tag)
    alc(tag)
    alc(tag, "alc300")
    alc(tag, "alc1000")
    latency(tag)
    rss(tag)
