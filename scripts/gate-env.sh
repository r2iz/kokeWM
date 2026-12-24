# SPDX-License-Identifier: GPL-3.0-or-later
# The environment of the quality gates (m3-plan Z12, B10-06): sourced by check.sh, check-cs.sh
# and check-gpu.sh on the line right after their memory cap, from the repository root,
# before anything is built or run. What the gates run gets a runtime directory of its own,
# target/gate-run (0700: neither target/ itself nor a parent of the e2e's target/e2e-rt),
# and a session and a system bus address in it on which nobody listens, so that no test,
# doctest or build script reaches the user's session bus, the machine's system bus (logind)
# or the runtime directory (sockets, PipeWire) by their defaults; no display reaches them
# either. HOME stays: the offline gates read
# rustup's proxy, ~/.cargo and ~/.nuget/packages (B10-UD3).
# shellcheck shell=bash

gate_run=$PWD/target/gate-run
# Only a directory of the user's own, made here, and a socket at each bus (Codex's C4-01): a
# symlink at either, or another kind of file, is refused before anything is made, opened or
# removed through it.
if [[ -L $gate_run || (-e $gate_run && ! (-d $gate_run && -O $gate_run)) ]]; then
  echo "gate-env: refuses $gate_run: not a directory of this user's (a symlink or another" \
    "kind of file); remove it" >&2
  unset gate_run
  return 1
fi
mkdir -p "$gate_run"
chmod 0700 "$gate_run"
for gate_bus in "$gate_run/bus" "$gate_run/system-bus"; do
  if [[ -L $gate_bus || (-e $gate_bus && ! -S $gate_bus) ]]; then
    echo "gate-env: refuses $gate_bus: not a socket (a symlink or another kind of file);" \
      "remove it" >&2
    unset gate_run gate_bus
    return 1
  fi
  # A socket a run left where the bus would be: nothing may listen there.
  rm -f "$gate_bus"
done
export XDG_RUNTIME_DIR=$gate_run
export DBUS_SESSION_BUS_ADDRESS=unix:path=$gate_run/bus
export DBUS_SYSTEM_BUS_ADDRESS=unix:path=$gate_run/system-bus
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY gate_run gate_bus
