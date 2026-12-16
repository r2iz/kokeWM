#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Spike X3: a stand-in X server socket at a private path (DISPLAY=<path>, libxcb >= 1.17).
# It never answers: it logs each connection (time, peer pid and comm, the setup request's
# first bytes), holds it for HOLD seconds, then closes it, so the client's connect fails.
#   fake-x.py SOCKET_PATH HOLD_SECONDS
import datetime, os, socket, struct, sys, threading, time

path, hold = sys.argv[1], float(sys.argv[2])
t0 = time.monotonic()

def log(msg):
    utc = datetime.datetime.now(datetime.timezone.utc).strftime("%H:%M:%S.%f")
    print(f"[{utc}] FAKEX +{(time.monotonic() - t0) * 1000:8.1f}ms {msg}", flush=True)

def serve(conn, n):
    creds = conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
    pid, _uid, _gid = struct.unpack("3i", creds)
    try:
        comm = open(f"/proc/{pid}/comm").read().strip()
    except OSError:
        comm = "?"
    conn.settimeout(hold if hold > 0 else 0.5)
    try:
        head = conn.recv(64)
    except OSError:
        head = b""
    log(f"conn {n} from pid {pid} ({comm}): {len(head)} setup bytes, byte order {head[:1]!r}")
    if hold > 0:
        time.sleep(max(0.0, hold - 0.0))
    conn.close()
    log(f"conn {n} closed")

if os.path.exists(path):
    os.unlink(path)
srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
srv.bind(path)
srv.listen(8)
log(f"listening on {path}, hold {hold}s")
n = 0
while True:
    conn, _ = srv.accept()
    n += 1
    log(f"accept {n}")
    threading.Thread(target=serve, args=(conn, n), daemon=True).start()
