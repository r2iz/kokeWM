// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/desktop-fingerprint.sh` against fixtures (`--root`): a recorded `/proc`, `/tmp`,
//! runtime directory and HOME in the test's artifacts, and stand-ins for `busctl` and
//! `systemctl` that record how they were called. The script never reaches the desktop
//! here: the environment is cleared, the stand-ins come first in `PATH`, and the bus and
//! the systemd manager it names are in the fixture's runtime directory.

use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::artifacts::Artifacts;

const SCRIPT: &str = "scripts/desktop-fingerprint.sh";
/// The names of screen sharing whose owners the fingerprint names (m3-plan 6.4): GNOME's
/// (kokeWM's Mutter-compatible faces take them in M3) and the two portal backends.
const SCREEN_SHARING_NAMES: [&str; 6] = [
    "org.gnome.Mutter.ScreenCast",
    "org.gnome.Mutter.DisplayConfig",
    "org.gnome.Shell.Introspect",
    "org.gnome.Shell.Screenshot",
    "org.freedesktop.impl.portal.desktop.gnome",
    WLR_PORTAL,
];
const WLR_PORTAL: &str = "org.freedesktop.impl.portal.desktop.wlr";
/// Where the recorded machine's kokeWM tests keep their runtime directories: its main
/// checkout's `target/`.
const TEST_RUNTIMES: &str = "/home/u/git/kokeWM/target";

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A recorded desktop: what the script reads, and the stand-ins of what it runs.
struct Desktop {
    artifacts: Artifacts,
    root: PathBuf,
    stubs: PathBuf,
    calls: PathBuf,
    uid: u32,
}

impl Desktop {
    /// Wayfire's session as the M2 plan found it (1.3): fcitx5 owning its bus name, an
    /// Xwayland and a satellite, Wayfire's and the bus's sockets, a lockless X socket, and
    /// sockets of the user's applications that come and go (not part of the fingerprint);
    /// and as the M3 plan found it (1.3, 6.4): the user's PipeWire and WirePlumber with
    /// PipeWire's two sockets, xdg-desktop-portal and xdpw (`-r`, from Wayfire's autostart),
    /// which owns the wlr portal's name, and none of the names of GNOME's screen sharing.
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let uid = fs::metadata(artifacts.dir()).expect("the artifacts").uid();
        let desktop = Self {
            root: artifacts.path("root"),
            stubs: artifacts.path("stubs"),
            calls: artifacts.path("calls.txt"),
            artifacts,
            uid,
        };
        let run = format!("/run/user/{uid}");
        desktop.write(
            "proc/net/unix",
            &[
                "Num       RefCount Protocol Flags    Type St Inode Path".to_owned(),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20001 {run}/wayland-1"),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20002 {run}/bus"),
                format!("0000000000000000: 00000003 00000000 00000000 0001 03 20003 {run}/wayland-1"),
                "0000000000000000: 00000002 00000000 00010000 0001 01 20004 @/tmp/.X11-unix/X20".to_owned(),
                "0000000000000000: 00000002 00000000 00010000 0001 01 20005 /tmp/.X11-unix/X1".to_owned(),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20006 {run}/systemd/private"),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20010 {run}/kokewm-wayland-1.sock"),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20011 {run}/Alacritty-wayland-1-7.sock"),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20012 {run}/wayland-proxy-42"),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20013 {run}/pipewire-0"),
                format!("0000000000000000: 00000002 00000000 00010000 0001 01 20014 {run}/pipewire-0-manager"),
                format!("0000000000000000: 00000003 00000000 00000000 0001 03 20015 {run}/pipewire-0"),
                "0000000000000000: 00000002 00000000 00010000 0001 01 20007 /home/u/app.sock".to_owned(),
                "0000000000000000: 00000002 00000000 00010000 0001 01 20008".to_owned(),
                "0000000000000000: 00000003 00000000 00000000 0001 03 20009".to_owned(),
            ]
            .map(|l| l + "\n")
            .concat(),
        );
        for (pid, comm) in [
            (100, "fcitx5"),
            (200, "Xwayland"),
            (300, "xwayland-satell"),
            (400, "bash"),
            (600, "pipewire"),
            (601, "wireplumber"),
            (604, "pipewire-pulse"),
        ] {
            desktop.write(&format!("proc/{pid}/comm"), &format!("{comm}\n"));
        }
        // The kernel keeps 15 bytes of a name: the portals' tell themselves apart by their
        // command lines.
        desktop.portal(602, "/usr/lib/xdg-desktop-portal-wlr\0-r\0");
        desktop.portal(603, "/usr/lib/xdg-desktop-portal\0");
        // The user's session's processes run in its runtime directory.
        for pid in [100, 200, 300, 400, 600, 601, 602, 603, 604] {
            desktop.environ(pid, Some(&run));
        }
        desktop.write("tmp/.X11-unix/X1", "");
        desktop.write("tmp/.X1-lock", "      1234\n");
        desktop.write("tmp/unrelated", "");
        fs::create_dir_all(desktop.root.join(format!("run/user/{uid}"))).unwrap();
        fs::create_dir_all(desktop.root.join("home/.config")).unwrap();
        desktop.owners(&[(WLR_PORTAL, 602)]);
        desktop.bus_owner(Some(100));
        desktop.systemctl(
            "printf '%s\\n' HOME=/home/u LANG=ja_JP.UTF-8 WAYLAND_DISPLAY=wayland-1 \
             XDG_CURRENT_DESKTOP=Wayfire:wlroots XMODIFIERS=@im=fcitx",
        );
        desktop
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
    }

    /// A stand-in for `name` that records its arguments and the bus and runtime directory
    /// it was given, then runs `body`.
    fn stub(&self, name: &str, body: &str) {
        fs::create_dir_all(&self.stubs).unwrap();
        let path = self.stubs.join(name);
        fs::write(
            &path,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"{name} $* | bus=$DBUS_SESSION_BUS_ADDRESS run=$XDG_RUNTIME_DIR\" >> '{}'\n{body}\n",
                self.calls.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn busctl(&self, body: &str) {
        self.stub("busctl", body);
    }

    /// A process of a portal, whose name the kernel cuts to `xdg-desktop-por`, with its
    /// command line (NUL-separated, as `/proc` gives it).
    fn portal(&self, pid: u32, cmdline: &str) {
        self.write(&format!("proc/{pid}/comm"), "xdg-desktop-por\n");
        self.write(&format!("proc/{pid}/cmdline"), cmdline);
    }

    /// The environment of process `pid` (NUL-separated, as `/proc` gives it), with
    /// `XDG_RUNTIME_DIR` set to `runtime_dir`, or without it.
    fn environ(&self, pid: u32, runtime_dir: Option<&str>) {
        let mut environ = "HOME=/home/u\0LANG=ja_JP.UTF-8\0".to_owned();
        if let Some(dir) = runtime_dir {
            environ += &format!("XDG_RUNTIME_DIR={dir}\0");
        }
        environ += "PATH=/usr/bin\0";
        self.write(&format!("proc/{pid}/environ"), &environ);
    }

    /// The owners of the bus names other than fcitx5's: `owned` (name, pid), the rest
    /// unowned.
    fn owners(&self, owned: &[(&str, u32)]) {
        let table: String = owned
            .iter()
            .map(|(name, pid)| format!("{name} {pid}\n"))
            .collect();
        fs::write(self.artifacts.path("owners.txt"), table).unwrap();
    }

    /// A bus on which `owner` (or nobody) owns org.fcitx.Fcitx5.
    fn bus_owner(&self, owner: Option<u32>) {
        match owner {
            Some(pid) => self.bus_answers("echo 'b true'", &format!("echo 'u {pid}'")),
            None => self.bus_answers(
                "echo 'b false'",
                "echo 'Call failed: no such name' >&2; exit 1",
            ),
        }
    }

    /// A bus that answers NameHasOwner and GetConnectionUnixProcessID for org.fcitx.Fcitx5
    /// as the shell commands `has_owner` and `process_id` do, and for the other names as
    /// the table of [`Desktop::owners`] says.
    fn bus_answers(&self, has_owner: &str, process_id: &str) {
        let owners = self.artifacts.path("owners.txt");
        let owners = owners.display();
        self.busctl(&format!(
            "case \"$*\" in\n*' NameHasOwner s org.fcitx.Fcitx5') {has_owner} ;;\n\
             *' GetConnectionUnixProcessID s org.fcitx.Fcitx5') {process_id} ;;\n\
             *' NameHasOwner s '*) for n; do :; done; awk -v n=\"$n\" '$1 == n {{ o = 1 }} \
             END {{ print (o ? \"b true\" : \"b false\") }}' '{owners}' ;;\n\
             *' GetConnectionUnixProcessID s '*) for n; do :; done; awk -v n=\"$n\" '$1 == n {{ print \"u \" $2; o = 1 }} \
             END {{ exit !o }}' '{owners}' || {{ echo 'Call failed: no such name' >&2; exit 1; }} ;;\n\
             *) exit 64 ;;\nesac"
        ));
    }

    fn systemctl(&self, body: &str) {
        self.stub("systemctl", body);
    }

    /// Runs the script on the recorded desktop, whose tests' runtime directories are under
    /// [`TEST_RUNTIMES`].
    fn run(&self, args: &[&str]) -> Output {
        self.run_as_is(&[&["--test-runtimes", TEST_RUNTIMES], args].concat())
    }

    /// Runs the script on the recorded desktop with `args` alone.
    fn run_as_is(&self, args: &[&str]) -> Output {
        self.run_on(&[&["--root", self.root.to_str().unwrap()], args].concat())
    }

    /// Runs the script on this machine's `/proc` and `/tmp` (no `--root`; they are only
    /// read), its questions still to the stand-ins, with `args`.
    fn run_live(&self, args: &[&str]) -> Output {
        self.run_on(args)
    }

    fn run_on(&self, args: &[&str]) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.stubs.display());
        Command::new(workspace().join(SCRIPT))
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", "/nonexistent-home")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("cannot run {SCRIPT}: {e}"))
    }

    /// The fingerprint, asserting that the script succeeded.
    fn fingerprint(&self) -> String {
        let out = self.run(&[]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("UTF-8")
    }

    /// Saves the fingerprint as `name` in the artifacts: a baseline for `--compare`.
    fn save(&self, name: &str) -> PathBuf {
        let saved = self.artifacts.path(name);
        fs::write(&saved, self.fingerprint()).unwrap();
        saved
    }

    /// Asserts that the desktop cannot be read now, printed and compared with the baseline
    /// `saved`: each run exits 2 with nothing on standard output, so that neither a baseline
    /// nor a comparison is made from part of the desktop, and says why on standard error
    /// (`why` is part of that line).
    fn assert_unreadable(&self, saved: &Path, why: &str) {
        let printed = self.run(&[]);
        let compared = self.run(&["--compare", saved.to_str().unwrap()]);
        for (mode, out) in [("print", &printed), ("compare", &compared)] {
            assert_eq!(out.status.code(), Some(2), "{mode}: {out:?}");
            assert!(out.stdout.is_empty(), "{mode}: {out:?}");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr
                    .lines()
                    .any(|l| l == "desktop-fingerprint: cannot read the desktop"),
                "{mode}: {stderr}"
            );
            assert!(stderr.contains(why), "{mode}: {why}\n{stderr}");
        }
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(&self.calls)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Every path under the fixture with its size and modification time.
    fn listing(&self) -> Vec<Entry> {
        fn walk(dir: &Path, out: &mut Vec<Entry>) {
            let mut entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
            entries.sort_by_key(|e| e.path());
            for entry in entries {
                let meta = entry.metadata().unwrap();
                out.push((entry.path(), meta.len(), meta.mtime(), meta.mtime_nsec()));
                if meta.is_dir() {
                    walk(&entry.path(), out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }
}

/// A path with its size and modification time (seconds, nanoseconds).
type Entry = (PathBuf, u64, i64, i64);

/// The lines of `text` but the `env-hash` line, and that line's hash.
fn without_hash(text: &str) -> (Vec<&str>, &str) {
    let hash = text
        .lines()
        .find_map(|l| l.strip_prefix("env-hash "))
        .unwrap_or_else(|| panic!("no env-hash line: {text}"));
    let lines = text
        .lines()
        .filter(|l| !l.starts_with("env-hash "))
        .collect();
    (lines, hash)
}

#[test]
fn the_fingerprint_reads_the_recorded_desktop() {
    let desktop = Desktop::new("fingerprint_reads");
    let uid = desktop.uid;

    let text = desktop.fingerprint();

    let (lines, hash) = without_hash(&text);
    let run = format!("/run/user/{uid}");
    assert_eq!(
        lines,
        [
            "bus fcitx5-owner 100".to_owned(),
            "bus owner org.freedesktop.impl.portal.desktop.gnome none".to_owned(),
            "bus owner org.freedesktop.impl.portal.desktop.wlr 602".to_owned(),
            "bus owner org.gnome.Mutter.DisplayConfig none".to_owned(),
            "bus owner org.gnome.Mutter.ScreenCast none".to_owned(),
            "bus owner org.gnome.Shell.Introspect none".to_owned(),
            "bus owner org.gnome.Shell.Screenshot none".to_owned(),
            "config ~/.config/kokewm absent".to_owned(),
            "env WAYLAND_DISPLAY=wayland-1".to_owned(),
            "env XDG_CURRENT_DESKTOP=Wayfire:wlroots".to_owned(),
            "env XMODIFIERS=@im=fcitx".to_owned(),
            format!("listen {run}/bus"),
            format!("listen {run}/kokewm-wayland-1.sock"),
            format!("listen {run}/pipewire-0"),
            format!("listen {run}/pipewire-0-manager"),
            format!("listen {run}/wayland-1"),
            "listen /tmp/.X11-unix/X1".to_owned(),
            "listen @/tmp/.X11-unix/X20".to_owned(),
            "process Xwayland 200".to_owned(),
            "process fcitx5 100".to_owned(),
            "process pipewire 600".to_owned(),
            "process pipewire-pulse 604".to_owned(),
            "process wireplumber 601".to_owned(),
            "process xdg-desktop-portal 603".to_owned(),
            "process xdg-desktop-portal-wlr 602".to_owned(),
            "process xwayland-satell 300".to_owned(),
            "x11 entry X1".to_owned(),
            "x11 lock .X1-lock".to_owned(),
        ],
        "{text}"
    );
    assert!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "{hash}"
    );
}

/// The bus and the systemd manager are asked one read-only question each, on the
/// fixture's runtime directory.
#[test]
fn the_fingerprint_asks_only_read_only_questions() {
    let desktop = Desktop::new("fingerprint_questions");
    let run = desktop.root.join(format!("run/user/{}", desktop.uid));
    let run = run.display();

    desktop.fingerprint();

    let mut calls = desktop.calls();
    calls.sort();
    let bus_call = "busctl --user --no-pager --timeout=5 call org.freedesktop.DBus \
                    /org/freedesktop/DBus org.freedesktop.DBus";
    let env = format!("| bus=unix:path={run}/bus run={run}");
    let mut expected = vec![
        format!("{bus_call} GetConnectionUnixProcessID s org.fcitx.Fcitx5 {env}"),
        format!("{bus_call} GetConnectionUnixProcessID s {WLR_PORTAL} {env}"),
        format!("{bus_call} NameHasOwner s org.fcitx.Fcitx5 {env}"),
        format!("systemctl --user --no-pager show-environment {env}"),
    ];
    expected
        .extend(SCREEN_SHARING_NAMES.map(|name| format!("{bus_call} NameHasOwner s {name} {env}")));
    expected.sort();
    assert_eq!(calls, expected);
}

#[test]
fn the_fingerprint_changes_nothing_it_reads() {
    let desktop = Desktop::new("fingerprint_read_only");
    let before = desktop.listing();

    desktop.fingerprint();
    desktop.run(&["--dry-run"]);

    assert_eq!(desktop.listing(), before);
}

#[test]
fn a_dry_run_runs_nothing_and_names_what_it_would_read() {
    let desktop = Desktop::new("fingerprint_dry_run");

    let out = desktop.run(&["--dry-run"]);

    assert!(out.status.success(), "{out:?}");
    assert!(desktop.calls().is_empty(), "{:?}", desktop.calls());
    let text = String::from_utf8(out.stdout).unwrap();
    let root = desktop.root.display();
    for expected in [
        "would run: busctl --user --no-pager --timeout=5 call org.freedesktop.DBus".to_owned(),
        "  with DBUS_SESSION_BUS_ADDRESS=unix:path=".to_owned(),
        "would run: systemctl --user --no-pager show-environment".to_owned(),
        format!("would read: {root}/proc/net/unix"),
        format!("would read: {root}/proc/*/comm"),
        format!("would read: {root}/proc/*/environ"),
        format!("would read: {root}/tmp/.X11-unix"),
        format!("would read: {root}/home/.config/kokewm"),
        format!("would leave out: the processes whose XDG_RUNTIME_DIR is under {TEST_RUNTIMES}/"),
    ] {
        assert!(
            text.lines().any(|l| l.starts_with(&expected)),
            "{expected}\n{text}"
        );
    }
}

#[test]
fn an_unowned_bus_name_is_none() {
    let desktop = Desktop::new("fingerprint_unowned");
    desktop.bus_owner(None);

    let text = desktop.fingerprint();

    assert!(text.lines().any(|l| l == "bus fcitx5-owner none"), "{text}");
}

/// B10-08: a bus that does not answer is a fact that cannot be read, not a value of it.
#[test]
fn a_bus_that_cannot_answer_fails_the_run() {
    let desktop = Desktop::new("fingerprint_bus_down");
    let saved = desktop.save("before.txt");

    desktop.busctl("echo 'Failed to connect to bus: Connection refused' >&2; exit 1");

    desktop.assert_unreadable(&saved, "session bus");
}

/// B10-08: nor is a systemd user manager that does not answer.
#[test]
fn a_silent_manager_fails_the_run() {
    let desktop = Desktop::new("fingerprint_manager_down");
    let saved = desktop.save("before.txt");

    desktop.systemctl("echo 'Failed to connect to bus: No such file or directory' >&2; exit 1");

    desktop.assert_unreadable(&saved, "systemd user manager");
}

/// B10-08: nor a bus that answers out of form, or gives no pid for the name it says is
/// owned.
#[test]
fn an_answer_out_of_form_fails_the_run() {
    let desktop = Desktop::new("fingerprint_out_of_form");
    let saved = desktop.save("before.txt");

    for (has_owner, process_id) in [
        ("echo 'b maybe'", "echo 'u 100'"),
        ("echo 'b true'", "echo 'u x'"),
        (
            "echo 'b true'",
            "echo 'Call failed: no such name' >&2; exit 1",
        ),
    ] {
        desktop.bus_answers(has_owner, process_id);

        desktop.assert_unreadable(&saved, "session bus");
    }
}

/// B10-08 as m2-x3 met it: with the bus and the manager out of reach before and after,
/// what is left of the desktop never compares as unchanged.
#[test]
fn a_desktop_out_of_reach_is_never_unchanged() {
    let desktop = Desktop::new("fingerprint_out_of_reach");
    desktop.busctl("echo 'Failed to connect to bus: No such file or directory' >&2; exit 1");
    desktop.systemctl("echo 'Failed to connect to bus: No such file or directory' >&2; exit 1");
    let saved = desktop.artifacts.path("before.txt");
    fs::write(&saved, desktop.run(&[]).stdout).unwrap();

    let compared = desktop.run(&["--compare", saved.to_str().unwrap()]);

    let stderr = String::from_utf8_lossy(&compared.stderr);
    assert!(!stderr.contains("unchanged"), "{stderr}");
    desktop.assert_unreadable(&saved, "session bus");
}

#[test]
fn the_kokewm_config_directory_is_seen() {
    let desktop = Desktop::new("fingerprint_config");
    desktop.write("home/.config/kokewm/config.toml", "");

    let text = desktop.fingerprint();

    assert!(
        text.lines().any(|l| l == "config ~/.config/kokewm present"),
        "{text}"
    );
}

/// Any variable of the manager's environment moves the hash, the watched ones also show.
#[test]
fn the_hash_covers_the_whole_manager_environment() {
    let desktop = Desktop::new("fingerprint_hash");
    let first = desktop.fingerprint();
    let before = without_hash(&first).1;

    desktop.systemctl(
        "printf '%s\\n' HOME=/home/u LANG=C WAYLAND_DISPLAY=wayland-1 \
         XDG_CURRENT_DESKTOP=Wayfire:wlroots XMODIFIERS=@im=fcitx",
    );
    let text = desktop.fingerprint();

    let (_, after) = without_hash(&text);
    assert_ne!(before, after);
}

/// `--compare FILE` prints the difference to an earlier fingerprint and fails on one: a
/// new X socket and fcitx5 restarted under another pid.
#[test]
fn compare_fails_on_a_difference_and_passes_without_one() {
    let desktop = Desktop::new("fingerprint_compare");
    let saved = desktop.save("before.txt");
    let saved_arg = saved.to_str().unwrap();

    let same = desktop.run(&["--compare", saved_arg]);
    fs::remove_dir_all(desktop.root.join("proc/100")).unwrap();
    desktop.write("proc/101/comm", "fcitx5\n");
    desktop.bus_owner(Some(101));
    let mut unix = fs::read_to_string(desktop.root.join("proc/net/unix")).unwrap();
    unix.push_str(
        "0000000000000000: 00000002 00000000 00010000 0001 01 20010 @/tmp/.X11-unix/X90\n",
    );
    desktop.write("proc/net/unix", &unix);
    let changed = desktop.run(&["--compare", saved_arg]);

    assert!(same.status.success(), "{same:?}");
    assert_eq!(changed.status.code(), Some(1), "{changed:?}");
    let diff = String::from_utf8(changed.stdout).unwrap();
    for expected in [
        "-bus fcitx5-owner 100",
        "+bus fcitx5-owner 101",
        "-process fcitx5 100",
        "+process fcitx5 101",
        "+listen @/tmp/.X11-unix/X90",
    ] {
        assert!(diff.lines().any(|l| l == expected), "{expected}\n{diff}");
    }
}

/// A fact that cannot be read fails the run (`Desktop::assert_unreadable`). Here the socket
/// table goes missing after a baseline with no listening sockets in it, which a comparison
/// of what is left would call unchanged.
#[test]
fn an_unreadable_socket_table_fails_the_run() {
    let desktop = Desktop::new("fingerprint_unreadable");
    desktop.write(
        "proc/net/unix",
        "Num       RefCount Protocol Flags    Type St Inode Path\n",
    );
    let saved = desktop.save("before.txt");

    fs::remove_file(desktop.root.join("proc/net/unix")).unwrap();

    desktop.assert_unreadable(&saved, "proc/net/unix");
}

/// m3-plan 6.4: a test that took a name of screen sharing on the desktop's bus, started a
/// PipeWire on the desktop's runtime directory, or restarted the user's PipeWire or a
/// portal shows in the comparison.
#[test]
fn compare_sees_the_screen_sharing_names_pipewire_and_the_portals() {
    let desktop = Desktop::new("fingerprint_screen_sharing");
    let saved = desktop.save("before.txt");
    let saved_arg = saved.to_str().unwrap();
    let run = format!("/run/user/{}", desktop.uid);

    desktop.owners(&[(WLR_PORTAL, 602), ("org.gnome.Mutter.ScreenCast", 700)]);
    let mut unix = fs::read_to_string(desktop.root.join("proc/net/unix")).unwrap();
    unix.push_str(&format!(
        "0000000000000000: 00000002 00000000 00010000 0001 01 20020 {run}/pipewire-1\n"
    ));
    desktop.write("proc/net/unix", &unix);
    fs::remove_dir_all(desktop.root.join("proc/600")).unwrap();
    desktop.write("proc/610/comm", "pipewire\n");
    fs::remove_dir_all(desktop.root.join("proc/602")).unwrap();
    desktop.portal(612, "/usr/lib/xdg-desktop-portal-gnome\0");
    let changed = desktop.run(&["--compare", saved_arg]);

    assert_eq!(changed.status.code(), Some(1), "{changed:?}");
    let diff = String::from_utf8(changed.stdout).unwrap();
    for expected in [
        "-bus owner org.gnome.Mutter.ScreenCast none".to_owned(),
        "+bus owner org.gnome.Mutter.ScreenCast 700".to_owned(),
        format!("+listen {run}/pipewire-1"),
        "-process pipewire 600".to_owned(),
        "+process pipewire 610".to_owned(),
        "-process xdg-desktop-portal-wlr 602".to_owned(),
        "+process xdg-desktop-portal-gnome 612".to_owned(),
    ] {
        assert!(diff.lines().any(|l| l == expected), "{expected}\n{diff}");
    }
}

/// B10-08 for the facts of 6.4 too: a bus that answers a question about a name of screen
/// sharing out of form, or gives no pid for one it says is owned, fails the run.
#[test]
fn an_answer_about_a_screen_sharing_name_out_of_form_fails_the_run() {
    let desktop = Desktop::new("fingerprint_screen_sharing_out_of_form");
    let saved = desktop.save("before.txt");

    for broken in [
        "case \"$*\" in\n*' s org.gnome.Shell.Screenshot') echo 'b maybe' ;;\n\
         *' NameHasOwner s org.fcitx.Fcitx5') echo 'b true' ;;\n\
         *' GetConnectionUnixProcessID s org.fcitx.Fcitx5') echo 'u 100' ;;\n\
         *' NameHasOwner s '*) echo 'b false' ;;\n*) exit 64 ;;\nesac"
            .to_owned(),
        format!(
            "case \"$*\" in\n*' NameHasOwner s org.fcitx.Fcitx5') echo 'b true' ;;\n\
             *' GetConnectionUnixProcessID s org.fcitx.Fcitx5') echo 'u 100' ;;\n\
             *' NameHasOwner s {WLR_PORTAL}') echo 'b true' ;;\n\
             *' NameHasOwner s '*) echo 'b false' ;;\n\
             *' GetConnectionUnixProcessID s {WLR_PORTAL}') echo 'Call failed' >&2; exit 1 ;;\n\
             *) exit 64 ;;\nesac"
        ),
    ] {
        desktop.busctl(&broken);

        desktop.assert_unreadable(&saved, "session bus");
    }
}

/// A socket table that reads differently each time, as the kernel's `/proc/net/unix` can
/// while sockets come and go during a read (it walks the table anew for each `read()`, and
/// a socket that closes ahead of the reader shifts the rest): the fixture's
/// `proc/net/unix` becomes a FIFO whose `n`-th read, from 0, gets `table(n)`. The writer
/// gives each reader its table, closes, and waits [`ChangingTable::BETWEEN_READS`] for that
/// reader to close before it opens for the next one (a writer that opened at once would join
/// the same reader's stream, which would then never end). Should a slow reader still get the
/// next table too, it reads both, as a read across a change of the table may. Dropping it ends
/// the stand-in.
struct ChangingTable {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<()>>,
}

impl ChangingTable {
    const BETWEEN_READS: Duration = Duration::from_millis(100);

    fn new(desktop: &Desktop, table: impl Fn(usize) -> String + Send + 'static) -> Self {
        let path = desktop.root.join("proc/net/unix");
        fs::remove_file(&path).unwrap();
        let made = Command::new("mkfifo").arg(&path).status().unwrap();
        assert!(made.success(), "mkfifo {}", path.display());
        let stop = Arc::new(AtomicBool::new(false));
        let writer = thread::spawn({
            let (path, stop) = (path.clone(), Arc::clone(&stop));
            move || {
                for n in 0.. {
                    // Blocks until a reader opens the FIFO.
                    let mut fifo = fs::OpenOptions::new().write(true).open(&path).unwrap();
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    // A reader that went away already loses this table.
                    let _ = fifo.write_all(table(n).as_bytes());
                    drop(fifo);
                    thread::sleep(Self::BETWEEN_READS);
                }
            }
        });
        Self {
            path,
            stop,
            writer: Some(writer),
        }
    }
}

impl Drop for ChangingTable {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // The writer waits in `open` for a reader: this one lets it see `stop`.
        let mut last = Vec::new();
        if let Ok(mut fifo) = fs::File::open(&self.path) {
            let _ = fifo.read_to_end(&mut last);
        }
        if let Some(writer) = self.writer.take() {
            writer.join().expect("the FIFO's writer");
        }
    }
}

/// The fixture's socket table without the line of PipeWire's manager socket.
fn without_the_pipewire_manager(table: &str) -> String {
    table
        .lines()
        .filter(|l| !l.ends_with("/pipewire-0-manager"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The false difference of the Z2 rebuild wave: a `--compare` after a GPU run reported
/// `+listen …/pipewire-0-manager`, a socket that had been listening for days, because the
/// baseline's read of `/proc/net/unix` had lost its line while other sockets came and went.
/// A listening socket that one read of the table misses is still in the fingerprint.
#[test]
fn a_listening_socket_that_one_read_of_the_table_misses_is_still_seen() {
    let desktop = Desktop::new("fingerprint_table_read_misses_one");
    let saved = desktop.save("before.txt");
    let table = fs::read_to_string(desktop.root.join("proc/net/unix")).unwrap();
    let missing = without_the_pipewire_manager(&table);
    assert_ne!(missing, table);
    let changing = ChangingTable::new(&desktop, move |n| {
        if n == 0 {
            missing.clone()
        } else {
            table.clone()
        }
    });

    let printed = desktop.run(&[]);
    let compared = desktop.run(&["--compare", saved.to_str().unwrap()]);
    drop(changing);

    assert!(printed.status.success(), "{printed:?}");
    assert_eq!(
        String::from_utf8(printed.stdout).unwrap(),
        fs::read_to_string(&saved).unwrap()
    );
    assert!(compared.status.success(), "{compared:?}");
}

/// A socket table that never reads the same twice in a row is a fact that cannot be read.
#[test]
fn a_socket_table_that_reads_differently_each_time_fails_the_run() {
    let desktop = Desktop::new("fingerprint_table_never_settles");
    let saved = desktop.save("before.txt");
    let table = fs::read_to_string(desktop.root.join("proc/net/unix")).unwrap();
    let run = format!("/run/user/{}", desktop.uid);
    let changing = ChangingTable::new(&desktop, move |n| {
        format!(
            "{table}0000000000000000: 00000002 00000000 00010000 0001 01 30000 {run}/wayland-{}\n",
            100 + n
        )
    });

    desktop.assert_unreadable(&saved, "proc/net/unix differ");
    drop(changing);
}

/// The daemons of concurrent e2e and testkit runs (a private PipeWire and WirePlumber, an
/// fcitx5, a private portal), whose `XDG_RUNTIME_DIR` is under the repository's `target/`
/// (`--test-runtimes`), are no part of the user's session: the fingerprint leaves them out,
/// so that their coming and going is no change of the desktop, and says on standard error how
/// many it left out. Any other process stays, so that a real desktop process started with
/// another runtime directory is a change: one of the user's runtime directory, one of
/// `/tmp`, one of a directory in the user's runtime directory, one of a directory beside
/// `target/` or reached from it by `..`, one without `XDG_RUNTIME_DIR`, and one whose
/// environment cannot be read (the guard does not guess).
#[test]
fn processes_of_the_tests_runtime_directories_are_left_out() {
    let desktop = Desktop::new("fingerprint_tests_runtime_directories");
    let saved = desktop.save("before.txt");
    let saved_arg = saved.to_str().unwrap();
    let run = format!("/run/user/{}", desktop.uid);

    for (pid, comm, dir) in [
        (700, "pipewire", format!("{TEST_RUNTIMES}/e2e/run-1/rt")),
        (701, "wireplumber", format!("{TEST_RUNTIMES}/e2e/run-1/rt")),
        (
            702,
            "fcitx5",
            "/home/u/git/kokeWM/crates/kokewm-core/../../target/testkit/run".to_owned(),
        ),
    ] {
        desktop.write(&format!("proc/{pid}/comm"), &format!("{comm}\n"));
        desktop.environ(pid, Some(&dir));
    }
    desktop.portal(703, "/usr/lib/xdg-desktop-portal-gnome\0");
    desktop.environ(
        703,
        Some(&format!("{TEST_RUNTIMES}/wt-x/target/e2e-rt/1-0/run")),
    );
    let left_out = desktop.run(&["--compare", saved_arg]);

    assert!(left_out.status.success(), "{left_out:?}");
    let stderr = String::from_utf8_lossy(&left_out.stderr);
    assert!(
        stderr.lines().any(|l| l
            == format!(
                "desktop-fingerprint: left out 4 processes of the tests' runtime directories \
                 under {TEST_RUNTIMES}/: pipewire 700, wireplumber 701, fcitx5 702, \
                 xdg-desktop-portal-gnome 703"
            )),
        "{stderr}"
    );

    for (pid, comm, dir) in [
        (800, "pipewire", Some(run.clone())),
        (801, "wireplumber", None),
        (803, "Xwayland", Some("/tmp/kokewm-sandbox-x/rt".to_owned())),
        (804, "pipewire-pulse", Some(format!("{run}/kokewm-test"))),
        (
            805,
            "wireplumber",
            Some(format!("{TEST_RUNTIMES}-other/rt")),
        ),
        (806, "pipewire", Some(format!("{TEST_RUNTIMES}/../rt"))),
        (807, "fcitx5", Some("target/rt".to_owned())),
    ] {
        desktop.write(&format!("proc/{pid}/comm"), &format!("{comm}\n"));
        desktop.environ(pid, dir.as_deref());
    }
    desktop.write("proc/802/comm", "fcitx5\n");
    let kept = desktop.run(&["--compare", saved_arg]);

    assert_eq!(kept.status.code(), Some(1), "{kept:?}");
    let diff = String::from_utf8(kept.stdout).unwrap();
    assert_eq!(
        diff.lines().collect::<Vec<_>>(),
        [
            "+process Xwayland 803",
            "+process fcitx5 802",
            "+process fcitx5 807",
            "+process pipewire 800",
            "+process pipewire 806",
            "+process pipewire-pulse 804",
            "+process wireplumber 801",
            "+process wireplumber 805",
        ],
        "{diff}"
    );
}

/// Without `--test-runtimes`, the tests' runtime directories are those under the main
/// checkout's `target/`, even when this worktree is elsewhere. A process of `/tmp` stays.
#[test]
fn the_tests_runtime_directories_are_under_the_main_checkouts_target() {
    let desktop = Desktop::new("fingerprint_main_checkouts_target");
    let saved = desktop.save("before.txt");
    // Git lists the main checkout first, independently of the script's common-dir lookup.
    let trees = Command::new("git")
        .args(["worktree", "list", "--porcelain", "-z"])
        .current_dir(workspace())
        .env_clear()
        .output()
        .expect("git");
    assert!(trees.status.success(), "{trees:?}");
    let main = trees.stdout.split(|&byte| byte == 0).next().unwrap();
    let path = std::str::from_utf8(main).expect("a UTF-8 path");
    let target = Path::new(path.strip_prefix("worktree ").expect("the main checkout"))
        .canonicalize()
        .expect("the main checkout exists")
        .join("target");

    desktop.write("proc/700/comm", "pipewire\n");
    desktop.environ(700, Some(target.join("e2e-rt/1-0/run").to_str().unwrap()));
    desktop.write("proc/701/comm", "Xwayland\n");
    desktop.environ(701, Some("/tmp/kokewm-sandbox-x/rt"));
    let out = desktop.run_as_is(&["--compare", saved.to_str().unwrap()]);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let diff = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        diff.lines().collect::<Vec<_>>(),
        ["+process Xwayland 701"],
        "{diff}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.lines().any(
            |l| l.starts_with("desktop-fingerprint: left out 1 processes")
                && l.ends_with("/target/: pipewire 700")
        ),
        "{stderr}"
    );
}

/// Processes of this machine that the test starts, named like the user's WirePlumber, each
/// with its `XDG_RUNTIME_DIR`; they wait on their standard input and are killed when dropped.
struct LiveProcesses(Vec<std::process::Child>);

impl LiveProcesses {
    fn start(artifacts: &Artifacts, runtime_dirs: &[&Path]) -> Self {
        let program = artifacts.path("bin/wireplumber");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "#!/bin/sh\nread -r _\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        Self(
            runtime_dirs
                .iter()
                .map(|dir| {
                    Command::new(&program)
                        .env_clear()
                        .env("XDG_RUNTIME_DIR", dir)
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .expect("the stand-in runs")
                })
                .collect(),
        )
    }

    fn pid(&self, i: usize) -> u32 {
        self.0[i].id()
    }
}

impl Drop for LiveProcesses {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Codex's R2-02: on this machine (no `--root`), the tests' runtime directories and each
/// process's `XDG_RUNTIME_DIR` are resolved as the system resolves them (symlinks, then `..`),
/// and a process is left out only when its directory is under the tests' runtime directories
/// then: one whose path under them leads out through a symlink stays, one reached from
/// elsewhere through a symlink into them is left out, `..` after a symlink follows the
/// symlink, a path that does not resolve stays (the guard does not guess), and tests' runtime
/// directories named through a symlink are where it points; ones that do not resolve make no
/// fingerprint. A recorded desktop (`--root`)
/// keeps resolving by name alone: its paths are not this machine's.
#[test]
fn live_runtime_dirs_are_compared_as_the_system_resolves_them() {
    use std::os::unix::fs::symlink;

    let desktop = Desktop::new("fingerprint_live_symlinks");
    let base = desktop.artifacts.path("base");
    let other = desktop.artifacts.path("other");
    for dir in ["base/x/rt", "other/rt", "other/sub", "other/rt-dotdot"] {
        fs::create_dir_all(desktop.artifacts.path(dir)).unwrap();
    }
    symlink("../other", base.join("out")).unwrap();
    symlink("../base/x", other.join("in")).unwrap();
    symlink("../other/sub", base.join("up")).unwrap();
    symlink("base", desktop.artifacts.path("base-link")).unwrap();
    // Each process's directory, and whether it is left out.
    let cases = [
        (base.join("out/rt"), false),
        (other.join("in/rt"), true),
        (base.join("up/../rt-dotdot"), false),
        (base.join("gone/rt"), false),
        (base.join("x/rt"), true),
        (base.clone(), false),
    ];
    let dirs: Vec<&Path> = cases.iter().map(|(dir, _)| dir.as_path()).collect();
    let processes = LiveProcesses::start(&desktop.artifacts, &dirs);

    for runtimes in [&base, &desktop.artifacts.path("base-link")] {
        let out = desktop.run_live(&["--test-runtimes", runtimes.to_str().unwrap()]);

        assert!(out.status.success(), "{runtimes:?}: {out:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let left_out_line = stderr
            .lines()
            .find(|l| l.starts_with("desktop-fingerprint: left out "))
            .unwrap_or_else(|| panic!("{runtimes:?}: {stderr}"));
        assert!(
            left_out_line.contains(&format!("under {}/", base.display())),
            "{runtimes:?}: {left_out_line}"
        );
        let left_out: Vec<&str> = left_out_line
            .split_once("/: ")
            .map_or(Vec::new(), |(_, names)| names.split(", ").collect());
        for (i, (dir, expected)) in cases.iter().enumerate() {
            let named = format!("wireplumber {}", processes.pid(i));
            let kept = stdout.lines().any(|l| l == format!("process {named}"));
            assert_eq!(
                (left_out.contains(&named.as_str()), kept),
                (*expected, !*expected),
                "{runtimes:?}: {}",
                dir.display()
            );
        }
    }

    let missing = desktop.artifacts.path("missing");
    let out = desktop.run_live(&["--test-runtimes", missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");

    for (pid, (dir, _)) in (900..).zip(&cases) {
        desktop.write(&format!("proc/{pid}/comm"), "wireplumber\n");
        desktop.environ(pid, Some(dir.to_str().unwrap()));
    }
    let out = desktop.run_as_is(&["--test-runtimes", base.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.lines().any(|l| l
            == format!(
                "desktop-fingerprint: left out 4 processes of the tests' runtime directories \
                 under {}/: wireplumber 900, wireplumber 902, wireplumber 903, \
                 wireplumber 904",
                base.display()
            )),
        "by name alone: {stderr}"
    );
}

/// The fingerprint says how many processes it left out even when it left out none.
#[test]
fn the_fingerprint_says_it_left_out_no_process() {
    let desktop = Desktop::new("fingerprint_none_left_out");

    let out = desktop.run(&[]);

    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.lines().any(|l| l
            == format!(
                "desktop-fingerprint: left out 0 processes of the tests' runtime directories \
                 under {TEST_RUNTIMES}/"
            )),
        "{stderr}"
    );
}

/// Tests' runtime directories that are relative, or the root, fail the run: no fingerprint
/// is made with a guard that leaves out what it should not.
#[test]
fn the_tests_runtime_directories_must_be_absolute_and_not_the_root() {
    let desktop = Desktop::new("fingerprint_bad_test_runtimes");

    for dir in ["target", "", "/", "//", "/home/.."] {
        let out = desktop.run_as_is(&["--test-runtimes", dir]);

        assert_eq!(out.status.code(), Some(2), "{dir}: {out:?}");
        assert!(out.stdout.is_empty(), "{dir}: {out:?}");
    }
}
