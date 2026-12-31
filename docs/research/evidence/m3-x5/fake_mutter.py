#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The X5 fake Mutter (m3-plan 3 の 14): the D-Bus faces of Mutter and GNOME Shell that
kokeWM plans to offer xdp-gnome 50 (m3-plan 4.4), and nothing else.

    fake_mutter.py ADDRESS LOG [FLAG...]

Takes its names on the bus at ADDRESS (never a default bus) with DO_NOT_QUEUE, answers as
kokeWM's surfaces would, and appends one JSON object per call it receives to LOG. Written
for the spike from the method names and signatures X5 read off a headless mutter 50.5 by
introspection and off the interface files gnome-shell installs; no code or definition file
of mutter or GNOME Shell is copied (ADR-001).

FLAGs:
  --no-service-channel  without org.gnome.Mutter.ServiceChannel
  --no-shell            without org.gnome.Shell (its ShellVersion property)
  --interactive=MODE    InteractiveScreenshot: notsupported (the plan's answer until M6,
                        the default), cancel (returns false), ok (a file)
  --monitor=CONNECTOR   the one monitor's connector (default X5-1)
  --switchable          the list of windows ends with the item of a switchable share (ADR-051)

The one monitor is 1280x720 at 60 Hz, and the one window an ordinary one. A ScreenCast
stream is a videotestsrc node created in the sandbox's PipeWire when the session starts.
"""

import json
import os
import socket
import struct
import subprocess
import sys
import threading
import time
import zlib

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

ADDRESS, LOG = sys.argv[1], sys.argv[2]
FLAGS = sys.argv[3:]
NO_SERVICE_CHANNEL = "--no-service-channel" in FLAGS
NO_SHELL = "--no-shell" in FLAGS
SWITCHABLE = "--switchable" in FLAGS
INTERACTIVE = next((f.split("=", 1)[1] for f in FLAGS if f.startswith("--interactive=")),
                   "notsupported")
CONNECTOR = next((f.split("=", 1)[1] for f in FLAGS if f.startswith("--monitor=")), "X5-1")
WIDTH, HEIGHT = 1280, 720

PROPS = "org.freedesktop.DBus.Properties"
SC = "org.gnome.Mutter.ScreenCast"
DC = "org.gnome.Mutter.DisplayConfig"
SCH = "org.gnome.Mutter.ServiceChannel"
INTRO = "org.gnome.Shell.Introspect"
SHOT = "org.gnome.Shell.Screenshot"
SHELL = "org.gnome.Shell"
NOT_SUPPORTED = "org.freedesktop.DBus.Error.NotSupported"

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from monitor import plain  # noqa: E402

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
BUS = dbus.bus.BusConnection(ADDRESS)
OUT = open(LOG, "a", buffering=1)
START = time.monotonic()


def record(iface, member, args, sender, **extra):
    entry = {"t": round(time.monotonic() - START, 3), "iface": iface, "member": member,
             "args": [plain(a) for a in args], "sender": str(sender)}
    entry.update(extra)
    OUT.write(json.dumps(entry, ensure_ascii=False) + "\n")


class NotSupported(dbus.DBusException):
    _dbus_error_name = NOT_SUPPORTED


class Face(dbus.service.Object):
    """An object with properties (Get, GetAll, Set) per interface, recorded."""

    def __init__(self, path, props=None):
        super().__init__(BUS, path)
        self.path = path
        self.props = props or {}

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v", sender_keyword="sender")
    def Get(self, iface, name, sender=None):
        record(PROPS, "Get", [iface, name], sender, path=self.path)
        try:
            return self.props[iface][name]
        except KeyError:
            raise dbus.DBusException("no property %s.%s" % (iface, name),
                                     name="org.freedesktop.DBus.Error.InvalidArgs")

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}", sender_keyword="sender")
    def GetAll(self, iface, sender=None):
        record(PROPS, "GetAll", [iface], sender, path=self.path)
        return dbus.Dictionary(self.props.get(iface, {}), signature="sv")

    @dbus.service.method(PROPS, in_signature="ssv", sender_keyword="sender")
    def Set(self, iface, name, value, sender=None):
        record(PROPS, "Set", [iface, name, value], sender, path=self.path)
        raise dbus.DBusException("read-only", name="org.freedesktop.DBus.Error.PropertyReadOnly")

    @dbus.service.signal(PROPS, signature="sa{sv}as")
    def PropertiesChanged(self, iface, changed, invalidated):
        pass


# PipeWire --------------------------------------------------------------------------------

def pipewire_node(name):
    """Creates a lingering videotestsrc node `name` in the sandbox's PipeWire; its id."""
    done = subprocess.run(["pw-cli", "create-node", "adapter",
                           "{ factory.name=videotestsrc node.name=%s media.class=Video/Source "
                           "object.linger=true }" % name], capture_output=True, timeout=10)
    if done.returncode != 0:
        raise RuntimeError("pw-cli create-node: %s %s" % (done.stdout, done.stderr))
    for _ in range(50):
        dump = json.loads(subprocess.run(["pw-dump"], check=True, capture_output=True,
                                         timeout=10).stdout or "[]")
        for obj in dump:
            props = (obj.get("info") or {}).get("props") or {}
            if obj.get("type", "").endswith(":Node") and props.get("node.name") == name:
                return int(obj["id"])
        time.sleep(0.1)
    raise RuntimeError("no node " + name)


# ScreenCast -----------------------------------------------------------------------------

COUNTS = {"session": 0, "stream": 0}


class Stream(Face):
    def __init__(self, params):
        COUNTS["stream"] += 1
        self.n = COUNTS["stream"]
        super().__init__("/org/gnome/Mutter/ScreenCast/Stream/u%d" % self.n,
                         {SC + ".Stream": {"Parameters": dbus.Dictionary(params, signature="sv")}})
        self.node = None

    @dbus.service.signal(SC + ".Stream", signature="u")
    def PipeWireStreamAdded(self, node_id):
        record(SC + ".Stream", "PipeWireStreamAdded(emitted)", [node_id], "fake", path=self.path)

    def start(self):
        self.node = pipewire_node("x5-fake-stream-%d" % self.n)
        self.PipeWireStreamAdded(dbus.UInt32(self.node))

    def stop(self):
        # The node stays until the sandbox's PipeWire ends: destroying a videotestsrc
        # adapter there trips an assertion in PipeWire's loop (README, "道具の注意").
        self.remove_from_connection()


class Session(Face):
    def __init__(self, properties):
        COUNTS["session"] += 1
        super().__init__("/org/gnome/Mutter/ScreenCast/Session/u%d" % COUNTS["session"])
        self.streams = []
        self.properties = properties

    def add(self, params):
        stream = Stream(params)
        self.streams.append(stream)
        return dbus.ObjectPath(stream.path)

    @dbus.service.method(SC + ".Session", sender_keyword="sender")
    def Start(self, sender=None):
        record(SC + ".Session", "Start", [], sender, path=self.path)
        for stream in self.streams:
            GLib.idle_add(lambda s=stream: s.start() or False)

    @dbus.service.method(SC + ".Session", sender_keyword="sender")
    def Stop(self, sender=None):
        record(SC + ".Session", "Stop", [], sender, path=self.path)
        GLib.idle_add(self.close)

    def close(self):
        for stream in self.streams:
            stream.stop()
        self.Closed()
        self.remove_from_connection()
        return False

    @dbus.service.signal(SC + ".Session", signature="")
    def Closed(self):
        record(SC + ".Session", "Closed(emitted)", [], "fake", path=self.path)

    @dbus.service.method(SC + ".Session", in_signature="sa{sv}", out_signature="o",
                         sender_keyword="sender")
    def RecordMonitor(self, connector, properties, sender=None):
        record(SC + ".Session", "RecordMonitor", [connector, properties], sender, path=self.path)
        if connector != CONNECTOR:
            raise dbus.DBusException("unknown monitor " + connector,
                                     name="org.freedesktop.DBus.Error.Failed")
        return self.add({"position": dbus.Struct((0, 0), signature="ii"),
                         "size": dbus.Struct((WIDTH, HEIGHT), signature="ii"),
                         "output-name": dbus.String(CONNECTOR)})

    @dbus.service.method(SC + ".Session", in_signature="a{sv}", out_signature="o",
                         sender_keyword="sender")
    def RecordWindow(self, properties, sender=None):
        record(SC + ".Session", "RecordWindow", [properties], sender, path=self.path)
        return self.add({"size": dbus.Struct((640, 480), signature="ii")})

    @dbus.service.method(SC + ".Session", in_signature="iiiia{sv}", out_signature="o",
                         sender_keyword="sender")
    def RecordArea(self, x, y, width, height, properties, sender=None):
        record(SC + ".Session", "RecordArea", [x, y, width, height, properties], sender,
               path=self.path)
        raise NotSupported("RecordArea comes later (m3-plan 4.4)")

    @dbus.service.method(SC + ".Session", in_signature="a{sv}", out_signature="o",
                         sender_keyword="sender")
    def RecordVirtual(self, properties, sender=None):
        record(SC + ".Session", "RecordVirtual", [properties], sender, path=self.path)
        # As mutter's: nothing is known of the monitor before the consumer's format.
        return self.add({})


class ScreenCast(Face):
    def __init__(self):
        super().__init__("/org/gnome/Mutter/ScreenCast", {SC: {"Version": dbus.Int32(4)}})

    @dbus.service.method(SC, in_signature="a{sv}", out_signature="o", sender_keyword="sender")
    def CreateSession(self, properties, sender=None):
        record(SC, "CreateSession", [properties], sender, path=self.path)
        return dbus.ObjectPath(Session(properties).path)


# DisplayConfig ---------------------------------------------------------------------------

MONITOR_ID = (CONNECTOR, "KKW", "X5 fake monitor", "0001")


class DisplayConfig(Face):
    def __init__(self):
        super().__init__("/org/gnome/Mutter/DisplayConfig", {DC: {
            "PowerSaveMode": dbus.Int32(0), "PanelOrientationManaged": False,
            "ApplyMonitorsConfigAllowed": True, "NightLightSupported": False,
            "HasExternalMonitor": True,
            "Backlight": dbus.Struct((dbus.UInt32(0), dbus.Array([], signature="a{sv}")),
                                     signature="uaa{sv}")}})

    @dbus.service.method(DC, out_signature="ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv}",
                         sender_keyword="sender")
    def GetCurrentState(self, sender=None):
        record(DC, "GetCurrentState", [], sender, path=self.path)
        mode = ("%dx%d@60.000" % (WIDTH, HEIGHT), WIDTH, HEIGHT, 60.0, 1.0,
                dbus.Array([1.0, 1.25, 1.5, 2.0], signature="d"),
                dbus.Dictionary({"is-current": True, "is-preferred": True}, signature="sv"))
        monitor = (MONITOR_ID, [mode],
                   dbus.Dictionary({"is-builtin": False, "display-name": "X5 fake monitor"},
                                   signature="sv"))
        logical = (0, 0, 1.0, dbus.UInt32(0), True, [MONITOR_ID],
                   dbus.Dictionary({}, signature="sv"))
        properties = dbus.Dictionary({"layout-mode": dbus.UInt32(1),
                                      "supports-changing-layout-mode": False}, signature="sv")
        return (dbus.UInt32(1), [monitor], [logical], properties)

    @dbus.service.method(DC, in_signature="uua(iiduba(ssa{sv}))a{sv}", sender_keyword="sender")
    def ApplyMonitorsConfig(self, serial, method, logical, properties, sender=None):
        record(DC, "ApplyMonitorsConfig", [serial, method, logical, properties], sender,
               path=self.path)
        raise NotSupported("the outputs are kokeWM's configuration's")

    @dbus.service.signal(DC, signature="")
    def MonitorsChanged(self):
        pass


# ServiceChannel --------------------------------------------------------------------------

def wayland_connection():
    """A new Wayland connection for xdp-gnome, as kokeWM would hand it one of its own
    (PORTAL_DIALOG, m3-plan 3 の 13): one end of a socket pair whose other end this process
    relays, with the descriptors the messages carry, to the session's Wayland display (the
    headless sway). The connection ends with this process, as it would with kokeWM."""
    path = os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"])
    compositor = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    compositor.connect(path)
    ours, theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    for src, dst in ((ours, compositor), (compositor, ours)):
        threading.Thread(target=relay, args=(src, dst), daemon=True).start()
    RELAYS.extend([ours, compositor])
    fd = dbus.types.UnixFd(theirs.fileno())
    theirs.close()
    return fd


RELAYS = []
# libwayland sends at most 28 descriptors with one message.
MAX_FDS = 28


def relay(src, dst):
    """Copies bytes and descriptors from `src` to `dst` until either end closes."""
    try:
        while True:
            data, fds, _flags, _addr = socket.recv_fds(src, 65536, MAX_FDS)
            if not data:
                break
            sent = socket.send_fds(dst, [data], fds)
            if sent < len(data):
                dst.sendall(data[sent:])
            for fd in fds:
                os.close(fd)
    except OSError:
        pass
    for sock in (src, dst):
        try:
            sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass


class ServiceChannel(Face):
    def __init__(self):
        super().__init__("/org/gnome/Mutter/ServiceChannel")

    @dbus.service.method(SCH, in_signature="u", out_signature="h", sender_keyword="sender")
    def OpenWaylandServiceConnection(self, client_type, sender=None):
        record(SCH, "OpenWaylandServiceConnection", [client_type], sender, path=self.path)
        return wayland_connection()

    @dbus.service.method(SCH, in_signature="a{sv}", out_signature="h", sender_keyword="sender")
    def OpenWaylandConnection(self, options, sender=None):
        record(SCH, "OpenWaylandConnection", [options], sender, path=self.path)
        return wayland_connection()


# GNOME Shell ----------------------------------------------------------------------------

class Introspect(Face):
    def __init__(self):
        super().__init__("/org/gnome/Shell/Introspect", {INTRO: {
            "AnimationsEnabled": True,
            "ScreenSize": dbus.Struct((WIDTH, HEIGHT), signature="ii"),
            "version": dbus.UInt32(3)}})

    @dbus.service.method(INTRO, out_signature="a{sa{sv}}", sender_keyword="sender")
    def GetRunningApplications(self, sender=None):
        record(INTRO, "GetRunningApplications", [], sender, path=self.path)
        return dbus.Dictionary({"org.kokewm.X5Window": dbus.Dictionary(
            {"active-on-seats": dbus.Array(["seat0"], signature="s")}, signature="sv")},
            signature="sa{sv}")

    @dbus.service.method(INTRO, out_signature="a{ta{sv}}", sender_keyword="sender")
    def GetWindows(self, sender=None):
        record(INTRO, "GetWindows", [], sender, path=self.path)
        window = dbus.Dictionary({
            "app-id": "org.kokewm.X5Window", "title": "X5 window", "client-type": dbus.UInt32(0),
            "is-hidden": False, "has-focus": True, "width": dbus.UInt32(640),
            "height": dbus.UInt32(480), "sandboxed-app-id": ""}, signature="sv")
        windows = {dbus.UInt64(1): window}
        if SWITCHABLE:
            windows[dbus.UInt64(2**64 - 1)] = dbus.Dictionary({
                "app-id": "kokewm", "title": "切り替えられる対象", "client-type": dbus.UInt32(0),
                "is-hidden": False, "has-focus": False, "width": dbus.UInt32(1280),
                "height": dbus.UInt32(720), "sandboxed-app-id": ""}, signature="sv")
        return dbus.Dictionary(windows, signature="ta{sv}")

    @dbus.service.signal(INTRO, signature="")
    def RunningApplicationsChanged(self):
        pass

    @dbus.service.signal(INTRO, signature="")
    def WindowsChanged(self):
        pass


def write_png(path, width=64, height=36):
    """A grey PNG at `path`, created only if it does not exist (O_EXCL, O_NOFOLLOW)."""
    rows = b"".join(b"\0" + b"\x80\x80\x80" * width for _ in range(height))
    chunk = lambda kind, data: (struct.pack(">I", len(data)) + kind + data +
                                struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff))
    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(png)


class Screenshot(Face):
    def __init__(self):
        super().__init__("/org/gnome/Shell/Screenshot")

    def shot(self, member, args, filename, sender):
        """Writes the picture where kokeWM would (README, 3): a bare name, as
        xdp-gnome 50 sends ("Screenshot"), goes to the screenshot directory as NAME.png, or
        NAME-1.png, NAME-2.png... when taken, never over a file; anything else is refused."""
        record(SHOT, member, args, sender, path=self.path)
        name = filename[:-len(".png")] if filename.endswith(".png") else filename
        if not name or "/" in name or name in (".", ".."):
            raise dbus.DBusException("only a bare file name is written: %r" % filename,
                                     name="org.freedesktop.DBus.Error.AccessDenied")
        directory = os.path.join(os.environ["HOME"], "Pictures")
        if not os.path.isdir(directory):
            directory = os.environ["HOME"]
        for n in range(0, 1000):
            path = os.path.join(directory, "%s%s.png" % (name, "-%d" % n if n else ""))
            try:
                write_png(path)
                return (True, path)
            except FileExistsError:
                continue
        raise dbus.DBusException("no free name", name="org.freedesktop.DBus.Error.Failed")

    @dbus.service.method(SHOT, in_signature="bbs", out_signature="bs", sender_keyword="sender")
    def Screenshot(self, include_cursor, flash, filename, sender=None):
        return self.shot("Screenshot", [include_cursor, flash, filename], filename, sender)

    @dbus.service.method(SHOT, in_signature="bbbs", out_signature="bs", sender_keyword="sender")
    def ScreenshotWindow(self, include_frame, include_cursor, flash, filename, sender=None):
        return self.shot("ScreenshotWindow", [include_frame, include_cursor, flash, filename],
                         filename, sender)

    @dbus.service.method(SHOT, in_signature="iiiibs", out_signature="bs", sender_keyword="sender")
    def ScreenshotArea(self, x, y, width, height, flash, filename, sender=None):
        return self.shot("ScreenshotArea", [x, y, width, height, flash, filename], filename,
                         sender)

    @dbus.service.method(SHOT, out_signature="bs", sender_keyword="sender")
    def InteractiveScreenshot(self, sender=None):
        record(SHOT, "InteractiveScreenshot", [], sender, path=self.path, mode=INTERACTIVE)
        if INTERACTIVE == "notsupported":
            raise NotSupported("the interactive screenshot UI comes in M6 (m3-plan 4.4)")
        if INTERACTIVE == "cancel":
            return (False, "")
        path = os.path.join(os.environ["XDG_RUNTIME_DIR"], "x5-interactive.png")
        if not os.path.exists(path):
            write_png(path)
        return (True, "file://" + path)

    @dbus.service.method(SHOT, out_signature="a{sv}", sender_keyword="sender")
    def PickColor(self, sender=None):
        record(SHOT, "PickColor", [], sender, path=self.path)
        raise NotSupported("PickColor comes in M6 (m3-plan 4.4)")

    @dbus.service.method(SHOT, out_signature="iiii", sender_keyword="sender")
    def SelectArea(self, sender=None):
        record(SHOT, "SelectArea", [], sender, path=self.path)
        raise NotSupported("SelectArea comes in M6 (m3-plan 4.4)")

    @dbus.service.method(SHOT, in_signature="iiii", sender_keyword="sender")
    def FlashArea(self, x, y, width, height, sender=None):
        record(SHOT, "FlashArea", [x, y, width, height], sender, path=self.path)


class Shell(Face):
    def __init__(self):
        super().__init__("/org/gnome/Shell", {SHELL: {"ShellVersion": "50.5"}})


def main():
    faces = [("org.gnome.Mutter.ScreenCast", ScreenCast),
             ("org.gnome.Mutter.DisplayConfig", DisplayConfig),
             ("org.gnome.Shell.Introspect", Introspect)]
    if not NO_SERVICE_CHANNEL:
        faces.append(("org.gnome.Mutter.ServiceChannel", ServiceChannel))
    faces.append(("org.gnome.Shell.Screenshot", Screenshot))
    if not NO_SHELL:
        faces.append(("org.gnome.Shell", Shell))
    keep = []
    for name, face in faces:
        keep.append(face())
        got = BUS.request_name(name, dbus.bus.NAME_FLAG_DO_NOT_QUEUE)
        record("bus", "RequestName", [name, int(got)], "fake")
        if got != dbus.bus.REQUEST_NAME_REPLY_PRIMARY_OWNER:
            raise SystemExit("cannot own " + name)
    loop = GLib.MainLoop()
    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, 15, lambda: loop.quit() or False)
    loop.run()


if __name__ == "__main__":
    main()
