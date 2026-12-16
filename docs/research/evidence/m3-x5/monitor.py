#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Records every message on a bus as JSON lines (X5, m3-plan 3 の 14).

    monitor.py ADDRESS OUT

Connects to the bus at ADDRESS only (never a default bus), becomes a monitor
(org.freedesktop.DBus.Monitoring.BecomeMonitor), and appends one JSON object per message to
OUT until it is terminated. A file descriptor is recorded as the string "<fd>".
"""

import json
import signal
import sys
import time

import dbus
import dbus.lowlevel
import dbus.mainloop.glib
from gi.repository import GLib

KINDS = {
    dbus.lowlevel.MESSAGE_TYPE_METHOD_CALL: "call",
    dbus.lowlevel.MESSAGE_TYPE_METHOD_RETURN: "return",
    dbus.lowlevel.MESSAGE_TYPE_ERROR: "error",
    dbus.lowlevel.MESSAGE_TYPE_SIGNAL: "signal",
}


def plain(value):
    """A D-Bus value as plain JSON."""
    if isinstance(value, dbus.types.UnixFd):
        return "<fd>"
    if isinstance(value, (dbus.Dictionary, dict)):
        return {str(plain(k)): plain(v) for k, v in value.items()}
    if isinstance(value, (dbus.Array, dbus.Struct, list, tuple)):
        if isinstance(value, dbus.Array) and value.signature == "y":
            return "<%d bytes>" % len(value)
        return [plain(v) for v in value]
    if isinstance(value, dbus.Boolean):
        return bool(value)
    if isinstance(value, (dbus.Byte, dbus.Int16, dbus.Int32, dbus.Int64, dbus.UInt16,
                          dbus.UInt32, dbus.UInt64)):
        return int(value)
    if isinstance(value, dbus.Double):
        return float(value)
    if isinstance(value, dbus.ObjectPath):
        return str(value)
    if isinstance(value, (dbus.String, str)):
        return str(value)
    if isinstance(value, dbus.Signature):
        return "sig:" + str(value)
    return repr(value)


def main():
    address, out_path = sys.argv[1], sys.argv[2]
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.bus.BusConnection(address)
    out = open(out_path, "a", buffering=1)
    start = time.monotonic()

    def record(_bus, message):
        kind = KINDS.get(message.get_type(), "other")
        try:
            args = [plain(a) for a in message.get_args_list(byte_arrays=False)]
        except Exception as e:  # an argument python-dbus cannot read
            args = ["<unreadable %s>" % type(e).__name__]
        entry = {
            "t": round(time.monotonic() - start, 3),
            "kind": kind,
            "serial": message.get_serial(),
            "reply_serial": message.get_reply_serial() if kind in ("return", "error") else None,
            "sender": message.get_sender(),
            "dest": message.get_destination(),
            "path": message.get_path(),
            "iface": message.get_interface(),
            "member": message.get_member(),
            "error": message.get_error_name() if kind == "error" else None,
            "sig": message.get_signature(),
            "no_auto_start": bool(message.get_auto_start() is False),
            "args": args,
        }
        out.write(json.dumps(entry, ensure_ascii=False) + "\n")

    bus.add_message_filter(record)
    bus.call_blocking("org.freedesktop.DBus", "/org/freedesktop/DBus",
                      "org.freedesktop.DBus.Monitoring", "BecomeMonitor", "asu", ([], 0))
    out.write(json.dumps({"t": 0.0, "kind": "monitor-ready"}) + "\n")
    loop = GLib.MainLoop()
    signal.signal(signal.SIGTERM, lambda *_: loop.quit())
    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, lambda *_: loop.quit() or False)
    loop.run()
    out.flush()


if __name__ == "__main__":
    main()
