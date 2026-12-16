#!/usr/bin/env python3
"""X4 measurement driver. Runs one section; the caller wraps it in flock + capped.sh (+ nice).

    measure.py SECTION TAG
SECTION: cold | warm | alc | latency | rss | quick (the no-nice subset)
TAG: a results subdirectory (nice19, nice0)
"""
import json
import math
import os
import socket
import subprocess
import sys
import threading
import time

X4 = os.path.dirname(os.path.abspath(__file__))
DLL = {
    "nuget": f"{X4}/X4.Spike/bin/Release/net10.0/X4.Spike.dll",
    "sdk": f"{X4}/X4.SdkRoslyn/bin/Release/net10.0/X4.SdkRoslyn.dll",
}
ENV = dict(os.environ)
for k in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    ENV.pop(k, None)
ENV.update({
    "DOTNET_CLI_TELEMETRY_OPTOUT": "1",
    "DOTNET_NOLOGO": "1",
    "DOTNET_EnableDiagnostics": "0",
    "TMPDIR": f"{X4}/tmp",
    "X4_POLICIES": f"{X4}/policies",
})


def loadavg():
    with open("/proc/loadavg") as f:
        return f.read().split()[:3]


NICE = []


class Peer:
    """kokeWM's end, outside .NET: every 10 ms a 64-byte request, then the 40-byte answer, timed."""

    def __init__(self):
        self.mine, self.theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
        os.set_inheritable(self.theirs.fileno(), True)
        self.phase = "start"
        self.samples = []
        self.thread = threading.Thread(target=self.run, daemon=True)

    def run(self):
        period = 0.010
        nxt = time.monotonic()
        request = bytes(64)
        try:
            while True:
                nxt += period
                wait = nxt - time.monotonic()
                if wait > 0:
                    time.sleep(wait)
                phase = self.phase
                t0 = time.monotonic_ns()
                self.mine.sendall(request)
                got = 0
                while got < 40:
                    chunk = self.mine.recv(40 - got)
                    if not chunk:
                        return
                    got += len(chunk)
                self.samples.append((phase, (time.monotonic_ns() - t0) / 1e6))
        except OSError:
            return

    def stats(self):
        by = {}
        for phase, ms in self.samples:
            by.setdefault(phase, []).append(ms)
        result = {}
        for phase, xs in by.items():
            xs.sort()

            def p(q):
                return round(xs[max(0, min(len(xs) - 1, math.ceil(q * len(xs)) - 1))], 3)

            result[phase] = {"n": len(xs), "p50": p(.5), "p90": p(.9), "p99": p(.99), "p999": p(.999),
                             "max": round(xs[-1], 3), "over10": sum(x > 10 for x in xs),
                             "over50": sum(x > 50 for x in xs)}
        return result


def spawn(which, *args, peer=None):
    """Runs one spike process; returns (ms from spawn to each stdout line, the last JSON line)."""
    env = dict(ENV)
    fds = ()
    if peer is not None:
        env["X4_PEER_FD"] = str(peer.theirs.fileno())
        fds = (peer.theirs.fileno(),)
    t0 = time.monotonic_ns()
    p = subprocess.Popen([*NICE, "dotnet", DLL[which], *args], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                         env=env, text=True, pass_fds=fds)
    if peer is not None:
        peer.theirs.close()
    marks = {}
    last = None
    for line in p.stdout:
        now = time.monotonic_ns()
        line = line.strip()
        if line in ("main", "done"):
            marks[line] = (now - t0) / 1e6
            if line == "main" and peer is not None:
                peer.thread.start()
        elif line.startswith("phase "):
            if peer is not None:
                peer.phase = line[6:]
        elif line.startswith("{"):
            last = json.loads(line)
    err = p.stderr.read()
    p.wait()
    if peer is not None:
        peer.thread.join(2)
        peer.mine.close()
        last["peerRoundTripMs"] = peer.stats()
    marks["exit"] = (time.monotonic_ns() - t0) / 1e6
    if p.returncode != 0:
        raise RuntimeError(f"{which} {args} exited {p.returncode}: {err[-2000:]}")
    return marks, last


def out(tag, section):
    d = f"{X4}/results/{tag}"
    os.makedirs(d, exist_ok=True)
    return open(f"{d}/{section}.jsonl", "a")


def record(f, **row):
    row["loadavg"] = loadavg()
    row["at"] = time.strftime("%Y-%m-%dT%H:%M:%S")
    f.write(json.dumps(row) + "\n")
    f.flush()


def cold(tag, plan):
    with out(tag, "cold") as f:
        for which, args, n in plan:
            spawn(which, *args)  # page cache
            for i in range(n):
                marks, result = spawn(which, *args)
                record(f, which=which, args=list(args), i=i, marks=marks, result=result)
                print(which, args, i, marks, flush=True)


def single(tag, section, plan):
    with out(tag, section) as f:
        for which, args in plan:
            marks, result = spawn(which, *args, peer=Peer() if args[0] == "latency" else None)
            record(f, which=which, args=list(args), marks=marks, result=result)
            print(section, which, args, marks, flush=True)


LATENCY = [
    ("none", "true", "false", "false"),
    ("pool", "true", "false", "false"),
    ("pool", "false", "false", "false"),
    ("thread", "true", "false", "false"),
    ("thread", "false", "false", "false"),
    ("thread", "false", "true", "false"),
    ("thread", "false", "false", "true"),
]


def latency_plan(reps, seconds):
    plan = []
    for _ in range(reps):
        for where, cb, nice, cycle in LATENCY:
            plan.append(("nuget", ("latency", "--where", where, "--cb", cb, "--nice", nice, "--cycle", cycle,
                                   "--seconds", str(seconds))))
    return plan


def main():
    section, tag = sys.argv[1], sys.argv[2]
    if tag == "nice19":
        NICE.extend(["nice", "-n", "19"])
    print("loadavg", loadavg(), "driver nice", os.nice(0), "child", NICE, flush=True)
    if section == "cold":
        cold(tag, [
            ("nuget", ("cold", "--refs", "pack"), 20),
            ("nuget", ("cold", "--refs", "tpa"), 20),
            ("nuget", ("cold", "--refs", "pack", "--cb", "false"), 10),
            ("nuget", ("cold", "--refs", "pack", "--load", "true"), 10),
            ("sdk", ("cold", "--refs", "pack"), 10),
            ("sdk", ("cold", "--refs", "tpa"), 10),
        ])
    elif section == "warm":
        single(tag, "warm", [
            ("nuget", ("warm", "--refs", "pack", "--cb", "true", "--n", "300")),
            ("nuget", ("warm", "--refs", "pack", "--cb", "false", "--n", "300")),
            ("nuget", ("warm", "--refs", "pack", "--cb", "true", "--incremental", "true", "--n", "300")),
            ("nuget", ("warm", "--refs", "tpa", "--cb", "true", "--n", "300")),
            ("sdk", ("warm", "--refs", "pack", "--cb", "true", "--n", "300")),
        ])
    elif section == "alc":
        single(tag, "alc", [
            ("nuget", ("alc", "--refs", "pack", "--gens", "50")),
            ("nuget", ("alc", "--refs", "pack", "--gens", "50", "--keep", "true")),
            ("nuget", ("alc", "--refs", "pack", "--gens", "20", "--census", "inline")),
        ])
    elif section == "alc300":
        single(tag, "alc300", [
            ("nuget", ("alc", "--refs", "pack", "--gens", "300")),
            ("nuget", ("alc", "--refs", "pack", "--gens", "300", "--keep", "true")),
        ])
    elif section == "alc1000":
        single(tag, "alc1000", [
            ("nuget", ("alc", "--refs", "pack", "--gens", "1000", "--load", "false")),
            ("nuget", ("alc", "--refs", "pack", "--gens", "1000")),
        ])
    elif section == "latency":
        single(tag, "latency", latency_plan(3, 15))
    elif section == "rss":
        single(tag, "rss", [("nuget", ("rss", "--refs", "pack"))] * 3 + [("nuget", ("rss", "--refs", "tpa"))])
    elif section == "latency-quick":
        single(tag, "latency", latency_plan(1, 10))
    elif section == "quick":
        cold(tag, [("nuget", ("cold", "--refs", "pack"), 10), ("sdk", ("cold", "--refs", "pack"), 5)])
        single(tag, "warm", [("nuget", ("warm", "--refs", "pack", "--cb", "true", "--n", "300"))])
        single(tag, "latency", latency_plan(1, 10))
    else:
        raise SystemExit(f"unknown section {section}")
    print("loadavg", loadavg(), flush=True)


if __name__ == "__main__":
    main()
