// SPDX-License-Identifier: GPL-3.0-or-later
//! An isolated home for the processes a test starts.
//!
//! HOME and every XDG base directory (config, data, cache, state, runtime) are fresh
//! directories under one root in `target/`, and the session and system bus addresses point
//! into the runtime directory, so that what a test starts (a host compositor, fcitx5,
//! gtk4-demo) neither reads nor writes the user's files, sockets or buses.

use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const BUS_VAR: &str = "DBUS_SESSION_BUS_ADDRESS";
const SYSTEM_BUS_VAR: &str = "DBUS_SYSTEM_BUS_ADDRESS";
/// The system bus's socket in the runtime directory.
const SYSTEM_BUS_SOCKET: &str = "system_bus_socket";
/// PipeWire's socket in the runtime directory (its `core.name`).
const PIPEWIRE_SOCKET: &str = "pipewire-0";
/// The variables that name a PipeWire socket, the directory of PipeWire's sockets or the
/// directory of its clients' configuration.
const PIPEWIRE_VARS: [&str; 3] = [
    "PIPEWIRE_REMOTE",
    "PIPEWIRE_RUNTIME_DIR",
    "PIPEWIRE_CONFIG_DIR",
];
/// Where the tests' sandboxes are made ([`Sandbox::for_test`]), from kokewm-core's manifest
/// directory: the workspace's `target/sb`.
const TEST_SANDBOXES: &str = "../../target/sb";
/// The X displays of the tests are numbered from here (M2 plan, 6.5); the desktop's are
/// below.
const FIRST_TEST_X_DISPLAY: u32 = 90;

/// A directory of a [`Sandbox`]: HOME or an XDG base directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxDir {
    /// `HOME`.
    Home,
    /// `XDG_CONFIG_HOME`.
    Config,
    /// `XDG_DATA_HOME`.
    Data,
    /// `XDG_CACHE_HOME`.
    Cache,
    /// `XDG_STATE_HOME`.
    State,
    /// `XDG_RUNTIME_DIR`, where the sandbox's sockets and its session bus live.
    Runtime,
}

impl SandboxDir {
    /// Every directory of a sandbox.
    pub const ALL: [Self; 6] = [
        Self::Home,
        Self::Config,
        Self::Data,
        Self::Cache,
        Self::State,
        Self::Runtime,
    ];

    /// The variable that points at the directory.
    pub fn var(self) -> &'static str {
        match self {
            Self::Home => "HOME",
            Self::Config => "XDG_CONFIG_HOME",
            Self::Data => "XDG_DATA_HOME",
            Self::Cache => "XDG_CACHE_HOME",
            Self::State => "XDG_STATE_HOME",
            Self::Runtime => "XDG_RUNTIME_DIR",
        }
    }

    /// The directory's name under the sandbox's root. `run` is short, for `sun_path`.
    fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Config => "config",
            Self::Data => "data",
            Self::Cache => "cache",
            Self::State => "state",
            Self::Runtime => "run",
        }
    }
}

/// Why a sandbox could not be made, or a command would leave it.
#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    /// A directory could not be created (the root among them when it exists already).
    #[error("cannot create the sandbox directory {}: {source}", path.display())]
    Create {
        /// The directory.
        path: PathBuf,
        /// What creating it reported.
        #[source]
        source: io::Error,
    },
    /// A command does not point `var` into the sandbox, or points it at a display or a
    /// connection outside it.
    #[error("{var} of the command is {value:?}, not inside the sandbox {}", root.display())]
    Escapes {
        /// The variable.
        var: &'static str,
        /// Its value in the command, `None` when the command does not set it.
        value: Option<OsString>,
        /// The sandbox's root.
        root: PathBuf,
    },
}

/// HOME, the XDG base directories and the session and system bus addresses of the
/// processes a test starts, all under one root that the sandbox creates and removes when
/// dropped.
///
/// The sandbox does not start a bus; a harness that needs one starts it at
/// [`Sandbox::bus_address`] or [`Sandbox::system_bus_address`]. Until then the address is
/// dead, and a client that tries it fails instead of reaching the system's bus.
#[derive(Debug)]
pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// Creates `root` and the sandbox's directories in it, each with mode 0700.
    ///
    /// `root`'s parent must exist and `root` must not: the sandbox removes its root when
    /// dropped, so it never takes over a directory that it did not create.
    pub fn create(root: impl Into<PathBuf>) -> Result<Self, SandboxError> {
        let root = root.into();
        create_private_dir(&root)?;
        let root = root.canonicalize().map_err(|source| SandboxError::Create {
            path: root.clone(),
            source,
        })?;
        let sandbox = Self { root };
        for dir in SandboxDir::ALL {
            create_private_dir(&sandbox.dir(dir))?;
        }
        Ok(sandbox)
    }

    /// Creates a fresh sandbox for the test `name`: `target/sb/<name>-<pid>-<n>` in the
    /// workspace, `n` counting this process's sandboxes. The root is short, so that the
    /// sockets of its runtime directory fit a unix address (107 bytes) also from a worktree
    /// under `target/`; the daemons check that they do (`testkit::addresses`). A directory
    /// already at the root is what a dead process with this pid left, and is removed first.
    pub fn for_test(name: &str) -> Result<Self, SandboxError> {
        static ROOTS: AtomicU32 = AtomicU32::new(0);
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(TEST_SANDBOXES);
        fs::create_dir_all(&base).map_err(|source| SandboxError::Create {
            path: base.clone(),
            source,
        })?;
        let n = ROOTS.fetch_add(1, Ordering::Relaxed);
        Self::replacing(base.join(format!("{name}-{}-{n}", std::process::id())))
    }

    /// Creates a sandbox at `root`, removing first whatever is there: for a root that no
    /// live sandbox can hold, as [`Sandbox::for_test`]'s (a dead process's leftover).
    fn replacing(root: PathBuf) -> Result<Self, SandboxError> {
        let _ = fs::remove_dir_all(&root);
        Self::create(root)
    }

    /// The root (absolute, symbolic links resolved).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of `dir`.
    pub fn dir(&self, dir: SandboxDir) -> PathBuf {
        self.root.join(dir.name())
    }

    /// The session bus address of the sandbox: `unix:path=<runtime directory>/bus`.
    pub fn bus_address(&self) -> OsString {
        let mut address = OsString::from("unix:path=");
        address.push(self.dir(SandboxDir::Runtime).join("bus"));
        address
    }

    /// The system bus address of the sandbox: `unix:path=<runtime directory>/system_bus_socket`
    /// (a test that needs a system bus starts one there: `testkit::daemons`).
    pub fn system_bus_address(&self) -> OsString {
        let mut address = OsString::from("unix:path=");
        address.push(self.dir(SandboxDir::Runtime).join(SYSTEM_BUS_SOCKET));
        address
    }

    /// The socket of the sandbox's PipeWire: `<runtime directory>/pipewire-0` (a test that
    /// needs PipeWire starts one there: `testkit::daemons`).
    pub fn pipewire_remote(&self) -> PathBuf {
        self.dir(SandboxDir::Runtime).join(PIPEWIRE_SOCKET)
    }

    /// The environment of a process in the sandbox: HOME, the XDG base directories, the
    /// sandbox's session and system buses, and the test process's PATH.
    pub fn env(&self) -> Vec<(OsString, OsString)> {
        let dirs = SandboxDir::ALL
            .into_iter()
            .map(|dir| (dir.var().into(), self.dir(dir).into()));
        let path = std::env::var_os("PATH").map(|path| ("PATH".into(), path));
        dirs.chain([
            (BUS_VAR.into(), self.bus_address()),
            (SYSTEM_BUS_VAR.into(), self.system_bus_address()),
        ])
        .chain(path)
        .collect()
    }

    /// A command with a cleared environment plus [`Sandbox::env`].
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command.env_clear().envs(self.env());
        command
    }

    /// Checks that `command` runs in the sandbox. Call it before a test starts a service of
    /// the user's desktop (fcitx5, cliphist, gtk4-demo). The command must:
    /// - set HOME and every XDG base directory to a directory inside the sandbox, and the
    ///   session and system buses to the sandbox's ([`Sandbox::bus_address`],
    ///   [`Sandbox::system_bus_address`]: unset, a client falls back to the system's
    ///   system bus);
    /// - leave `WAYLAND_SOCKET` unset, and name in `WAYLAND_DISPLAY` (when set) a socket
    ///   inside the sandbox: a relative name, which resolves in its `XDG_RUNTIME_DIR`, or
    ///   an absolute path in the sandbox;
    /// - leave `DISPLAY` unset or name a local X display of the tests, `:N` with N from 90;
    /// - when it names PipeWire's socket, runtime directory or configuration directory
    ///   (`PIPEWIRE_REMOTE`, `PIPEWIRE_RUNTIME_DIR`, `PIPEWIRE_CONFIG_DIR`), name them inside
    ///   the sandbox (m3-plan 3 の 47).
    ///
    /// The directories and the `WAYLAND_DISPLAY` socket must not be reached through a
    /// symbolic link. The check looks at the files as they are when it is called: it
    /// guards against a mistake in a test's setup, not against a process that races it.
    ///
    /// Only the variables that the command sets are visible to the check, not whether it
    /// clears the rest: `Command::new(..).envs(sandbox.env())` passes, and its child inherits
    /// the test process's `WAYLAND_SOCKET`, `WAYLAND_DISPLAY` or `PIPEWIRE_REMOTE` (a
    /// `cargo test` outside the gates has them). Start from [`Sandbox::command`], which
    /// clears the rest.
    pub fn check(&self, command: &Command) -> Result<(), SandboxError> {
        let value = |var: &str| {
            command
                .get_envs()
                .find(|(key, _)| *key == var)
                .and_then(|(_, value)| value.map(OsStr::to_owned))
        };
        for dir in SandboxDir::ALL {
            let value = value(dir.var());
            if !value
                .as_deref()
                .is_some_and(|v| self.contains(Path::new(v)))
            {
                return Err(self.escapes(dir.var(), value));
            }
        }
        let bus = value(BUS_VAR);
        if bus.as_deref() != Some(self.bus_address().as_os_str()) {
            return Err(self.escapes(BUS_VAR, bus));
        }
        let system = value(SYSTEM_BUS_VAR);
        if system.as_deref() != Some(self.system_bus_address().as_os_str()) {
            return Err(self.escapes(SYSTEM_BUS_VAR, system));
        }
        for var in PIPEWIRE_VARS {
            if let Some(path) = value(var)
                && !self.contains(Path::new(&path))
            {
                return Err(self.escapes(var, Some(path)));
            }
        }
        // A Wayland connection handed down as a descriptor leads to the parent's compositor.
        if let Some(socket) = value("WAYLAND_SOCKET") {
            return Err(self.escapes("WAYLAND_SOCKET", Some(socket)));
        }
        let runtime = value(SandboxDir::Runtime.var()).unwrap_or_default();
        if let Some(display) = value("WAYLAND_DISPLAY")
            && !self.contains(&Path::new(&runtime).join(&display))
        {
            return Err(self.escapes("WAYLAND_DISPLAY", Some(display)));
        }
        if let Some(display) = value("DISPLAY")
            && !is_test_x_display(&display)
        {
            return Err(self.escapes("DISPLAY", Some(display)));
        }
        Ok(())
    }

    /// Whether `path` names the root or something under it, without `..` and without a
    /// symbolic link under the root, which could lead out (the sandbox creates none, but a
    /// test or a program in the sandbox can). The part of `path` that does not exist yet is
    /// accepted.
    pub(crate) fn contains(&self, path: &Path) -> bool {
        let Ok(rest) = path.strip_prefix(&self.root) else {
            return false;
        };
        let mut prefix = self.root.clone();
        let mut exists = true;
        for component in rest.components() {
            let Component::Normal(name) = component else {
                return false;
            };
            if !exists {
                continue;
            }
            prefix.push(name);
            match fs::symlink_metadata(&prefix) {
                Ok(meta) if meta.is_symlink() => return false,
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => exists = false,
                Err(_) => return false,
            }
        }
        true
    }

    fn escapes(&self, var: &'static str, value: Option<OsString>) -> SandboxError {
        SandboxError::Escapes {
            var,
            value,
            root: self.root.clone(),
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Whether `display` names a local X display of the tests: `:N` with N from
/// [`FIRST_TEST_X_DISPLAY`].
fn is_test_x_display(display: &OsStr) -> bool {
    display
        .to_str()
        .and_then(|d| d.strip_prefix(':'))
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| n >= FIRST_TEST_X_DISPLAY)
}

fn create_private_dir(path: &Path) -> Result<(), SandboxError> {
    DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|source| SandboxError::Create {
            path: path.to_owned(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    static ROOTS: AtomicU32 = AtomicU32::new(0);

    /// A fresh root path under the workspace's `target/`, not created yet.
    fn new_root(test: &str) -> PathBuf {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/testkit-sandbox");
        fs::create_dir_all(&base).unwrap();
        let n = ROOTS.fetch_add(1, Ordering::Relaxed);
        let root = base.join(format!("{test}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn get(env: &[(OsString, OsString)], name: &str) -> Option<OsString> {
        env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }

    /// A test's sandbox is `target/sb/<name>-<pid>-<n>` of the workspace: short, and fresh
    /// for each call.
    #[test]
    fn a_tests_sandbox_is_fresh_and_short_under_the_workspaces_target() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/sb");

        let first = Sandbox::for_test("fresh").expect("a sandbox");
        let second = Sandbox::for_test("fresh").expect("another sandbox");

        let base = base.canonicalize().unwrap();
        assert_ne!(first.root(), second.root());
        for sandbox in [&first, &second] {
            assert_eq!(sandbox.root().parent(), Some(base.as_path()));
            let name = sandbox.root().file_name().unwrap().to_str().unwrap();
            let rest = name
                .strip_prefix(&format!("fresh-{}-", std::process::id()))
                .unwrap_or_else(|| panic!("{name}"));
            assert!(rest.parse::<u32>().is_ok(), "{name}");
            assert!(sandbox.dir(SandboxDir::Runtime).is_dir());
        }
    }

    /// A root that a dead process with this pid left is taken over (CP-M5a-1 C1-3: at a path
    /// of the test's own, so that the tests alongside, which take sandboxes of
    /// [`Sandbox::for_test`] too, cannot hold it): what is there is removed and a fresh
    /// sandbox is made in its place.
    #[test]
    fn a_tests_sandbox_replaces_what_a_dead_process_left() {
        let root = new_root("stale");
        fs::create_dir_all(root.join("home/deeper")).unwrap();
        fs::write(root.join("left"), "").unwrap();
        fs::write(root.join("home/deeper/left"), "").unwrap();

        let sandbox = Sandbox::replacing(root.clone()).expect("a sandbox over a leftover");

        assert_eq!(sandbox.root(), root.canonicalize().unwrap());
        assert!(!root.join("left").exists(), "the leftover's files are gone");
        assert!(!root.join("home/deeper").exists(), "{}", root.display());
        for dir in SandboxDir::ALL {
            assert!(sandbox.dir(dir).is_dir(), "{dir:?}");
        }
    }

    #[test]
    fn create_makes_private_directories_and_drop_removes_them() {
        let root = new_root("create");
        let sandbox = Sandbox::create(&root).expect("a sandbox");
        let root = sandbox.root().to_owned();

        for dir in SandboxDir::ALL {
            let path = sandbox.dir(dir);
            assert!(path.starts_with(&root), "{dir:?}: {}", path.display());
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{dir:?}");
        }
        drop(sandbox);
        assert!(!root.exists(), "the sandbox is removed");
    }

    /// The sandbox removes its root when dropped, so it never takes over a directory that
    /// exists already.
    #[test]
    fn create_refuses_an_existing_directory_and_leaves_it_alone() {
        let root = new_root("existing");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("keep"), "user data").unwrap();

        let refused = Sandbox::create(&root);

        assert!(
            matches!(refused, Err(SandboxError::Create { .. })),
            "{refused:?}"
        );
        assert_eq!(fs::read_to_string(root.join("keep")).unwrap(), "user data");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn env_points_every_directory_and_the_bus_into_the_sandbox() {
        let sandbox = Sandbox::create(new_root("env")).expect("a sandbox");
        let env = sandbox.env();

        for dir in SandboxDir::ALL {
            assert_eq!(
                get(&env, dir.var()),
                Some(sandbox.dir(dir).into()),
                "{dir:?}"
            );
        }
        let mut bus = OsString::from("unix:path=");
        bus.push(sandbox.dir(SandboxDir::Runtime).join("bus"));
        assert_eq!(sandbox.bus_address(), bus);
        assert_eq!(get(&env, "DBUS_SESSION_BUS_ADDRESS"), Some(bus));
        assert_eq!(get(&env, "PATH"), std::env::var_os("PATH"));
    }

    /// m3-plan Z8: a child always names the sandbox's system bus, so that it never falls
    /// back to the system's (`/run/dbus/system_bus_socket`). Until a test starts a system
    /// bus there (`testkit::daemons`), the address is dead: nothing listens on it.
    #[test]
    fn env_names_the_sandboxs_system_bus_which_is_dead_until_one_is_started() {
        let sandbox = Sandbox::create(new_root("env-system")).expect("a sandbox");

        let env = sandbox.env();
        let out = sandbox.command("env").output().expect("env runs");

        assert_eq!(
            get(&env, "DBUS_SYSTEM_BUS_ADDRESS"),
            Some(sandbox.system_bus_address())
        );
        let mut line = OsString::from("DBUS_SYSTEM_BUS_ADDRESS=");
        line.push(sandbox.system_bus_address());
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.lines().any(|l| OsStr::new(l) == line), "{stdout}");
        assert!(
            !sandbox
                .dir(SandboxDir::Runtime)
                .join("system_bus_socket")
                .exists(),
            "nothing listens on the sandbox's system bus before a test starts one"
        );
    }

    /// A process started with `command` sees the sandbox's variables and nothing of the
    /// test process's environment.
    #[test]
    fn a_command_sees_only_the_sandbox_environment() {
        let sandbox = Sandbox::create(new_root("command")).expect("a sandbox");

        let out = sandbox.command("env").output().expect("env runs");

        assert!(out.status.success(), "{out:?}");
        let mut seen: Vec<String> = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|l| l.split_once('=').unwrap().0.to_owned())
            .collect();
        seen.sort();
        let mut expected: Vec<String> = sandbox
            .env()
            .into_iter()
            .map(|(k, _)| k.into_string().unwrap())
            .collect();
        expected.sort();
        assert_eq!(seen, expected);
    }

    #[test]
    fn check_accepts_a_sandbox_command() {
        let sandbox = Sandbox::create(new_root("check-ok")).expect("a sandbox");
        let mut command = sandbox.command("true");
        let config = sandbox.dir(SandboxDir::Config).join("fcitx5");
        command.env("XDG_CONFIG_HOME", &config);

        assert!(
            sandbox.check(&command).is_ok(),
            "{:?}",
            sandbox.check(&command)
        );
    }

    #[test]
    fn check_refuses_a_command_that_reaches_outside() {
        let sandbox = Sandbox::create(new_root("check-escape")).expect("a sandbox");
        let outside = sandbox.root().join("../elsewhere");
        // Each variable set to a value outside the sandbox, or removed (`None`).
        let cases = [
            ("HOME", Some(OsString::from("/home/someone"))),
            ("XDG_DATA_HOME", None),
            ("XDG_STATE_HOME", Some("state".into())),
            ("XDG_CACHE_HOME", Some(outside.into())),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                Some("unix:path=/run/user/0/bus".into()),
            ),
            // Unset, a client falls back to the system's system bus.
            ("DBUS_SYSTEM_BUS_ADDRESS", None),
        ];
        for (var, value) in cases {
            let mut command = sandbox.command("true");
            match value {
                Some(value) => command.env(var, value),
                None => command.env_remove(var),
            };
            let checked = sandbox.check(&command);
            assert!(
                matches!(checked, Err(SandboxError::Escapes { var: v, .. }) if v == var),
                "{var}: {checked:?}"
            );
        }
        let bare = Command::new("true");
        assert!(
            sandbox.check(&bare).is_err(),
            "a command that sets no XDG directory"
        );
    }

    /// `check` of a sandbox command with `var` set to `value`.
    fn check_with(sandbox: &Sandbox, var: &str, value: &OsStr) -> Result<(), SandboxError> {
        let mut command = sandbox.command("true");
        command.env(var, value);
        sandbox.check(&command)
    }

    /// Whether `check` refuses a sandbox command with `var` set to `value`, naming `var`.
    fn refuses(sandbox: &Sandbox, var: &str, value: &OsStr) -> bool {
        matches!(check_with(sandbox, var, value), Err(SandboxError::Escapes { var: v, .. }) if v == var)
    }

    /// A Wayland connection handed down as a file descriptor leads to whatever compositor
    /// the parent holds.
    #[test]
    fn check_refuses_any_wayland_socket() {
        let sandbox = Sandbox::create(new_root("check-wl-socket")).expect("a sandbox");

        assert!(refuses(&sandbox, "WAYLAND_SOCKET", OsStr::new("3")));
    }

    /// A relative `WAYLAND_DISPLAY` names a socket in the command's runtime directory; an
    /// absolute one, or one that climbs out with `..`, may name the desktop's.
    #[test]
    fn check_refuses_a_wayland_display_outside_the_sandbox() {
        let sandbox = Sandbox::create(new_root("check-wl-display")).expect("a sandbox");
        let runtime = sandbox.dir(SandboxDir::Runtime);

        for display in [
            "/run/user/1000/wayland-1",
            "../../../../run/user/1000/wayland-1",
        ] {
            assert!(
                refuses(&sandbox, "WAYLAND_DISPLAY", OsStr::new(display)),
                "{display}"
            );
        }
        for display in [
            OsStr::new("wayland-1"),
            runtime.join("wayland-1").as_os_str(),
        ] {
            let checked = check_with(&sandbox, "WAYLAND_DISPLAY", display);
            assert!(checked.is_ok(), "{display:?}: {checked:?}");
        }
    }

    /// A path under the root that passes through a symbolic link may lead anywhere: a
    /// directory link, a path behind it that does not exist yet, and a Wayland socket link
    /// are refused (a test or a program in the sandbox can make links there). A `..` after
    /// a part that does not exist yet is refused as well.
    #[test]
    fn check_refuses_a_path_through_a_symbolic_link() {
        let sandbox = Sandbox::create(new_root("check-link")).expect("a sandbox");
        let outside = new_root("check-link-outside");
        fs::create_dir(&outside).unwrap();
        let link = sandbox.dir(SandboxDir::Config).join("escape");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        std::os::unix::fs::symlink(
            outside.join("wayland-0"),
            sandbox.dir(SandboxDir::Runtime).join("wayland-9"),
        )
        .unwrap();

        let refused = [
            ("XDG_CONFIG_HOME", link.clone().into_os_string()),
            ("HOME", link.join("fcitx5").into_os_string()),
            ("WAYLAND_DISPLAY", OsString::from("wayland-9")),
            (
                "XDG_DATA_HOME",
                sandbox
                    .dir(SandboxDir::Data)
                    .join("missing/../../..")
                    .into_os_string(),
            ),
        ]
        .map(|(var, value)| (var, refuses(&sandbox, var, &value)));

        fs::remove_dir_all(&outside).unwrap();
        assert_eq!(
            refused,
            [
                ("XDG_CONFIG_HOME", true),
                ("HOME", true),
                ("WAYLAND_DISPLAY", true),
                ("XDG_DATA_HOME", true),
            ]
        );
    }

    /// m3-plan 3 の 47: a command is given the sandbox's system bus, at
    /// [`Sandbox::system_bus_address`], and when it is given a PipeWire, the sandbox's:
    /// PipeWire's remote, runtime directory and clients' configuration directory inside the
    /// sandbox (not through a symbolic link). Left unset, PipeWire's are not checked: a test
    /// that starts none gives none.
    #[test]
    fn check_refuses_a_system_bus_or_a_pipewire_outside_the_sandbox() {
        let sandbox = Sandbox::create(new_root("check-system-pipewire")).expect("a sandbox");
        let runtime = sandbox.dir(SandboxDir::Runtime);
        let outside = new_root("check-system-pipewire-outside");
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, runtime.join("pw-link")).unwrap();

        for (var, value) in [
            (
                "DBUS_SYSTEM_BUS_ADDRESS",
                OsString::from("unix:path=/run/dbus/system_bus_socket"),
            ),
            ("DBUS_SYSTEM_BUS_ADDRESS", sandbox.bus_address()),
            (
                "PIPEWIRE_REMOTE",
                OsString::from("/run/user/1000/pipewire-0"),
            ),
            ("PIPEWIRE_REMOTE", OsString::from("pipewire-0")),
            (
                "PIPEWIRE_REMOTE",
                runtime.join("pw-link/pipewire-0").into_os_string(),
            ),
            ("PIPEWIRE_RUNTIME_DIR", OsString::from("/run/user/1000")),
            // The clients' configuration: the user's would load what the sandbox's leaves
            // out (module-rt asks RTKit on the system bus).
            ("PIPEWIRE_CONFIG_DIR", outside.clone().into_os_string()),
            ("PIPEWIRE_CONFIG_DIR", OsString::from("pipewire")),
            (
                "PIPEWIRE_CONFIG_DIR",
                runtime.join("pw-link").into_os_string(),
            ),
        ] {
            assert!(refuses(&sandbox, var, &value), "{var}={value:?}");
        }
        for (var, value) in [
            ("DBUS_SYSTEM_BUS_ADDRESS", sandbox.system_bus_address()),
            (
                "PIPEWIRE_REMOTE",
                sandbox.pipewire_remote().into_os_string(),
            ),
            ("PIPEWIRE_RUNTIME_DIR", runtime.clone().into_os_string()),
            (
                "PIPEWIRE_CONFIG_DIR",
                sandbox
                    .dir(SandboxDir::Config)
                    .join("pipewire-test")
                    .into_os_string(),
            ),
        ] {
            let checked = check_with(&sandbox, var, &value);
            assert!(checked.is_ok(), "{var}={value:?}: {checked:?}");
        }
        fs::remove_dir_all(&outside).unwrap();
        let mut system = OsString::from("unix:path=");
        system.push(runtime.join("system_bus_socket"));
        assert_eq!(sandbox.system_bus_address(), system);
        assert_eq!(sandbox.pipewire_remote(), runtime.join("pipewire-0"));
    }

    /// The desktop's X server (`:0`, Xwayland's `:1`) and any remote display are refused;
    /// the tests' own X displays are numbered from 90 (M2 plan, 6.5).
    #[test]
    fn check_refuses_an_x_display_below_the_test_range() {
        let sandbox = Sandbox::create(new_root("check-x-display")).expect("a sandbox");

        for display in [":0", ":1", ":89", ":0.0", "localhost:90", "unix:90", ""] {
            assert!(
                refuses(&sandbox, "DISPLAY", OsStr::new(display)),
                "{display:?}"
            );
        }
        for display in [":90", ":123"] {
            let checked = check_with(&sandbox, "DISPLAY", OsStr::new(display));
            assert!(checked.is_ok(), "{display}: {checked:?}");
        }
    }
}
