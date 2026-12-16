#!/usr/bin/env python3
# Checks the xdg configure/ack ordering recorded in a nested-spike log (m1a-plan "configure と ack"):
#  - an ack in a buffer commit names a pending serial whose target equals that commit's viewport
#    destination, and no newer pending serial has the same target (only the newest match is acked);
#  - a buffer commit without an ack leaves no pending serial of its destination behind;
#  - a bufferless ack names the newest pending serial whose target equals the current surface size;
#  - nothing is still pending when the client exits (SUMMARY line).
# Usage: check_acks.py spike.log [--stacked-after LINE]
# Prints one "ack-check ..." line (plus the failures); exit 1 on any failure.
import re
import sys
from dataclasses import dataclass, field

CONFIGURE = re.compile(r"^configure serial=(\d+) .*-> target (\d+)x(\d+) ")
COMMIT = re.compile(r"^commit .*\bdst=(\d+)x(\d+) .*\back=(None|Some\((\d+)\))")
BUFFERLESS = re.compile(r"^bufferless commit ack=(\d+)")


@dataclass
class Result:
    failures: list = field(default_factory=list)
    configures: int = 0
    buffer_acks: int = 0
    bufferless_acks: int = 0
    # (line, serial, configures pending when it was acked) for acks taken with >= 2 pending
    stacked: list = field(default_factory=list)


def check(lines):
    r = Result()
    pending = []  # [(serial, (w, h))] in arrival order
    surface = None
    summary = False

    def take(n, serial, size, what):
        serials = [p[0] for p in pending]
        if serial not in serials:
            r.failures.append(f"line {n}: {what} ack of serial {serial} that is not pending {serials}")
            return
        i = serials.index(serial)
        if pending[i][1] != size:
            t = pending[i][1]
            r.failures.append(f"line {n}: {what} ack of serial {serial} (target {t[0]}x{t[1]}) on size {size[0]}x{size[1]}")
        newer = [p[0] for p in pending[i + 1:] if p[1] == size]
        if newer:
            r.failures.append(f"line {n}: {what} ack of serial {serial} although newer matching serial {newer[-1]} is pending")
        if len(pending) >= 2:
            r.stacked.append((n, serial, len(pending)))
        del pending[:i + 1]

    for n, line in enumerate(lines, 1):
        if m := CONFIGURE.match(line):
            r.configures += 1
            pending.append((int(m[1]), (int(m[2]), int(m[3]))))
        elif m := COMMIT.match(line):
            dst = (int(m[1]), int(m[2]))
            if m[4] is not None:
                r.buffer_acks += 1
                take(n, int(m[4]), dst, "buffer")
            else:
                missed = [p[0] for p in pending if p[1] == dst or surface is None]
                if missed:
                    r.failures.append(f"line {n}: missed ack: commit dst {dst[0]}x{dst[1]} without ack while {missed} pending")
            surface = dst
        elif m := BUFFERLESS.match(line):
            r.bufferless_acks += 1
            if surface is None:
                r.failures.append(f"line {n}: bufferless ack before the first buffer")
            else:
                take(n, int(m[1]), surface, "bufferless")
        elif line.startswith("SUMMARY"):
            summary = True
    if not summary:
        r.failures.append("no SUMMARY line (client did not exit cleanly)")
    elif pending:
        r.failures.append(f"serials still pending at exit: {[p[0] for p in pending]}")
    return r


def main():
    path = sys.argv[1]
    after = int(sys.argv[3]) if len(sys.argv) > 3 and sys.argv[2] == "--stacked-after" else 0
    r = check(open(path, errors="replace").read().splitlines())
    later = [s for s in r.stacked if s[0] > after]
    status = "ok" if not r.failures else f"FAIL ({len(r.failures)})"
    print(f"ack-check {status}: configures={r.configures} buffer_acks={r.buffer_acks} "
          f"bufferless_acks={r.bufferless_acks} stacked_acks={len(r.stacked)} "
          f"stacked_acks_after_line_{after}={len(later)} "
          f"max_pending_at_ack={max((s[2] for s in r.stacked), default=1)}")
    for s in later:
        print(f"  stacked ack line={s[0]} serial={s[1]} pending={s[2]}")
    for f in r.failures:
        print(f"  {f}")
    sys.exit(1 if r.failures else 0)


if __name__ == "__main__":
    main()
