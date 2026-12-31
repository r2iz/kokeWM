#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The X5 scenarios (m3-plan 3 の 14, Z8), run by crates/kokewm/tests/e2e/xdp_gnome.rs.

    x5.py SCENARIO OUT

SCENARIO is one of:
  contract   xdp-gnome against the fake Mutter: ScreenCast with the dialog, again with the
             restore token, Screenshot non-interactive and interactive (refused with
             NotSupported); writes OUT/contract-calls.txt and OUT/contract-app.txt, which
             the e2e compares with contract/*.txt
  variants   the fake without ServiceChannel and org.gnome.Shell, then with org.gnome.Shell:
             screenshots without a stored permission, interactive ones, and the Mutter
             names dropped and taken again under a running xdp-gnome
  restart    kokeWM's restart: the fake whose ServiceChannel connection is xdp-gnome's
             display ends, and a new one takes the names
  mutter     a headless mutter (started by the test, socket X5_MUTTER_DISPLAY): its D-Bus
             faces by introspection, a ScreenCast session called directly, and xdp-gnome
             against it
  standard   a bus with the standard service directories too: what the portal stack
             activates of the desktop's services

The test starts this in its sandbox: the session and system buses, PipeWire, HOME and the
XDG directories are the sandbox's, and WAYLAND_DISPLAY is the headless sway's. Every bus is
opened by its explicit address. The scenario checks its own environment and that of every
process it meets on the bus (OUT/env-check.json).

On standard output it asks the test for keys: `X5-KEYS <combo>...`, each combo Linux key codes
joined by `+`, and waits for the test's `ok` on standard input. Its log goes to standard
error; what it records goes to OUT.
"""

import json
import os
import pathlib
import pwd
import re
import signal
import subprocess
import sys
import time

import dbus
import dbus.mainloop.glib
from gi.repository import GLib

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from monitor import plain  # noqa: E402

SCENARIO = sys.argv[1]
OUT = pathlib.Path(sys.argv[2])
dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)

KEY = {"esc": 1, "tab": 15, "enter": 28, "ctrl": 29, "shift": 42, "alt": 56, "space": 57,
       "up": 103, "left": 105, "right": 106, "down": 108}
# The keys that share the one monitor in xdp-gnome 50's ScreenCast dialog (README,
# "ダイアログ"): it opens with the only monitor selected and the focus on "Remember this
# selection"; Shift+Tab reaches Share.
SCREENCAST_KEYS = ["shift+tab", "space"]
# The keys that share a virtual monitor in xdp-gnome 51's dialog.
VIRTUAL_KEYS = ["shift+tab", "space"]
PORTAL = "org.freedesktop.portal.Desktop"
PORTAL_PATH = "/org/freedesktop/portal/desktop"
GNOME = "org.freedesktop.impl.portal.desktop.gnome"
STORE = "org.freedesktop.impl.portal.PermissionStore"
FACES = ["org.gnome.Mutter.ScreenCast", "org.gnome.Mutter.DisplayConfig",
         "org.gnome.Mutter.ServiceChannel", "org.gnome.Mutter.RemoteDesktop",
         "org.gnome.Mutter.InputCapture", "org.gnome.Shell", "org.gnome.Shell.Introspect",
         "org.gnome.Shell.Screenshot", "org.gnome.ScreenSaver", "org.freedesktop.ScreenSaver"]
START = time.monotonic()
CHILDREN = []


def log(*parts):
    print("[%7.3f] %s" % (time.monotonic() - START, " ".join(str(p) for p in parts)),
          file=sys.stderr, flush=True)


def ask_keys(*combos):
    """Has the test type `combos` (names of KEY joined by +) on the sway's keyboard."""
    codes = ["+".join(str(KEY[k]) for k in combo.split("+")) for combo in combos]
    log("keys", " ".join(combos))
    print("X5-KEYS " + " ".join(codes), flush=True)
    answer = sys.stdin.readline().strip()
    if answer != "ok":
        raise SystemExit("the test did not type the keys: %r" % answer)


def spawn(args):
    """A helper process of the scenario's (its output to the scenario's log, not to the
    test's pipe), ended when the scenario ends."""
    proc = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=sys.stderr, stderr=sys.stderr)
    CHILDREN.append(proc)
    return proc


# The sandbox ------------------------------------------------------------------------------

RUNTIME = pathlib.Path(os.environ["XDG_RUNTIME_DIR"])
SANDBOX = RUNTIME.parent
PATH_VARS = ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME",
             "XDG_RUNTIME_DIR", "PIPEWIRE_REMOTE", "PIPEWIRE_RUNTIME_DIR", "PIPEWIRE_CONFIG_DIR"]
BUS_VARS = ["DBUS_SESSION_BUS_ADDRESS", "DBUS_SYSTEM_BUS_ADDRESS"]


def inside(path):
    path = os.path.normpath(path)
    return path == str(SANDBOX) or path.startswith(str(SANDBOX) + "/")


def env_problems(env):
    """What in `env` (a process's environment) leads outside the sandbox."""
    problems = [var + " unset" for var in ["HOME", "XDG_RUNTIME_DIR"] + BUS_VARS
                if var not in env]
    for var in PATH_VARS:
        if var in env and not inside(env[var]):
            problems.append(var + " outside")
    for var in BUS_VARS:
        value = env.get(var)
        if value is not None and not (value.startswith("unix:path=")
                                      and inside(value[len("unix:path="):].split(",")[0])):
            problems.append(var + " outside")
    display = env.get("WAYLAND_DISPLAY")
    if display is not None and not inside(os.path.join(env.get("XDG_RUNTIME_DIR", "/"), display)):
        problems.append("WAYLAND_DISPLAY outside")
    if "WAYLAND_SOCKET" in env:
        problems.append("WAYLAND_SOCKET set")
    x = env.get("DISPLAY")
    if x is not None and not re.fullmatch(r":(9\d|[1-9]\d\d+)", x):
        problems.append("DISPLAY not a test display")
    return problems


def proc_env(pid):
    raw = pathlib.Path("/proc/%d/environ" % pid).read_bytes()
    return dict(v.split("=", 1) for v in raw.decode(errors="replace").split("\0") if "=" in v)


def proc_devices(pid):
    """The devices among the open files of `pid` (sound, video, input, DRM)."""
    found = set()
    for fd in pathlib.Path("/proc/%d/fd" % pid).iterdir():
        try:
            target = os.readlink(fd)
        except OSError:
            continue
        if target.startswith("/dev/") and target not in ("/dev/null", "/dev/urandom",
                                                          "/dev/zero", "/dev/random") \
                and not target.startswith("/dev/pts"):
            found.add(target)
    return sorted(found)


ENV_REPORT = []
CHECKED = set()


def check_process(label, pid):
    """Checks the environment and the open devices of `pid`; records them (names only)."""
    if pid in CHECKED:
        return
    CHECKED.add(pid)
    env = proc_env(pid)
    problems = env_problems(env)
    devices = proc_devices(pid)
    bad = [d for d in devices if not d.startswith("/dev/dri/renderD")]
    ENV_REPORT.append({"process": label,
                       "comm": pathlib.Path("/proc/%d/comm" % pid).read_text().strip(),
                       "vars": sorted(v for v in env if v in PATH_VARS + BUS_VARS +
                                      ["WAYLAND_DISPLAY", "DISPLAY", "XDG_SESSION_TYPE",
                                       "XDG_CURRENT_DESKTOP"]),
                       "problems": problems, "devices": devices})
    if problems or bad:
        raise SystemExit("%s (%d) reaches outside the sandbox: %s %s" % (label, pid, problems, bad))


def check_bus_processes(bus):
    """Checks every process with a connection on the bus."""
    for name in bus.bus_call("ListNames"):
        name = str(name)
        if name.startswith(":") and name != bus.conn.get_unique_name():
            try:
                pid = bus.pid(name)
            except dbus.DBusException:
                continue
            if pid != os.getpid() and pathlib.Path("/proc/%d" % pid).exists():
                check_process(role_of(bus, name), pid)


def end_sandbox_process(bus, name):
    """Ends the owner of `name`, a process this scenario's bus activated: through a pidfd
    (no pid reuse), after its environment is checked to be the sandbox's."""
    pid = bus.pid(name)
    check_process(name, pid)
    if env_problems(proc_env(pid)):
        raise SystemExit("not a process of the sandbox: %d" % pid)
    fd = os.pidfd_open(pid)
    try:
        signal.pidfd_send_signal(fd, signal.SIGTERM)
    finally:
        os.close(fd)
    bus.wait_owner(name, present=False)
    STEPS.append(["ended", name])


def role_of(bus, unique):
    owned = [str(n) for n in bus.bus_call("ListNames")
             if not str(n).startswith(":") and owner_or_none(bus, str(n)) == unique]
    return ",".join(sorted(owned)) or "connection"


def owner_or_none(bus, name):
    try:
        return bus.owner(name)
    except dbus.DBusException:
        return None


def sanitize(text):
    """`text` without the machine's paths and the user's name."""
    user = pwd.getpwuid(os.getuid())
    text = text.replace(str(SANDBOX), "<sandbox>").replace(str(HERE), "<x5>")
    text = text.replace(user.pw_dir, "<home>")
    text = re.sub(r"\b%s\b" % re.escape(user.pw_name), "<user>", text)
    return re.sub(r"/run/user/\d+", "/run/user/<uid>", text)


# The bus ----------------------------------------------------------------------------------

class Bus:
    """The sandbox's session bus, by its explicit address."""

    def __init__(self):
        self.address = os.environ["DBUS_SESSION_BUS_ADDRESS"]
        self.conn = dbus.bus.BusConnection(self.address)

    def call(self, dest, path, iface, member, sig="", args=(), timeout=25):
        return self.conn.call_blocking(dest, path, iface, member, sig, tuple(args),
                                       timeout=timeout)

    def bus_call(self, member, sig="", args=()):
        return self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                         member, sig, args)

    def prop(self, dest, path, iface, name):
        return self.call(dest, path, "org.freedesktop.DBus.Properties", "Get", "ss", (iface, name))

    def props(self, dest, path, iface):
        return self.call(dest, path, "org.freedesktop.DBus.Properties", "GetAll", "s", (iface,))

    def has_owner(self, name):
        return bool(self.bus_call("NameHasOwner", "s", (name,)))

    def owner(self, name):
        return str(self.bus_call("GetNameOwner", "s", (name,)))

    def pid(self, name):
        return int(self.bus_call("GetConnectionUnixProcessID", "s", (name,)))

    def wait_owner(self, name, timeout=15, present=True):
        wait_until("%s %s" % (name, "to be owned" if present else "to be released"),
                   lambda: self.has_owner(name) == present, timeout)

    def mark(self, phase):
        """A mark in the bus's record: the phase that starts (`calls_text`)."""
        self.bus_call("NameHasOwner", "s", ("x5.phase." + phase,))
        log("phase", phase)


def wait_until(what, ready, timeout, step=0.05):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = ready()
        if value:
            return value
        pump(step)
    raise SystemExit("timed out waiting for " + what)


def pump(seconds):
    """Runs the GLib main loop for `seconds` (signals arrive meanwhile)."""
    context = GLib.MainContext.default()
    end = time.monotonic() + seconds
    while True:
        while context.pending():
            context.iteration(False)
        if time.monotonic() >= end:
            return
        time.sleep(0.01)


class Monitor:
    """monitor.py recording the session bus into OUT/<name>.jsonl."""

    def __init__(self, bus, name):
        self.path = OUT / (name + ".jsonl")
        self.path.unlink(missing_ok=True)
        self.proc = spawn([sys.executable, str(HERE / "monitor.py"), bus.address, str(self.path)])
        wait_until("the monitor", lambda: self.path.exists() and "monitor-ready" in
                   self.path.read_text(), 10)

    def stop(self):
        pump(0.5)
        self.proc.terminate()
        self.proc.wait(5)
        return [json.loads(line) for line in self.path.read_text().splitlines() if line]


class Fake:
    """The fake Mutter (fake_mutter.py) with `flags`, recording into OUT/<name>.jsonl."""

    def __init__(self, bus, name, *flags):
        self.bus = bus
        self.log = OUT / (name + ".jsonl")
        self.proc = spawn([sys.executable, str(HERE / "fake_mutter.py"), bus.address,
                           str(self.log), *flags])
        bus.wait_owner("org.gnome.Mutter.ScreenCast")
        bus.wait_owner("org.gnome.Mutter.DisplayConfig")
        bus.wait_owner("org.gnome.Shell.Screenshot")
        check_process("fake-mutter", bus.pid("org.gnome.Mutter.ScreenCast"))

    def stop(self):
        self.proc.terminate()
        self.proc.wait(5)
        self.bus.wait_owner("org.gnome.Mutter.ScreenCast", present=False)


def activate(bus, display, session_type=True):
    """What kokeWM's environment import would publish before a portal starts (P7)."""
    env = {"WAYLAND_DISPLAY": display, "XDG_CURRENT_DESKTOP": "kokeWM",
           "PIPEWIRE_REMOTE": os.environ["PIPEWIRE_REMOTE"],
           "PIPEWIRE_CONFIG_DIR": os.environ["PIPEWIRE_CONFIG_DIR"],
           "G_MESSAGES_DEBUG": "all"}
    if session_type:
        env["XDG_SESSION_TYPE"] = "wayland"
    bus.bus_call("UpdateActivationEnvironment", "a{ss}", (env,))


def portal_conf():
    """The portal's configuration for XDG_CURRENT_DESKTOP=kokeWM in the sandbox: ScreenCast,
    Screenshot (and the Access dialogs they may ask for) from xdp-gnome, nothing else."""
    conf = pathlib.Path(os.environ["XDG_CONFIG_HOME"]) / "xdg-desktop-portal"
    conf.mkdir(parents=True, exist_ok=True)
    (conf / "kokewm-portals.conf").write_text(
        "[preferred]\ndefault=none\n"
        "org.freedesktop.impl.portal.ScreenCast=gnome\n"
        "org.freedesktop.impl.portal.Screenshot=gnome\n"
        "org.freedesktop.impl.portal.Access=gnome\n")


# The application's side of the portal -----------------------------------------------------

class App:
    """An unsandboxed application calling the portal, as OBS or a screenshot tool does."""

    def __init__(self, bus):
        self.bus = bus
        self.sender = bus.conn.get_unique_name()[1:].replace(".", "_")
        self.tokens = 0

    def token(self):
        self.tokens += 1
        return "x5_%d" % self.tokens

    def request(self, iface, member, sig, args, options, while_waiting=None, timeout=60):
        """Calls a portal method that answers through a Request (its options last); returns
        (code, results), or ("closed", {}) when `while_waiting` closed the request."""
        token = self.token()
        options = dict(options)
        options["handle_token"] = dbus.String(token)
        path = "/org/freedesktop/portal/desktop/request/%s/%s" % (self.sender, token)
        got = []
        match = self.bus.conn.add_signal_receiver(
            lambda code, results: got.append((int(code), results)),
            signal_name="Response", dbus_interface="org.freedesktop.portal.Request", path=path)
        try:
            handle = self.bus.call(PORTAL, PORTAL_PATH, iface, member, sig + "a{sv}",
                                   list(args) + [dbus.Dictionary(options, signature="sv")])
            assert str(handle) == path, (handle, path)
            deadline = time.monotonic() + timeout
            asked = False
            while not got and time.monotonic() < deadline:
                pump(0.1)
                if while_waiting and not asked and not got:
                    asked = True
                    if while_waiting(path) == "closed":
                        return "closed", {}
            if not got:
                raise SystemExit("no Response to %s.%s within %ss" % (iface, member, timeout))
            return got[0]
        finally:
            match.remove()


def sway_views():
    tree = json.loads(subprocess.run(["swaymsg", "-t", "get_tree"], check=True,
                                     capture_output=True, timeout=10).stdout)
    views = []

    def walk(node):
        if node.get("pid") and node.get("type") in ("con", "floating_con"):
            views.append(node)
        for child in node.get("nodes", []) + node.get("floating_nodes", []):
            walk(child)
    walk(tree)
    return views


def shot(name):
    shots = OUT / "shots"
    shots.mkdir(exist_ok=True)
    subprocess.run(["grim", "-t", "png", str(shots / (name + ".png"))], check=True, timeout=10)


def dialog_pids(bus):
    """The pids a dialog of xdp-gnome's may show on the sway: xdp-gnome's own, or the
    fake's when the dialog came through the ServiceChannel connection (the compositor sees
    the credentials of the process that connected the socket)."""
    pids = {bus.pid(GNOME)}
    if bus.has_owner("org.gnome.Mutter.ServiceChannel"):
        pids.add(bus.pid("org.gnome.Mutter.ServiceChannel"))
    return pids


def dialog_keys(bus, label, keys):
    """Waits for xdp-gnome's dialog on the sway (focused), photographs it, types `keys`."""
    def answer(_path):
        pids = dialog_pids(bus)
        view = wait_until("xdp-gnome's dialog",
                          lambda: next((v for v in sway_views() if v["pid"] in pids
                                        and v.get("focused")), None), 15)
        via = "service channel" if view["pid"] != bus.pid(GNOME) else "WAYLAND_DISPLAY"
        STEPS.append([label, "dialog", view.get("app_id"), view.get("name"), via])
        pump(1.0)
        shot(label + "-dialog")
        if os.environ.get("X5_EXPLORE"):
            for i, key in enumerate(keys):
                ask_keys(key)
                pump(0.5)
                shot("%s-after-%d-%s" % (label, i, key.replace("+", "_")))
        else:
            ask_keys(*keys)
        return True
    return answer


def no_dialog(bus, label):
    """Records whether xdp-gnome opens a dialog (it should not: the restore token's run,
    the refused interactive screenshot)."""
    def check(_path):
        pids = dialog_pids(bus)
        pump(2.0)
        views = [v for v in sway_views() if v["pid"] in pids]
        if views:
            shot(label + "-unexpected-dialog")
            raise SystemExit("%s: xdp-gnome showed a dialog: %s" % (label, views[0].get("name")))
        return True
    return check


STEPS = []


def screencast(bus, app, keys, restore, label, persist=2, types=1):
    """The ScreenCast portal as OBS uses it: a session, a source of `types` (1 monitors, 2
    windows, 4 virtual monitors), Start, the PipeWire remote; the restore token it gets."""
    sc = "org.freedesktop.portal.ScreenCast"
    bus.mark(label)
    for prop in ["version", "AvailableSourceTypes", "AvailableCursorModes"]:
        STEPS.append([label, "property " + prop, plain(bus.prop(PORTAL, PORTAL_PATH, sc, prop))])
    code, results = app.request(sc, "CreateSession", "", [],
                                {"session_handle_token": dbus.String("x5s%d" % app.tokens)})
    STEPS.append([label, "CreateSession", code, sorted(plain(results))])
    if code != 0:
        return None
    session = str(results["session_handle"])
    options = {"types": dbus.UInt32(types), "multiple": False, "cursor_mode": dbus.UInt32(2),
               "persist_mode": dbus.UInt32(persist)}
    if restore:
        options["restore_token"] = dbus.String(restore)
    try:
        code, results = app.request(sc, "SelectSources", "o", [dbus.ObjectPath(session)], options)
    except dbus.DBusException as e:
        STEPS.append([label, "SelectSources", e.get_dbus_name(), e.get_dbus_message()])
        bus.call(PORTAL, session, "org.freedesktop.portal.Session", "Close")
        return None
    STEPS.append([label, "SelectSources", code, plain(results)])
    code, results = app.request(sc, "Start", "os", [dbus.ObjectPath(session), ""], {},
                                while_waiting=keys or no_dialog(bus, label))
    shown = plain(results)
    token = shown.pop("restore_token", None)
    for stream in shown.get("streams", []):
        stream[0] = "<node>"
    STEPS.append([label, "Start", code, shown, "a restore_token" if token else "no restore_token"])
    if code == 0:
        fd = bus.call(PORTAL, PORTAL_PATH, sc, "OpenPipeWireRemote", "oa{sv}",
                      (dbus.ObjectPath(session), {}))
        STEPS.append([label, "OpenPipeWireRemote", "an fd"])
        os.close(fd.take())
    try:
        bus.call(PORTAL, session, "org.freedesktop.portal.Session", "Close")
        STEPS.append([label, "Session.Close"])
    except dbus.DBusException as e:
        STEPS.append([label, "Session.Close", e.get_dbus_name()])
    pump(1.0)
    return token


def screenshot(bus, app, label, interactive, keys=None):
    """The Screenshot portal; the file it names (sanitized), whether it exists."""
    bus.mark(label)
    STEPS.append([label, "property version",
                  plain(bus.prop(PORTAL, PORTAL_PATH, "org.freedesktop.portal.Screenshot",
                                 "version"))])
    code, results = app.request("org.freedesktop.portal.Screenshot", "Screenshot", "s", [""],
                                {"interactive": interactive, "modal": True},
                                while_waiting=keys or no_dialog(bus, label))
    results = plain(results)
    uri = results.get("uri")
    if uri:
        path = uri[len("file://"):] if uri.startswith("file://") else uri
        results["uri"] = sanitize(uri)
        results["exists"] = os.path.exists(path)
    STEPS.append([label, "Screenshot", code, results])
    pump(1.0)


# Records ----------------------------------------------------------------------------------

def roles(messages, bus_names):
    """unique name -> role, from NameOwnerChanged and the scenario's own names."""
    role = {"org.freedesktop.DBus": "bus"}
    short = {PORTAL: "portal", GNOME: "xdp-gnome", STORE: "permission-store"}
    for m in messages:
        if m.get("member") == "NameOwnerChanged" and m["kind"] == "signal":
            name, _old, new = m["args"]
            if new and not name.startswith(":"):
                if name in short:
                    role[new] = short[name]
                elif name.startswith(("org.gnome.", "org.freedesktop.ScreenSaver")):
                    role.setdefault(new, "mutter")
    role.update(bus_names)
    return role


def normalize(value, role):
    """A value of a call without what changes from run to run."""
    text = json.dumps(value, ensure_ascii=False, sort_keys=True)
    for unique, name in sorted(role.items(), key=lambda kv: -len(kv[0])):
        if unique.startswith(":"):
            text = text.replace(unique, "<%s>" % name)
            text = text.replace(unique[1:].replace(".", "_"), "<%s>" % name)
    text = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<uuid>", text)
    # The restore data's creation and last-use times (microseconds since the epoch).
    text = re.sub(r"\b1[0-9]{15}\b", "<time>", text)
    # The PipeWire node of a stream the portal hands on (PipeWire's own numbering).
    text = re.sub(r'"streams": \[\[[0-9]+,', '"streams": [["<node>",', text)
    return sanitize(text)


def normalize_signal(member, args, role):
    """A signal's arguments without the PipeWire node ids (they follow PipeWire's own
    numbering)."""
    if member == "PipeWireStreamAdded":
        return '["<node>"]'
    return normalize(args, role)


def calls_text(messages, bus_names, between):
    """The record of what `between[0]` does with `between[1]`, in two parts, without serials,
    times, unique names and other values that change from run to run:
    - what the first asks the bus about the second's names (name owners, match rules,
      activation), sorted and once each: GDBus sets its proxies up concurrently, so their
      order changes from run to run;
    - the method calls between the two, in the order they were made, each with its answer,
      and the signals the second emits, by phase."""
    role = roles(messages, bus_names)
    a, b = between
    names_of_b = set(FACES) if b == "mutter" else {GNOME}
    answers, watched, lines = {}, set(), []

    def r(unique):
        return role.get(unique, unique or "*")

    def about_b(args):
        return any(n in json.dumps(args) for n in names_of_b)
    for m in messages:
        if m.get("kind") in ("return", "error"):
            answers[(m["dest"], m["reply_serial"])] = m
    for m in messages:
        kind = m.get("kind")
        if kind == "call" and m["dest"] == "org.freedesktop.DBus":
            if m["member"] == "NameHasOwner" and str(m["args"][0]).startswith("x5.phase."):
                lines.append("== " + m["args"][0][len("x5.phase."):])
            elif r(m["sender"]) == a and about_b(m["args"]):
                answer = answers.get((m["sender"], m["serial"]))
                outcome = ""
                if answer and m["member"] not in ("AddMatch", "RemoveMatch"):
                    outcome = " => " + (answer["error"] or normalize(answer["args"], role))
                watched.add("%s %s%s" % (m["member"], normalize(m["args"], role), outcome))
        elif kind == "call" and {r(m["sender"]), r(m["dest"])} == {a, b}:
            answer = answers.get((m["sender"], m["serial"]))
            outcome = "(no answer)"
            if answer:
                outcome = answer["error"] if answer["kind"] == "error" else "(%s) %s" % (
                    answer["sig"], normalize(answer["args"], role))
            lines.append("%s -> %s %s %s.%s (%s) %s => %s" % (
                r(m["sender"]), r(m["dest"]), normalize(m["path"], role).strip('"'),
                m["iface"], m["member"], m["sig"],
                normalize(m["args"], role), outcome))
        elif kind == "signal" and r(m["sender"]) == b and m["member"] not in ("NameAcquired",
                                                                               "NameLost"):
            lines.append("%s signal %s %s.%s %s" % (b, normalize(m["path"], role).strip('"'),
                                                    m["iface"], m["member"],
                                                    normalize_signal(m["member"], m["args"],
                                                                     role)))
    return ("# %s asks the bus about %s's names (sorted)\n" % (a, b)
            + "".join(sorted(w + "\n" for w in watched))
            + "# calls between %s and %s, and %s's signals, in order\n" % (a, b, b)
            + "\n".join(lines) + "\n")


def write_steps(name):
    (OUT / name).write_text("".join(sanitize(json.dumps(s, ensure_ascii=False, sort_keys=True))
                                    + "\n" for s in STEPS))


def store_files():
    """The permission store's files in the sandbox (the restore tokens' table)."""
    db = pathlib.Path(os.environ["XDG_DATA_HOME"]) / "flatpak" / "db"
    found = sorted(str(p.relative_to(db)) for p in db.rglob("*")) if db.exists() else []
    (OUT / "permission-store-files.txt").write_text("\n".join(found) + "\n")


# Scenarios --------------------------------------------------------------------------------

def grant_screenshots(bus):
    """What the user's "Allow" in an access dialog leaves in the permission store: host
    applications (app id "") may take screenshots without asking."""
    bus.call(STORE, "/org/freedesktop/impl/portal/PermissionStore",
             "org.freedesktop.impl.portal.PermissionStore", "SetPermission", "sbssas",
             ("screenshot", True, "screenshot", "", ["yes"]))
    STEPS.append(["permission-store", "SetPermission screenshot/screenshot '' yes"])


def scenario_contract():
    """The surface kokeWM plans (m3-plan 4.4, without org.gnome.Shell: README, "判定"):
    ScreenCast with the dialog, again with the restore token, Screenshot with
    the permission granted, and an interactive one refused with NotSupported."""
    bus = Bus()
    portal_conf()
    monitor = Monitor(bus, "contract-bus")
    fake = Fake(bus, "contract-fake", "--no-shell")
    activate(bus, os.environ["WAYLAND_DISPLAY"])
    app = App(bus)
    token = screencast(bus, app, dialog_keys(bus, "screencast", SCREENCAST_KEYS), None,
                       "screencast")
    if token:
        screencast(bus, app, None, token, "screencast-restored")
    grant_screenshots(bus)
    screenshot(bus, app, "screenshot", interactive=False)
    screenshot(bus, app, "screenshot-interactive", interactive=True)
    check_bus_processes(bus)
    messages = monitor.stop()
    fake.stop()
    names = {bus.conn.get_unique_name(): "app"}
    (OUT / "contract-calls.txt").write_text(calls_text(messages, names, ("xdp-gnome", "mutter")))
    (OUT / "contract-portal.txt").write_text(calls_text(messages, names, ("portal", "xdp-gnome")))
    write_steps("contract-app.txt")
    store_files()
    if not token:
        raise SystemExit("ScreenCast gave no restore token")


def scenario_virtual():
    """The source type 4 (ADR-051): what xdp-gnome's dialog shows for an application that
    asks for a virtual monitor, and what it calls once the user shares it; again with the
    restore token; then an application that takes every type, whose dialog is cancelled."""
    bus = Bus()
    portal_conf()
    monitor = Monitor(bus, "virtual-bus")
    fake = Fake(bus, "virtual-fake", "--no-shell", "--switchable")
    activate(bus, os.environ["WAYLAND_DISPLAY"])
    app = App(bus)
    token = screencast(bus, app, dialog_keys(bus, "virtual", VIRTUAL_KEYS), None, "virtual",
                       types=4)
    if token:
        screencast(bus, app, None, token, "virtual-restored", types=4)
    screencast(bus, app, dialog_keys(bus, "every-type", ["esc"]), None, "every-type", types=7)
    screencast(bus, app, dialog_keys(bus, "window", ["esc"]), None, "window", types=2)
    check_bus_processes(bus)
    messages = monitor.stop()
    fake.stop()
    names = {bus.conn.get_unique_name(): "app"}
    (OUT / "virtual-calls.txt").write_text(calls_text(messages, names, ("xdp-gnome", "mutter")))
    (OUT / "virtual-portal.txt").write_text(calls_text(messages, names, ("portal", "xdp-gnome")))
    write_steps("virtual-app.txt")


def scenario_mutter_virtual():
    """The source type 4 against the headless mutter: the calls and mutter's signals."""
    bus = Bus()
    for name in ["org.gnome.Mutter.ScreenCast", "org.gnome.Mutter.DisplayConfig",
                 "org.gnome.Mutter.ServiceChannel"]:
        bus.wait_owner(name, timeout=30)
    mutter = bus.owner("org.gnome.Mutter.ScreenCast")
    check_process("mutter", bus.pid(mutter))
    STEPS.append(["mutter", "ScreenCast", plain(bus.props(
        mutter, "/org/gnome/Mutter/ScreenCast", "org.gnome.Mutter.ScreenCast"))])
    portal_conf()
    monitor = Monitor(bus, "mutter-virtual-bus")
    activate(bus, os.environ["X5_MUTTER_DISPLAY"])
    app = App(bus)
    screencast(bus, app, mutter_keys(bus, mutter, VIRTUAL_KEYS), None, "mutter-virtual", types=4)
    check_bus_processes(bus)
    messages = monitor.stop()
    names = {bus.conn.get_unique_name(): "app", mutter: "mutter"}
    (OUT / "mutter-virtual-calls.txt").write_text(
        calls_text(messages, names, ("xdp-gnome", "mutter")))
    write_steps("mutter-virtual-app.txt")


def scenario_variants():
    """Without ServiceChannel and org.gnome.Shell, then with org.gnome.Shell: the Access
    dialog of a screenshot without a stored permission, the interactive screenshot, and
    the Mutter names dropped and taken again under the running xdp-gnome (whose display is
    the sway's here, not the fake's)."""
    bus = Bus()
    portal_conf()
    app = App(bus)
    monitor = Monitor(bus, "variants-bus")
    fake = Fake(bus, "variants-fake-1", "--no-service-channel", "--no-shell")
    activate(bus, os.environ["WAYLAND_DISPLAY"])
    token = screencast(bus, app, dialog_keys(bus, "no-channel", SCREENCAST_KEYS), None,
                       "no-channel")
    screenshot(bus, app, "no-shell-unpermitted", interactive=False)
    screenshot(bus, app, "no-shell-interactive", interactive=True)
    xdp_pid = bus.pid(GNOME)
    fake.stop()
    bus.mark("names-dropped")
    pump(2.0)
    STEPS.append(["names-dropped", "xdp-gnome alive", bus.has_owner(GNOME)
                  and bus.pid(GNOME) == xdp_pid])
    fake = Fake(bus, "variants-fake-2", "--interactive=cancel")
    pump(1.0)
    if token:
        screencast(bus, app, None, token, "names-back-restored")
    screenshot(bus, app, "shell-unpermitted", interactive=False)
    screenshot(bus, app, "shell-interactive-cancel", interactive=True)
    STEPS.append(["names-back", "same xdp-gnome", bus.has_owner(GNOME)
                  and bus.pid(GNOME) == xdp_pid])
    check_bus_processes(bus)
    messages = monitor.stop()
    fake.stop()
    names = {bus.conn.get_unique_name(): "app"}
    (OUT / "variants-calls.txt").write_text(calls_text(messages, names, ("xdp-gnome", "mutter")))
    (OUT / "variants-portal.txt").write_text(calls_text(messages, names, ("portal", "xdp-gnome")))
    write_steps("variants-app.txt")


def scenario_restart():
    """kokeWM restarts: the fake (whose ServiceChannel connection is xdp-gnome's display)
    ends, and a new one takes the names; what xdp-gnome and the portal do."""
    bus = Bus()
    portal_conf()
    app = App(bus)
    monitor = Monitor(bus, "restart-bus")
    fake = Fake(bus, "restart-fake-1", "--no-shell")
    activate(bus, os.environ["WAYLAND_DISPLAY"])
    token = screencast(bus, app, dialog_keys(bus, "before", SCREENCAST_KEYS), None, "before")
    xdp_pid = bus.pid(GNOME)
    fake.stop()
    bus.mark("names-dropped")
    pump(3.0)
    alive = pathlib.Path("/proc/%d" % xdp_pid).exists()
    STEPS.append(["names-dropped", "xdp-gnome process alive", alive,
                  "owns its name", bus.has_owner(GNOME)])
    fake = Fake(bus, "restart-fake-2", "--no-shell")
    pump(1.0)
    if token:
        screencast(bus, app, None, token, "after-restored")
    if screencast(bus, app, dialog_keys(bus, "after", SCREENCAST_KEYS), None, "after") is None:
        # The portal's state after the backend came back: what an application sees.
        STEPS.append(["after", "AvailableCursorModes", plain(bus.prop(
            PORTAL, PORTAL_PATH, "org.freedesktop.portal.ScreenCast", "AvailableCursorModes"))])
    STEPS.append(["after", "xdp-gnome", "the same process" if bus.has_owner(GNOME)
                  and bus.pid(GNOME) == xdp_pid else "a new process"])
    # The remedy for P7: the frontend ends as well, and the next call activates it again.
    check_bus_processes(bus)
    end_sandbox_process(bus, PORTAL)
    bus.mark("portal-ended")
    if token:
        screencast(bus, app, None, token, "portal-again-restored")
    check_bus_processes(bus)
    messages = monitor.stop()
    fake.stop()
    names = {bus.conn.get_unique_name(): "app"}
    (OUT / "restart-calls.txt").write_text(calls_text(messages, names, ("xdp-gnome", "mutter")))
    (OUT / "restart-portal.txt").write_text(calls_text(messages, names, ("portal", "xdp-gnome")))
    write_steps("restart-app.txt")


def scenario_mutter():
    bus = Bus()
    for name in ["org.gnome.Mutter.ScreenCast", "org.gnome.Mutter.DisplayConfig",
                 "org.gnome.Mutter.ServiceChannel"]:
        bus.wait_owner(name, timeout=30)
    mutter = bus.owner("org.gnome.Mutter.ScreenCast")
    check_process("mutter", bus.pid(mutter))
    names = sorted(str(n) for n in bus.bus_call("ListNames")
                   if not str(n).startswith(":") and owner_or_none(bus, str(n)) == mutter)
    private = OUT / "private"
    private.mkdir(exist_ok=True)
    faces = {"names": names}
    # The names and types read from the XML stay in private/ with it: only the hand-written
    # table of the faces kokeWM uses goes into the repository (README, ADR-001).
    interfaces = introspect_tree(bus, mutter, "/", private)
    state = bus.call(mutter, "/org/gnome/Mutter/DisplayConfig", "org.gnome.Mutter.DisplayConfig",
                     "GetCurrentState")
    faces["display_state"] = plain(state)
    faces["display_props"] = plain(bus.props(mutter, "/org/gnome/Mutter/DisplayConfig",
                                             "org.gnome.Mutter.DisplayConfig"))
    faces["screencast_props"] = plain(bus.props(mutter, "/org/gnome/Mutter/ScreenCast",
                                                "org.gnome.Mutter.ScreenCast"))
    faces["direct_screencast"] = direct_screencast(bus, mutter, plain(state), interfaces,
                                                   private)
    (private / "mutter-interfaces.json").write_text(
        json.dumps(interfaces, indent=1, ensure_ascii=False))
    (OUT / "mutter-faces.json").write_text(json.dumps(faces, indent=1, ensure_ascii=False))

    portal_conf()
    monitor = Monitor(bus, "mutter-bus")
    activate(bus, os.environ["X5_MUTTER_DISPLAY"])
    app = App(bus)
    screencast(bus, app, mutter_keys(bus, mutter), None, "mutter-screencast")
    screenshot(bus, app, "mutter-screenshot", interactive=False,
               keys=lambda path: close_request(bus, path))
    check_bus_processes(bus)
    messages = monitor.stop()
    names = {bus.conn.get_unique_name(): "app", mutter: "mutter"}
    (OUT / "mutter-calls.txt").write_text(calls_text(messages, names, ("xdp-gnome", "mutter")))
    write_steps("mutter-app.txt")


def introspect_tree(bus, dest, path, private):
    """The interfaces of `dest` under `path` as a table of names and signatures. The
    introspection XML stays in `private` (target/ only: mutter is GPL-2.0-or-later, and
    its XML is not copied into the repository, ADR-001)."""
    import xml.etree.ElementTree as ET
    xml = str(bus.call(dest, path, "org.freedesktop.DBus.Introspectable", "Introspect"))
    (private / ("introspect" + path.replace("/", "_") + ".xml")).write_text(xml)
    root = ET.fromstring(xml)
    found = {}
    for iface in root.findall("interface"):
        name = iface.get("name")
        if name.startswith("org.freedesktop.DBus."):
            continue
        table = found.setdefault(name, {"paths": [], "methods": {}, "signals": {},
                                        "properties": {}})
        table["paths"].append(path)
        for m in iface.findall("method"):
            args = m.findall("arg")
            ins = "".join(a.get("type") for a in args if a.get("direction", "in") == "in")
            outs = "".join(a.get("type") for a in args if a.get("direction") == "out")
            table["methods"][m.get("name")] = "(%s) -> (%s)" % (ins, outs)
        for s in iface.findall("signal"):
            table["signals"][s.get("name")] = "(%s)" % "".join(a.get("type")
                                                              for a in s.findall("arg"))
        for p in iface.findall("property"):
            table["properties"][p.get("name")] = "%s %s" % (p.get("type"), p.get("access"))
    for node in root.findall("node"):
        child = node.get("name")
        if not child:
            continue
        for name, table in introspect_tree(bus, dest, path.rstrip("/") + "/" + child,
                                           private).items():
            if name in found:
                found[name]["paths"].extend(table["paths"])
            else:
                found[name] = table
    return found


def direct_screencast(bus, dest, state, interfaces, private):
    """ScreenCast sessions on mutter called directly: a monitor, then a virtual stream;
    the session's and stream's interfaces by introspection."""
    result = {}
    connector = state[1][0][0][0]
    sc = "org.gnome.Mutter.ScreenCast"
    for kind in ["monitor", "virtual"]:
        steps = []
        session = str(bus.call(dest, "/org/gnome/Mutter/ScreenCast", sc, "CreateSession",
                               "a{sv}", ({},)))
        steps.append(["CreateSession({})", session])
        added, closed = [], []
        m1 = bus.conn.add_signal_receiver(lambda node, path=None: added.append((int(node), path)),
                                          signal_name="PipeWireStreamAdded",
                                          dbus_interface=sc + ".Stream", path_keyword="path")
        m2 = bus.conn.add_signal_receiver(lambda: closed.append(True), signal_name="Closed",
                                          dbus_interface=sc + ".Session", path=session)
        if kind == "monitor":
            stream = bus.call(dest, session, sc + ".Session", "RecordMonitor", "sa{sv}",
                              (connector, {"cursor-mode": dbus.UInt32(1)}))
        else:
            stream = bus.call(dest, session, sc + ".Session", "RecordVirtual", "a{sv}",
                              ({"cursor-mode": dbus.UInt32(1)},))
        stream = str(stream)
        steps.append(["Record%s(cursor-mode=1)" % kind.title(), stream])
        if kind == "monitor":
            interfaces.update(introspect_tree(bus, dest, session, private))
            interfaces.update(introspect_tree(bus, dest, stream, private))
        steps.append(["stream properties before Start",
                      plain(bus.props(dest, stream, sc + ".Stream"))])
        bus.call(dest, session, sc + ".Session", "Start")
        wait_until("PipeWireStreamAdded", lambda: added, 10)
        steps.append(["signal PipeWireStreamAdded", "a node id > 0" if added[0][0] > 0
                      else added[0][0], "from the stream" if added[0][1] == stream else added[0][1]])
        steps.append(["stream properties after Start",
                      plain(bus.props(dest, stream, sc + ".Stream"))])
        bus.call(dest, session, sc + ".Session", "Stop")
        wait_until("Closed", lambda: closed, 10)
        steps.append(["Stop", "signal Closed"])
        m1.remove()
        m2.remove()
        result[kind] = steps
    return result


def mutter_frame(bus, mutter, name):
    """A photograph of the headless mutter's monitor: one frame of a ScreenCast stream of
    its own, taken by GStreamer from the sandbox's PipeWire (linked by hand: there is no
    session manager), as OUT/shots/NAME.png."""
    sc = "org.gnome.Mutter.ScreenCast"
    session = str(bus.call(mutter, "/org/gnome/Mutter/ScreenCast", sc, "CreateSession", "a{sv}",
                           ({},)))
    added = []
    match = bus.conn.add_signal_receiver(lambda node: added.append(int(node)),
                                         signal_name="PipeWireStreamAdded",
                                         dbus_interface=sc + ".Stream")
    bus.call(mutter, session, sc + ".Session", "RecordMonitor", "sa{sv}",
             ("Meta-0", {"cursor-mode": dbus.UInt32(1)}))
    bus.call(mutter, session, sc + ".Session", "Start")
    node = wait_until("mutter's stream", lambda: added and added[0], 10)
    shots = OUT / "shots"
    shots.mkdir(exist_ok=True)
    env = dict(os.environ, GST_PLUGIN_LOADING_WHITELIST="coreelements,pipewire,videoconvertscale,png")
    grab = subprocess.Popen(["gst-launch-1.0", "-q", "pipewiresrc", "autoconnect=false",
                             "client-name=x5-grab", "num-buffers=1", "!", "videoconvert", "!",
                             "pngenc", "!", "filesink", "location=%s" % (shots / (name + ".png"))],
                            env=env, stdin=subprocess.DEVNULL, stdout=sys.stderr, stderr=sys.stderr)
    try:
        for _ in range(50):
            linked = subprocess.run(["pw-link", str(node), "x5-grab"], capture_output=True,
                                    timeout=10)
            if linked.returncode == 0:
                break
            time.sleep(0.1)
        grab.wait(15)
    finally:
        if grab.poll() is None:
            grab.kill()
            grab.wait()
        bus.call(mutter, session, sc + ".Session", "Stop")
        match.remove()


def mutter_keys(bus, mutter, combos=SCREENCAST_KEYS):
    """Answers xdp-gnome's dialog on mutter's display (no sway there) with mutter's own
    remote desktop keyboard, which reaches only this headless mutter."""
    def answer(_path):
        time.sleep(3)
        mutter_frame(bus, mutter, "mutter-dialog")
        rd = "org.gnome.Mutter.RemoteDesktop"
        session = bus.call(mutter, "/org/gnome/Mutter/RemoteDesktop", rd, "CreateSession")
        bus.call(mutter, session, rd + ".Session", "Start")
        # The same Linux key codes as on the sway (KEY): modifiers first, released last.
        for combo in combos:
            keys = [KEY[k] for k in combo.split("+")]
            for k in keys:
                bus.call(mutter, session, rd + ".Session", "NotifyKeyboardKeycode", "ub",
                         (dbus.UInt32(k), True))
                time.sleep(0.05)
            for k in reversed(keys):
                bus.call(mutter, session, rd + ".Session", "NotifyKeyboardKeycode", "ub",
                         (dbus.UInt32(k), False))
                time.sleep(0.05)
            time.sleep(0.3)
        bus.call(mutter, session, rd + ".Session", "Stop")
        time.sleep(1)
        mutter_frame(bus, mutter, "mutter-after-keys")
        return True
    return answer


def close_request(bus, path):
    time.sleep(2)
    bus.call(PORTAL, path, "org.freedesktop.portal.Request", "Close")
    return "closed"


def scenario_standard():
    """The portal stack on a bus that also has the standard service directories: which
    names get activated (the bus's log has every activation asked for)."""
    bus = Bus()
    portal_conf()
    monitor = Monitor(bus, "standard-bus")
    fake = Fake(bus, "standard-fake")
    activate(bus, os.environ["WAYLAND_DISPLAY"])
    app = App(bus)
    screencast(bus, app, dialog_keys(bus, "standard", SCREENCAST_KEYS), None, "standard")
    screenshot(bus, app, "standard-screenshot", interactive=False)
    pump(3.0)
    check_bus_processes(bus)
    owners = sorted(str(n) for n in bus.bus_call("ListNames") if not str(n).startswith(":"))
    STEPS.append(["standard", "names owned at the end", owners])
    messages = monitor.stop()
    fake.stop()
    started = [m["args"] for m in messages if m.get("member") == "StartServiceByName"
               and m["kind"] == "call"]
    STEPS.append(["standard", "StartServiceByName asked", sorted({a[0] for a in started})])
    called = sorted({m["dest"] for m in messages if m.get("kind") == "call" and m.get("dest")
                     and not str(m["dest"]).startswith(":")
                     and m["dest"] != "org.freedesktop.DBus"})
    STEPS.append(["standard", "well-known names called", called])
    write_steps("standard-app.txt")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    problems = env_problems(dict(os.environ))
    ENV_REPORT.append({"process": "scenario", "problems": problems})
    try:
        if problems:
            raise SystemExit("the scenario reaches outside the sandbox: %s" % problems)
        {"contract": scenario_contract, "variants": scenario_variants,
         "restart": scenario_restart, "mutter": scenario_mutter,
         "standard": scenario_standard, "virtual": scenario_virtual,
         "mutter-virtual": scenario_mutter_virtual}[SCENARIO]()
    finally:
        (OUT / "env-check.json").write_text(json.dumps(ENV_REPORT, indent=1))
        for name in ["pipewire.log", "dbus-system.log"]:
            if (RUNTIME / name).exists():
                (OUT / name).write_text((RUNTIME / name).read_text(errors="replace"))
        if STEPS:
            write_steps(SCENARIO + "-steps.txt")
        for child in CHILDREN:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(5)
                except subprocess.TimeoutExpired:
                    child.kill()
    log("done")


if __name__ == "__main__":
    main()
