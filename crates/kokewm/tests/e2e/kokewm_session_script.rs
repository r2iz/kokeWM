// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/kokewm-session.sh`, the launcher GDM's kokeWM entry runs (J-5225,
//! `docs/daily-use.md`), driven from tests as it is installed: in a version directory of a
//! prefix of the test's own, run through the prefix's `current` link, with a stand-in
//! kokewm (which answers `--check-config` and `--vulkan-driver`, runs the command after its
//! reaper's flag as kokewm does, and records each start), a stand-in `systemctl` whose
//! environment is a file of the test's, and a home in the test's artifacts. Nothing here
//! starts kokewm, reads the host's GPU or reaches the user's session.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use kokewm_core::testkit::sandbox::{Sandbox, SandboxDir};

use crate::artifacts::Artifacts;
use crate::deadline::Deadline;
use crate::install_session_script::{PORTAL_OWN_DIRS_VAR, fixture_command, portal_own_dirs};

/// The launcher, from the workspace root, and where the installer puts it.
const LAUNCHER: &str = "scripts/kokewm-session.sh";
const INSTALLED_LAUNCHER: &str = "bin/kokewm-session";
/// The version the test installs by hand, as the installer names it (its build ID).
const VERSION: &str = "0123456789ab-e3b0c44298fc-e3b0c44298fc";
/// The variables kokewm imports into the user's service managers (`app::launch`'s
/// `SESSION_KEYS`), which the launcher puts back after a kokewm that did not.
const LAUNCH_SOURCE: &str = "crates/kokewm-core/src/app/launch.rs";
/// The stand-in's `kokewm --vulkan-driver` unless a test says otherwise: the user's Arc
/// machine's (ANV for i915).
const ARC_DRIVER: &str =
    "intel_icd.json for i915 (renderD128)\n/usr/share/vulkan/icd.d/intel_icd.json\n";
/// An AMD machine's (RADV for amdgpu).
const AMD_DRIVER: &str =
    "radeon_icd.json for amdgpu (renderD128)\n/usr/share/vulkan/icd.d/radeon_icd.json\n";
/// How many session logs the launcher keeps.
const LOGS_KEPT: usize = 10;
/// A user's portals' configuration that lacks nothing.
const PORTALS_CONF: &str = "[preferred]\ndefault=kde\n\
    org.freedesktop.impl.portal.GlobalShortcuts=kokewm\n\
    org.freedesktop.impl.portal.RemoteDesktop=gnome\n\
    org.freedesktop.impl.portal.InputCapture=gnome\n\
    org.freedesktop.impl.portal.Clipboard=gnome\n";
/// A value of the launcher's environment that no log may carry.
const PRIVATE: &str = "a-private-value-7f3c";

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output(command: &mut Command) -> Output {
    command
        .output()
        .unwrap_or_else(|e| panic!("cannot run {command:?}: {e}"))
}

fn write(path: &Path, contents: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// An installed version of kokeWM in a prefix of the test's own, as GDM finds it: the
/// launcher and a stand-in kokewm in `versions/<VERSION>/bin/`, its data and library
/// directories (the policy host's `BUILD` naming the version, as the installer's), and
/// `current` pointing at it; stand-ins first in `PATH`; the user's home and runtime directory
/// and the system's XDG directories (xdg-desktop-portal's own two too) in the test's
/// artifacts.
struct Installed {
    artifacts: Artifacts,
    prefix: PathBuf,
    root: PathBuf,
    bin: PathBuf,
    home: PathBuf,
    runtime: PathBuf,
    /// The launcher's `XDG_CONFIG_DIRS`.
    config_dirs: PathBuf,
    /// The launcher's `XDG_DATA_DIRS`, as the XDG default's two.
    data_dirs: [PathBuf; 2],
    /// xdg-desktop-portal's own two directories as the launcher gets them.
    portal_own_dirs: [PathBuf; 2],
}

impl Installed {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let prefix = artifacts.path("prefix");
        let root = prefix.join("versions").join(VERSION);
        let launcher = fs::read_to_string(workspace().join(LAUNCHER)).expect("the launcher");
        write(&root.join(INSTALLED_LAUNCHER), &launcher, 0o755);
        write(&root.join("BUILD"), &format!("{VERSION}\n"), 0o644);
        write(
            &root.join("share/kokewm/skel/config.toml"),
            "#[power]\n",
            0o644,
        );
        write(
            &root.join("lib/kokewm/policy/Koke.Policy.Launcher.dll"),
            "",
            0o644,
        );
        write(
            &root.join("lib/kokewm/policy/BUILD"),
            &format!("{VERSION}\n"),
            0o644,
        );
        symlink(Path::new("versions").join(VERSION), prefix.join("current")).unwrap();
        let installed = Self {
            bin: artifacts.path("bin"),
            home: artifacts.path("home"),
            runtime: artifacts.path("runtime"),
            config_dirs: artifacts.path("system/etc/xdg"),
            data_dirs: [
                artifacts.path("system/usr/local/share"),
                artifacts.path("system/usr/share"),
            ],
            portal_own_dirs: portal_own_dirs(&artifacts),
            artifacts,
            prefix,
            root,
        };
        fs::create_dir_all(&installed.runtime).unwrap();
        fs::set_permissions(&installed.runtime, fs::Permissions::from_mode(0o700)).unwrap();
        installed.subject();
        installed.manager("");
        installed
    }

    fn file(&self, name: &str) -> PathBuf {
        self.artifacts.path(name)
    }

    /// The stand-in kokewm: `--vulkan-driver` notes that it was asked and answers with the
    /// file `vulkan-driver` (nothing without one) before any start is recorded, as the
    /// query starts nothing; `--check-config` answers as kokewm does for a usable
    /// configuration; the reaper's flag writes a report of one leftover (and, as kokewm's
    /// reaper, ends with 1 when it cannot) and runs the command; the session records its argv (NUL-separated), environment and ignored
    /// signals (`SigIgn`), writes a log
    /// line on its standard error, and then does what the file `behaviour` says: `exit N`,
    /// `crash` (imports the session's variables into the stand-in manager and ends as a
    /// SIGSEGV would), or `wait` (until a TERM, which it notes).
    fn subject(&self) {
        let started = self.file("started.log");
        write(
            &self.root.join("bin/kokewm"),
            &format!(
                "#!/bin/bash\n# not kokewm, built as {VERSION}\n\
                 if [[ $1 == --vulkan-driver ]]; then echo \"$*\" >>'{asked}'; \
                 cat '{driver}' 2>/dev/null; exit 0; fi\n\
                 echo \"$0 $*\" >>'{started}'\n\
                 if [[ $1 == --check-config ]]; then echo \"kokewm: $3/config.toml: ok\"; exit 0; fi\n\
                 if [[ $1 == --reap-leftovers ]]; then echo 'pid=4242: TERM' >\"$2\" || exit 1; shift 3; exec \"$@\"; fi\n\
                 printf '%s\\0' \"$@\" >'{argv}'\n\
                 env | sort >'{env}'\n\
                 sed -n 's/^SigIgn:[[:space:]]*//p' /proc/self/status >'{ignored}'\n\
                 echo '2026-11-06T12:00:00.000000Z  INFO kokewm starting build={VERSION}' >&2\n\
                 read -r what code <'{behaviour}'\n\
                 case $what in\n\
                 exit) exit \"$code\" ;;\n\
                 crash)\n\
                   printf '%s\\n' WAYLAND_DISPLAY=wayland-1 XDG_CURRENT_DESKTOP=kokeWM \
                 \"QT_IM_MODULES=\\$'wayland;fcitx'\" >'{manager}.new'\n\
                   grep -v -E '^(WAYLAND_DISPLAY|XDG_CURRENT_DESKTOP|QT_IM_MODULES)=' '{manager}' \
                 >>'{manager}.new'\n\
                   mv '{manager}.new' '{manager}'\n\
                   exit 139 ;;\n\
                 wait)\n\
                   trap 'echo TERM >>\"{waited}\"; exit 0' TERM\n\
                   : >'{waited}'\n\
                   while :; do sleep 0.05; done ;;\n\
                 esac\n",
                started = started.display(),
                asked = self.file("vulkan-driver-asked").display(),
                driver = self.file("vulkan-driver").display(),
                argv = self.file("argv").display(),
                env = self.file("subject-env.txt").display(),
                ignored = self.file("subject-sigign").display(),
                behaviour = self.file("behaviour").display(),
                manager = self.file("manager.env").display(),
                waited = self.file("waited").display(),
            ),
            0o755,
        );
        self.behave("exit 0");
        self.vulkan_driver(Some(ARC_DRIVER));
    }

    fn behave(&self, what: &str) {
        fs::write(self.file("behaviour"), format!("{what}\n")).unwrap();
    }

    /// What the stand-in's `--vulkan-driver` answers (`None`: nothing).
    fn vulkan_driver(&self, answer: Option<&str>) {
        let file = self.file("vulkan-driver");
        match answer {
            Some(answer) => fs::write(file, answer).unwrap(),
            None => fs::remove_file(file).unwrap(),
        }
    }

    /// Whether the launcher asked the stand-in for the Vulkan driver.
    fn vulkan_driver_asked(&self) -> bool {
        self.file("vulkan-driver-asked").exists()
    }

    /// The variables the stand-in session got, a line each.
    fn session_env(&self) -> String {
        fs::read_to_string(self.file("subject-env.txt")).expect("the session's environment")
    }

    /// The user's systemd manager, whose environment is the file `manager.env` (`text`
    /// now): `show-environment` prints it, `set-environment` and `unset-environment` change
    /// it, and every call is noted with each argument in brackets.
    fn manager(&self, text: &str) {
        let env = self.file("manager.env");
        fs::write(&env, text).unwrap();
        write(
            &self.bin.join("systemctl"),
            &format!(
                "#!/bin/bash\nprintf '[%s]' \"$@\" >>'{calls}'\necho >>'{calls}'\n\
                 env='{env}'\n[[ $1 == --user ]] || exit 1\n\
                 case $2 in\n\
                 show-environment) cat \"$env\" ;;\n\
                 unset-environment) shift 2; for key; do grep -v \"^$key=\" \"$env\" >\"$env.new\"; \
                 mv \"$env.new\" \"$env\"; done ;;\n\
                 set-environment) shift 2; for pair; do key=${{pair%%=*}}; \
                 grep -v \"^$key=\" \"$env\" >\"$env.new\"; echo \"$pair\" >>\"$env.new\"; \
                 mv \"$env.new\" \"$env\"; done ;;\n\
                 *) exit 1 ;;\n\
                 esac\n",
                calls = self.file("systemctl-calls").display(),
                env = env.display(),
            ),
            0o755,
        );
    }

    fn manager_calls(&self) -> Vec<String> {
        fs::read_to_string(self.file("systemctl-calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The launcher as GDM runs it, through the prefix's `current` link, with none of the
    /// test's variables but [`fixture_command`]'s (none of a desktop's or of the user's XDG
    /// directories, no `VK_DRIVER_FILES` of `scripts/check-gpu.sh`'s): the stand-ins first in
    /// `PATH`, the test's home, runtime and system XDG directories (xdg-desktop-portal's own
    /// two too), a GDM session's variables.
    fn command(&self, args: &[&str]) -> Command {
        let mut command =
            fixture_command(self.prefix.join("current").join(INSTALLED_LAUNCHER), &[]);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&path));
        command
            .args(args)
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_CONFIG_DIRS", &self.config_dirs)
            .env(
                "XDG_DATA_DIRS",
                std::env::join_paths(&self.data_dirs).unwrap(),
            )
            .env(
                PORTAL_OWN_DIRS_VAR,
                std::env::join_paths(&self.portal_own_dirs).unwrap(),
            )
            .env("XDG_SESSION_TYPE", "wayland")
            .env("XDG_CURRENT_DESKTOP", "kokeWM")
            .env("XDG_VTNR", "2")
            .env("KOKEWM_TEST_PRIVATE", PRIVATE)
            .current_dir(&self.home)
            .stdin(Stdio::null());
        command
    }

    /// The launcher with `args` and `vars` set: its exit code and output (also kept as the
    /// artifact `name`).
    fn run(&self, name: &str, args: &[&str], vars: &[(&str, &str)]) -> (Option<i32>, String) {
        fs::create_dir_all(&self.home).unwrap();
        let out = output(self.command(args).envs(vars.iter().copied()));
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        self.artifacts.write(
            name,
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        (out.status.code(), text)
    }

    fn logs_dir(&self) -> PathBuf {
        self.home.join(".local/state/kokewm/logs")
    }

    /// The session logs, oldest first.
    fn logs(&self) -> Vec<String> {
        let mut logs: Vec<String> = fs::read_dir(self.logs_dir())
            .map(|dir| {
                dir.map(|e| e.unwrap().file_name().into_string().unwrap())
                    .filter(|n| n.starts_with("session-") && n.ends_with(".log"))
                    .collect()
            })
            .unwrap_or_default();
        logs.sort();
        logs
    }

    /// The newest session log, as `latest.log` names it.
    fn latest(&self) -> String {
        let link = fs::read_link(self.logs_dir().join("latest.log")).expect("latest.log");
        fs::read_to_string(self.logs_dir().join(link)).expect("the latest log")
    }

    /// The argv the stand-in session got.
    fn session_argv(&self) -> Vec<String> {
        fs::read(self.file("argv"))
            .expect("the session's argv")
            .split(|&b| b == 0)
            .filter(|a| !a.is_empty())
            .map(|a| String::from_utf8(a.to_vec()).unwrap())
            .collect()
    }

    /// Every path under the home, with its size.
    fn home_files(&self) -> Vec<(PathBuf, u64)> {
        fn walk(dir: &Path, into: &mut Vec<(PathBuf, u64)>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                into.push((path.clone(), meta.len()));
                if meta.is_dir() {
                    walk(&path, into);
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.home, &mut files);
        files.sort();
        files
    }

    fn spawn(&self) -> Child {
        fs::create_dir_all(&self.home).unwrap();
        self.command(&[])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the launcher")
    }
}

/// kokewm takes `args` as a session's command line.
fn assert_kokewm_takes(args: &[String]) {
    let argv = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
    if let Err(e) = kokewm_core::app::LaunchConfig::parse(argv) {
        panic!("kokewm refuses {args:?}: {e}");
    }
}

/// The lines of `env` that name Vulkan drivers for the loader.
fn vulkan_drivers(env: &str) -> Vec<&str> {
    env.lines()
        .filter(|l| l.starts_with("VK_DRIVER_FILES=") || l.starts_with("VK_ICD_FILENAMES="))
        .collect()
}

/// Waits up to 10 s for `done`.
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let found = Deadline::after(Duration::from_secs(10))
        .poll(Duration::from_millis(20), || done().then_some(()));
    assert!(found.is_some(), "{what} within 10 s");
}

/// The print mode shows the session GDM would start and writes nothing: the installed
/// version's own kokewm (the `current` link resolved, so that a later install does not
/// change a running session), under its reaper, as the whole session on the TTY backend,
/// with the user's configuration, state and cache directories, the version's data and
/// library directories (its C# policy host), the census check, the desktop's variables
/// removed, the version's `bin/` first in `PATH`, the Vulkan driver kokewm names for its
/// GPU alone (here the Arc's ANV) and the choice by name, and logs at info into a session
/// log in the state directory.
#[test]
fn the_print_mode_shows_the_session_and_writes_nothing() {
    let installed = Installed::new("kokewm_session_print");
    let home = installed.home.display().to_string();
    let root = installed.root.display().to_string();

    let (code, text) = installed.run("print.txt", &["--print"], &[]);

    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("\nvulkan driver: intel_icd.json for i915 (renderD128)\ncommand: "),
        "{text}"
    );
    assert!(installed.vulkan_driver_asked(), "{text}");
    assert!(
        installed
            .home_files()
            .iter()
            .all(|(path, _)| path == &installed.home),
        "the print mode wrote {:?}",
        installed.home_files()
    );
    assert!(!installed.file("started.log").exists(), "it started kokewm");
    assert!(
        text.contains(&format!("version {VERSION} ({root})")),
        "{text}"
    );
    assert!(
        text.contains(&format!("log: {home}/.local/state/kokewm/logs/session-")),
        "{text}"
    );
    let command = text
        .lines()
        .find_map(|l| l.strip_prefix("command: "))
        .unwrap_or_else(|| panic!("no command: {text}"));
    let words: Vec<&str> = command.split_whitespace().collect();
    assert_eq!(words[0], format!("{root}/bin/kokewm"), "{command}");
    assert_eq!(words[1], "--reap-leftovers", "{command}");
    let session = format!(
        "{root}/bin/kokewm --backend tty --config-dir {home}/.config/kokewm --state-dir \
         {home}/.local/state/kokewm --cache-dir {home}/.cache/kokewm --data-dir \
         {root}/share/kokewm --lib-dir {root}/lib/kokewm --census-check"
    );
    assert!(command.ends_with(&session), "{command}");
    for word in [
        "-u WAYLAND_DISPLAY",
        "-u WAYLAND_SOCKET",
        "-u DISPLAY",
        "RUST_BACKTRACE=1",
        "NO_COLOR=1",
        "VK_LOADER_LAYERS_DISABLE=",
        "VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json",
        "KOKEWM_LOG=info",
        &format!("PATH={root}/bin:"),
    ] {
        assert!(command.contains(word), "{word}: {command}");
    }
    assert!(!command.contains("DBUS_SESSION_BUS_ADDRESS"), "{command}");
    assert!(!text.contains(PRIVATE), "{text}");
}

/// The user's base directories and log filter are taken as they are set, and the session
/// bus is the login's (`DBUS_SESSION_BUS_ADDRESS`, else the runtime directory's `bus`).
#[test]
fn the_print_mode_takes_the_users_directories_and_bus() {
    let installed = Installed::new("kokewm_session_print_xdg");
    let x = installed.file("x").display().to_string();
    let vars = [
        ("XDG_CONFIG_HOME", format!("{x}/config")),
        ("XDG_STATE_HOME", format!("{x}/state")),
        ("XDG_CACHE_HOME", format!("{x}/cache")),
        ("KOKEWM_LOG", "debug".to_owned()),
        (
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/run/user/1000/bus".to_owned(),
        ),
    ];
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();

    let (code, text) = installed.run("print.txt", &["--print"], &vars);

    assert_eq!(code, Some(0), "{text}");
    for word in [
        format!("--config-dir {x}/config/kokewm "),
        format!("--state-dir {x}/state/kokewm "),
        format!("--cache-dir {x}/cache/kokewm "),
        "KOKEWM_LOG=debug ".to_owned(),
        "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus ".to_owned(),
        format!("log: {x}/state/kokewm/logs/session-"),
    ] {
        assert!(text.contains(&word), "{word}: {text}");
    }
    let sandbox = Sandbox::for_test("daily").expect("a short runtime directory");
    let runtime = sandbox.dir(SandboxDir::Runtime);
    let _bus = UnixListener::bind(runtime.join("bus")).expect("the bus's stand-in socket");
    let runtime = runtime.display().to_string();
    let (_, text) = installed.run(
        "print-bus.txt",
        &["--print"],
        &[("XDG_RUNTIME_DIR", runtime.as_str())],
    );
    let bus = format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus ");
    assert!(text.contains(&bus), "{bus}: {text}");
}

/// The version is the build its policy host's `BUILD` names (a version of the installer's and
/// a package both have it; a package has no other), not the version directory's own `BUILD`:
/// here another build's, then none; without the policy host's, it is unknown.
#[test]
fn the_version_is_the_build_its_policy_host_names() {
    let installed = Installed::new("kokewm_session_version");
    let root = installed.root.display().to_string();
    let version = |name: &str| {
        let (code, text) = installed.run(name, &["--print"], &[]);
        assert_eq!(code, Some(0), "{text}");
        text.lines()
            .find(|l| l.starts_with("version "))
            .map(str::to_owned)
            .unwrap_or_else(|| panic!("no version line: {text}"))
    };

    write(&installed.root.join("BUILD"), "another-build\n", 0o644);
    assert_eq!(version("other.txt"), format!("version {VERSION} ({root})"));
    fs::remove_file(installed.root.join("BUILD")).unwrap();
    assert_eq!(version("none.txt"), format!("version {VERSION} ({root})"));
    fs::remove_file(installed.root.join("lib/kokewm/policy/BUILD")).unwrap();
    assert_eq!(version("unknown.txt"), format!("version unknown ({root})"));
}

/// The version's `bin/` goes first in `PATH` only when it is not an element of `PATH` already
/// (as it is, or with a `/` after it), compared element by element: a package's `/usr/bin` is
/// there already, and the user's order stays (no `PATH=` in the command, and the session gets
/// the launcher's `PATH` as it is). An element that only starts or ends as `bin/` does is
/// another directory.
#[test]
fn a_bin_already_in_path_is_not_put_first_again() {
    let installed = Installed::new("kokewm_session_path");
    let root = installed.root.display().to_string();
    let stand_ins = installed.bin.display().to_string();
    let system = std::env::var("PATH").unwrap_or_default();
    let mut wrong = Vec::new();
    for (case, path, put_first) in [
        ("middle", format!("{stand_ins}:{root}/bin:{system}"), false),
        ("slash", format!("{stand_ins}:{root}/bin/:{system}"), false),
        ("first", format!("{root}/bin:{stand_ins}:{system}"), false),
        ("last", format!("{stand_ins}:{system}:{root}/bin"), false),
        (
            "alike",
            format!("{stand_ins}:{root}/bin2:{root}/bin/x:{root}/bi:/x{root}/bin:{system}"),
            true,
        ),
        ("absent", format!("{stand_ins}:{system}"), true),
    ] {
        let (code, text) = installed.run(
            &format!("print-{case}.txt"),
            &["--print"],
            &[("PATH", path.as_str())],
        );

        let command = text
            .lines()
            .find_map(|l| l.strip_prefix("command: "))
            .unwrap_or_default();
        let set: Vec<&str> = command
            .split_whitespace()
            .filter(|w| w.starts_with("PATH="))
            .collect();
        let right = if put_first {
            set.len() == 1 && set[0].starts_with(&format!("PATH={root}/bin:{stand_ins}:"))
        } else {
            set.is_empty()
        };
        if code != Some(0) || !right {
            wrong.push(format!("{case}: {code:?} {set:?}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    let path = format!("{stand_ins}:{root}/bin/:{system}");
    let (code, text) = installed.run("run.txt", &[], &[("PATH", path.as_str())]);
    assert_eq!(code, Some(0), "{text}");
    let env = installed.session_env();
    assert!(
        env.lines().any(|l| l == format!("PATH={path}")),
        "PATH={path}: {env}"
    );
}

/// A session: kokewm gets the command line the print mode shows, which kokewm's own CLI
/// takes, with the environment it names; the launcher ends with kokewm's exit code; the
/// session log (mode 0600, in a directory of mode 0700) holds the launcher's lines, the
/// configuration check, kokewm's log and the reaper's report, and no value of the
/// launcher's environment; `latest.log` points at it.
#[test]
fn a_session_runs_kokewm_and_keeps_its_log() {
    let installed = Installed::new("kokewm_session_run");
    installed.behave("exit 3");
    let root = installed.root.display().to_string();

    let (code, text) = installed.run("run.txt", &[], &[]);

    assert_eq!(code, Some(3), "{text}");
    let argv = installed.session_argv();
    assert_eq!(argv[0], "--backend", "{argv:?}");
    assert_kokewm_takes(&argv);
    assert!(
        argv.windows(2)
            .any(|w| w[0] == "--lib-dir" && w[1] == format!("{root}/lib/kokewm")),
        "{argv:?}"
    );
    let env = installed.session_env();
    for var in [
        "KOKEWM_LOG=info".to_owned(),
        "NO_COLOR=1".to_owned(),
        "VK_LOADER_LAYERS_DISABLE=~implicit~".to_owned(),
        "VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json".to_owned(),
        format!("PATH={root}/bin:"),
    ] {
        assert!(env.lines().any(|l| l.starts_with(&var)), "{var}: {env}");
    }
    assert!(
        !env.lines().any(|l| l.starts_with("WAYLAND_DISPLAY=")),
        "{env}"
    );
    let started = fs::read_to_string(installed.file("started.log")).unwrap();
    let check = format!(
        "--check-config --config-dir {}/.config/kokewm",
        installed.home.display()
    );
    assert!(
        started.lines().next().unwrap().ends_with(&check),
        "{check}: {started}"
    );

    assert_eq!(installed.logs().len(), 1, "{:?}", installed.logs());
    let log_path = installed.logs_dir().join(&installed.logs()[0]);
    assert_eq!(mode(&installed.logs_dir()), 0o700);
    assert_eq!(mode(&log_path), 0o600);
    let log = installed.latest();
    installed.artifacts.write("session.log", &log);
    for line in [
        format!("kokewm-session: version {VERSION} ({root})"),
        "kokewm-session: session: XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=kokeWM XDG_VTNR=2"
            .to_owned(),
        "kokewm-session: vulkan driver: intel_icd.json for i915 (renderD128)\nkokewm-session: \
         command: "
            .to_owned(),
        "kokewm-session: check-config: kokewm: ".to_owned(),
        format!("INFO kokewm starting build={VERSION}"),
        "kokewm-session: kokewm exited with 3".to_owned(),
        "kokewm-session: leftover: pid=4242: TERM".to_owned(),
    ] {
        assert!(log.contains(&line), "{line}: {log}");
    }
    assert!(!log.contains(PRIVATE), "{log}");
    assert!(
        installed
            .manager_calls()
            .iter()
            .all(|c| c == "[--user][show-environment]"),
        "a clean end changes nothing: {:?}",
        installed.manager_calls()
    );
}

/// kokewm loads the Vulkan driver it names for the GPU its TTY backend opens, alone: an AMD
/// machine's RADV (a pinned ANV failed its instance with VK_ERROR_INCOMPATIBLE_DRIVER;
/// judgment-log 143.4); the log and the print mode name the choice.
#[test]
fn the_session_loads_the_vulkan_driver_kokewm_names_for_its_gpu() {
    let installed = Installed::new("kokewm_session_vulkan_amd");
    installed.vulkan_driver(Some(AMD_DRIVER));

    let (code, text) = installed.run("run.txt", &[], &[]);

    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        vulkan_drivers(&installed.session_env()),
        ["VK_DRIVER_FILES=/usr/share/vulkan/icd.d/radeon_icd.json"]
    );
    let line = "kokewm-session: vulkan driver: radeon_icd.json for amdgpu (renderD128)";
    let log = installed.latest();
    assert!(log.contains(line), "{log}");
    let (_, text) = installed.run("print.txt", &["--print"], &[]);
    assert!(
        text.contains("vulkan driver: radeon_icd.json for amdgpu (renderD128)\n"),
        "{text}"
    );
    assert!(
        text.contains(" VK_DRIVER_FILES=/usr/share/vulkan/icd.d/radeon_icd.json "),
        "{text}"
    );
}

/// When kokewm chooses no Vulkan driver (one it knows no driver for, a manifest that is not
/// installed) or does not answer, none is set and the loader loads every installed driver;
/// the log says why.
#[test]
fn a_vulkan_driver_left_to_the_loader_is_not_set() {
    let installed = Installed::new("kokewm_session_vulkan_loader");
    for (answer, why) in [
        (
            Some("left to the loader: no Vulkan driver is known for nouveau (renderD128)\n"),
            "left to the loader: no Vulkan driver is known for nouveau (renderD128)",
        ),
        (
            None,
            "left to the loader: kokewm --vulkan-driver did not answer",
        ),
    ] {
        installed.vulkan_driver(answer);

        let (code, text) = installed.run("run.txt", &[], &[]);

        assert_eq!(code, Some(0), "{text}");
        let env = installed.session_env();
        assert!(vulkan_drivers(&env).is_empty(), "{why}: {env}");
        assert!(
            env.lines()
                .any(|l| l == "VK_LOADER_LAYERS_DISABLE=~implicit~"),
            "{why}: {env}"
        );
        let line = format!("kokewm-session: vulkan driver: {why}\n");
        let log = installed.latest();
        assert!(log.contains(&line), "{line}: {log}");
    }
}

/// A `VK_DRIVER_FILES` or `VK_ICD_FILENAMES` of the session's own is kept as it is (the
/// loader takes `VK_DRIVER_FILES` first, so the launcher sets neither) and kokewm is not
/// asked; the log names the variable, not its value. An empty one counts as unset.
#[test]
fn a_vulkan_driver_the_environment_names_is_kept() {
    let installed = Installed::new("kokewm_session_vulkan_environment");
    let value = format!("/x/{PRIVATE}.json");
    for (var, other) in [
        ("VK_DRIVER_FILES", "VK_ICD_FILENAMES"),
        ("VK_ICD_FILENAMES", "VK_DRIVER_FILES"),
    ] {
        let (code, text) = installed.run("run.txt", &[], &[(var, &value)]);

        assert_eq!(code, Some(0), "{var}: {text}");
        let env = installed.session_env();
        assert!(
            env.lines().any(|l| l == format!("{var}={value}")),
            "{var}: {env}"
        );
        assert!(
            !env.lines().any(|l| l.starts_with(&format!("{other}="))),
            "{var}: {env}"
        );
        let line = format!("kokewm-session: vulkan driver: from the environment ({var})\n");
        let log = installed.latest();
        assert!(log.contains(&line), "{line}: {log}");
        assert!(!log.contains(PRIVATE), "{log}");
        let (_, text) = installed.run("print.txt", &["--print"], &[(var, &value)]);
        assert!(!text.contains(PRIVATE), "{text}");
        assert!(!text.contains("VK_DRIVER_FILES="), "{text}");
    }
    assert!(!installed.vulkan_driver_asked());

    let (code, text) = installed.run(
        "run.txt",
        &[],
        &[("VK_DRIVER_FILES", ""), ("VK_ICD_FILENAMES", "")],
    );

    assert_eq!(code, Some(0), "{text}");
    assert!(installed.vulkan_driver_asked());
    let env = installed.session_env();
    assert!(
        env.lines()
            .any(|l| l == "VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json"),
        "{env}"
    );
}

/// An empty `VK_DRIVER_FILES` or `VK_ICD_FILENAMES` of the session's counts as unset and
/// does not reach kokewm: the Vulkan loader reads an empty one as a list of no drivers
/// (`VK_DRIVER_FILES` before the other), and kokewm's instance then fails with
/// VK_ERROR_INCOMPATIBLE_DRIVER, which the launcher's choice exists to end (judgment-log
/// 143.4 and 143.7). The other one, kokewm's choice or the loader's is what kokewm gets.
#[test]
fn an_empty_vulkan_driver_variable_does_not_reach_kokewm() {
    let installed = Installed::new("kokewm_session_vulkan_empty");
    let value = format!("/x/{PRIVATE}.json");
    let nouveau = "left to the loader: no Vulkan driver is known for nouveau (renderD128)";
    for (vars, answer, drivers, why) in [
        (
            [
                ("VK_DRIVER_FILES", ""),
                ("VK_ICD_FILENAMES", value.as_str()),
            ],
            ARC_DRIVER,
            vec![format!("VK_ICD_FILENAMES={value}")],
            "from the environment (VK_ICD_FILENAMES)",
        ),
        (
            [
                ("VK_DRIVER_FILES", value.as_str()),
                ("VK_ICD_FILENAMES", ""),
            ],
            ARC_DRIVER,
            vec![format!("VK_DRIVER_FILES={value}")],
            "from the environment (VK_DRIVER_FILES)",
        ),
        (
            [("VK_DRIVER_FILES", ""), ("VK_ICD_FILENAMES", "")],
            "left to the loader: no Vulkan driver is known for nouveau (renderD128)\n",
            vec![],
            nouveau,
        ),
        (
            [("VK_DRIVER_FILES", ""), ("VK_ICD_FILENAMES", "")],
            AMD_DRIVER,
            vec!["VK_DRIVER_FILES=/usr/share/vulkan/icd.d/radeon_icd.json".to_owned()],
            "radeon_icd.json for amdgpu (renderD128)",
        ),
    ] {
        installed.vulkan_driver(Some(answer));

        let (code, text) = installed.run("run.txt", &[], &vars);

        assert_eq!(code, Some(0), "{why}: {text}");
        let env = installed.session_env();
        assert_eq!(vulkan_drivers(&env), drivers, "{why}");
        let line = format!("kokewm-session: vulkan driver: {why}\n");
        let log = installed.latest();
        assert!(log.contains(&line), "{line}: {log}");
    }
}

/// kokewm starts with the default handling of SIGINT and SIGQUIT, as a GDM session's
/// programs do: a background job of the launcher's bash would ignore both, and kokewm
/// passes the ignored SIGQUIT on to every program it starts (it resets SIGINT, SIGTERM and
/// SIGPIPE only), so that `Ctrl+\` would quit nothing in a terminal of the session.
#[test]
fn kokewm_starts_with_the_default_interrupt_and_quit() {
    let installed = Installed::new("kokewm_session_signals");

    let (code, text) = installed.run("run.txt", &[], &[]);

    assert_eq!(code, Some(0), "{text}");
    let ignored = fs::read_to_string(installed.file("subject-sigign")).expect("SigIgn");
    let ignored = u64::from_str_radix(ignored.trim(), 16).expect("a SigIgn mask");
    for (name, number) in [("SIGINT", 2), ("SIGQUIT", 3)] {
        assert_eq!(
            ignored & (1 << (number - 1)),
            0,
            "kokewm starts with {name} ignored: {ignored:#x}"
        );
    }
}

/// The logs rotate: each session's log is new, and the newest ten are kept.
#[test]
fn the_session_logs_keep_the_newest_ten() {
    let installed = Installed::new("kokewm_session_rotation");
    let old: Vec<String> = (0..12)
        .map(|n| format!("session-20200101-0000{n:02}-1.log"))
        .collect();
    for name in &old {
        write(&installed.logs_dir().join(name), "old\n", 0o600);
    }

    let (code, text) = installed.run("run.txt", &[], &[]);

    assert_eq!(code, Some(0), "{text}");
    let logs = installed.logs();
    assert_eq!(logs.len(), LOGS_KEPT, "{logs:?}");
    assert_eq!(
        logs[..LOGS_KEPT - 1],
        old[old.len() - (LOGS_KEPT - 1)..],
        "{logs:?}"
    );
    assert!(!old.contains(&logs[LOGS_KEPT - 1]), "{logs:?}");
    assert!(installed.latest().contains("kokewm exited with 0"));
}

/// A kokewm that crashed leaves the session's variables in the user's systemd manager: the
/// launcher puts each back as it was before the session (unset, or its earlier value,
/// systemd's quoting undone) and names the variables in the log, not their values.
#[test]
fn after_a_crash_the_imported_variables_are_put_back() {
    let installed = Installed::new("kokewm_session_crash");
    installed.manager(
        "HOME=/home/u\nXDG_CURRENT_DESKTOP=Wayfire:wlroots\nQT_IM_MODULES=$'fcitx;wayland'\n",
    );
    installed.behave("crash");

    let (code, text) = installed.run("run.txt", &[], &[]);

    assert_eq!(code, Some(139), "{text}");
    let calls = installed.manager_calls();
    for call in [
        "[--user][unset-environment][WAYLAND_DISPLAY]",
        "[--user][set-environment][XDG_CURRENT_DESKTOP=Wayfire:wlroots]",
        "[--user][set-environment][QT_IM_MODULES=fcitx;wayland]",
    ] {
        assert!(calls.iter().any(|c| c == call), "{call}: {calls:?}");
    }
    let env = fs::read_to_string(installed.file("manager.env")).unwrap();
    assert!(!env.contains("WAYLAND_DISPLAY"), "{env}");
    let log = installed.latest();
    assert!(
        log.contains("kokewm-session: kokewm exited with 139"),
        "{log}"
    );
    assert!(
        log.contains("put back in the systemd user manager: QT_IM_MODULES WAYLAND_DISPLAY XDG_CURRENT_DESKTOP"),
        "{log}"
    );
    assert!(!log.contains("Wayfire:wlroots"), "{log}");
}

/// A TERM to the launcher (GDM ending the session) reaches kokewm, and the launcher waits
/// for its end.
#[test]
fn a_term_reaches_kokewm() {
    let installed = Installed::new("kokewm_session_term");
    installed.behave("wait");
    let mut launcher = installed.spawn();
    wait_for("kokewm's start", || installed.file("waited").exists());

    let kill = output(Command::new("kill").args(["-TERM", &launcher.id().to_string()]));
    assert!(kill.status.success(), "{kill:?}");
    let status = Deadline::after(Duration::from_secs(10))
        .poll(Duration::from_millis(20), || launcher.try_wait().unwrap())
        .expect("the launcher ends within 10 s");

    assert_eq!(status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(installed.file("waited")).unwrap(),
        "TERM\n"
    );
    assert!(
        installed
            .latest()
            .contains("kokewm-session: kokewm exited with 0")
    );
}

/// The launcher names every variable kokewm imports (`app::launch`'s `SESSION_KEYS`).
#[test]
fn the_launcher_knows_every_imported_variable() {
    let source = fs::read_to_string(workspace().join(LAUNCH_SOURCE)).unwrap();
    let keys = source
        .split_once("const SESSION_KEYS")
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(keys, _)| keys)
        .expect("SESSION_KEYS");
    let keys: Vec<&str> = keys.split('"').skip(1).step_by(2).collect();
    assert!(keys.len() >= 8, "{keys:?}");
    let launcher = fs::read_to_string(workspace().join(LAUNCHER)).unwrap();
    let imported: Vec<&str> = launcher
        .lines()
        .find_map(|l| l.strip_prefix("readonly IMPORTED='^("))
        .and_then(|l| l.strip_suffix(")='"))
        .expect("readonly IMPORTED='^(A|B|...)='")
        .split('|')
        .collect();
    let missing: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|key| !imported.contains(key))
        .collect();
    assert!(missing.is_empty(), "{missing:?}: {imported:?}");
}

/// Anything but `--print` is a usage error, and nothing starts.
#[test]
fn the_launcher_refuses_other_arguments() {
    let installed = Installed::new("kokewm_session_usage");
    for args in [&["--dry-run"][..], &["--print", "x"], &["run"]] {
        let (code, text) = installed.run("usage.txt", args, &[]);
        assert_eq!(code, Some(2), "{args:?}: {text}");
    }
    assert!(!installed.file("started.log").exists());
}

/// The notes before a session name what the user's files hold that changes it: a
/// `[policy] host` (it runs instead of the version's host) and no portals' configuration
/// for kokeWM; neither is noted once it is as `docs/daily-use.md` asks.
#[test]
fn the_notes_name_a_policy_host_and_the_missing_portals_configuration() {
    let installed = Installed::new("kokewm_session_notes");
    let config = installed.home.join(".config/kokewm/config.toml");
    let portals = installed
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    write(
        &config,
        "[policy]\nwatch = true\nhost = [\"dotnet\", \"/x/Koke.Policy.Default.dll\"]\n",
        0o644,
    );

    let (code, text) = installed.run("notes.txt", &["--print"], &[]);

    assert_eq!(code, Some(0), "{text}");
    let notes: Vec<&str> = text.lines().filter(|l| l.starts_with("note: ")).collect();
    assert_eq!(notes.len(), 2, "{text}");
    assert!(notes[0].contains(&portals.display().to_string()), "{text}");
    assert!(notes[1].contains("names a [policy] host"), "{text}");

    write(
        &config,
        "[policy]\nwatch = true\n#host = [\"dotnet\"]\n",
        0o644,
    );
    write(&portals, PORTALS_CONF, 0o644);
    let (_, text) = installed.run("no-notes.txt", &["--print"], &[]);
    assert!(!text.contains("note: "), "{text}");
}

/// The `kokewm-portals.conf` xdg-desktop-portal reads (the first it finds) is noted, with the
/// lines to add, while it names no backend of a portal that needs one of its own (ADR-037,
/// ADR-042).
#[test]
fn a_portals_conf_that_lacks_lines_is_noted() {
    let installed = Installed::new("kokewm_session_portals_lines");
    let own = installed
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    let hidden = installed
        .config_dirs
        .join("xdg-desktop-portal/kokewm-portals.conf");
    let old = &PORTALS_CONF.replace("org.freedesktop", "#org.freedesktop");
    write(&hidden, old, 0o644);
    write(&own, PORTALS_CONF, 0o644);
    let (_, text) = installed.run("named.txt", &["--print"], &[]);
    assert!(!text.contains("note: "), "{text}");

    write(&own, old, 0o644);
    let (code, text) = installed.run("unnamed.txt", &["--print"], &[]);
    assert_eq!(code, Some(0), "{text}");
    let notes: Vec<&str> = text.lines().filter(|l| l.starts_with("note: ")).collect();
    assert_eq!(notes.len(), 1, "{text}");
    assert!(notes[0].contains(&own.display().to_string()), "{text}");
    for line in PORTALS_CONF.lines().skip(2) {
        assert!(notes[0].contains(line), "{line}: {text}");
    }

    write(&own, &PORTALS_CONF.replace("Clipboard", "Other"), 0o644);
    let (_, text) = installed.run("one.txt", &["--print"], &[]);
    let lacks = ": org.freedesktop.impl.portal.Clipboard=gnome";
    let noted = |l: &str| l.starts_with("note: ") && l.ends_with(lacks);
    assert!(text.lines().any(noted), "{text}");
}

/// A `kokewm-portals.conf` in one of xdg-desktop-portal's configuration directories (here a
/// system configuration directory, the second system data directory and the user's data
/// directory by the XDG variables, and its own two) is found: no note asks for one.
#[test]
fn a_portals_conf_in_one_of_the_portals_directories_is_not_noted() {
    let installed = Installed::new("kokewm_session_portals_found");
    for (n, dir) in [
        installed.config_dirs.join("xdg-desktop-portal"),
        installed.data_dirs[1].join("xdg-desktop-portal"),
        installed.home.join(".local/share/xdg-desktop-portal"),
        installed.portal_own_dirs[0].clone(),
        installed.portal_own_dirs[1].clone(),
    ]
    .iter()
    .enumerate()
    {
        let found = dir.join("kokewm-portals.conf");
        write(&found, PORTALS_CONF, 0o644);

        let (code, text) = installed.run(&format!("notes-{n}.txt"), &["--print"], &[]);

        assert_eq!(code, Some(0), "{text}");
        assert!(!text.contains("note: "), "{}: {text}", found.display());
        fs::remove_file(&found).unwrap();
    }
}

/// W8 review m4: the user's own `kokewm-portals.conf` is checked whole, as the installer
/// does: one in a configuration directory whose path holds a newline (which splits the list
/// of the portal's directories, a line each, and hides the file from it) is found, and no
/// note asks for one.
#[test]
fn a_portals_conf_at_a_config_home_with_a_newline_is_not_noted() {
    let installed = Installed::new("kokewm_session_portals_newline");
    let config_home = installed.artifacts.path("a\nb");
    let portals = config_home.join("xdg-desktop-portal/kokewm-portals.conf");
    write(&portals, PORTALS_CONF, 0o644);

    let (code, text) = installed.run(
        "notes.txt",
        &["--print"],
        &[("XDG_CONFIG_HOME", config_home.to_str().unwrap())],
    );

    assert_eq!(code, Some(0), "{text}");
    assert!(
        !text
            .lines()
            .any(|l| l.starts_with("note: ") && l.contains("kokewm-portals.conf")),
        "{}: {text}",
        portals.display()
    );
}

/// The note on a missing portals' configuration says that xdg-desktop-portal picks its
/// backends by another configuration or its defaults, and names the one the version ships
/// (`share/xdg-desktop-portal/kokewm-portals.conf`, which the installer installs when it finds
/// none) with the command that installs it, and the installer; a version without it names the
/// repository's file.
#[test]
fn the_portals_note_names_the_configuration_the_version_ships() {
    let installed = Installed::new("kokewm_session_portals_shipped");
    let portals = installed
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    let shipped = installed
        .root
        .join("share/xdg-desktop-portal/kokewm-portals.conf");
    write(&shipped, "[preferred]\ndefault=gnome;gtk\n", 0o644);
    let picks = "it picks its backends by another portals configuration or its defaults";

    let (code, text) = installed.run("shipped.txt", &["--print"], &[]);

    assert_eq!(code, Some(0), "{text}");
    let command = format!(
        "install -D -m 644 {} {}",
        shipped.display(),
        portals.display()
    );
    assert!(
        text.lines().any(|l| l.starts_with("note: ")
            && l.contains(picks)
            && l.contains(&command)
            && l.contains("scripts/install-session.sh")),
        "{command}: {text}"
    );

    fs::remove_file(&shipped).unwrap();
    let (_, text) = installed.run("not-shipped.txt", &["--print"], &[]);
    let command = format!(
        "install -D -m 644 data/kokewm-portals.conf {}",
        portals.display()
    );
    assert!(
        text.lines().any(|l| l.starts_with("note: ")
            && l.contains(picks)
            && l.contains(&command)
            && l.contains("in the repository")),
        "{command}: {text}"
    );
}

/// The note's command installs the version's `kokewm-portals.conf` as it is printed, also
/// where the user's configuration directory has a space in its path and no
/// `xdg-desktop-portal/` yet.
#[test]
fn the_portals_notes_command_installs_the_shipped_configuration() {
    let installed = Installed::new("kokewm_session_portals_command");
    let config_home = installed.artifacts.path("my config");
    fs::create_dir_all(&config_home).unwrap();
    let shipped = installed
        .root
        .join("share/xdg-desktop-portal/kokewm-portals.conf");
    write(&shipped, "[preferred]\ndefault=gnome;gtk\n", 0o644);

    let (code, text) = installed.run(
        "print.txt",
        &["--print"],
        &[("XDG_CONFIG_HOME", config_home.to_str().unwrap())],
    );

    assert_eq!(code, Some(0), "{text}");
    let note = text
        .lines()
        .find(|l| l.starts_with("note: ") && l.contains("kokewm-portals.conf"))
        .unwrap_or_else(|| panic!("no portals note: {text}"));
    let command = note
        .rsplit_once("defaults (")
        .and_then(|(_, rest)| rest.split_once(", or install again"))
        .map(|(command, _)| command)
        .unwrap_or_else(|| panic!("no command in {note}"));
    let out = output(
        fixture_command("bash", &[])
            .arg("-c")
            .arg(command)
            .current_dir(&installed.home),
    );
    let portals = config_home.join("xdg-desktop-portal/kokewm-portals.conf");
    assert_eq!(
        fs::read_to_string(&portals).ok().as_deref(),
        Some("[preferred]\ndefault=gnome;gtk\n"),
        "{command}: {out:?}"
    );
}

/// A session log that cannot be opened (here `logs` is a file) does not stop the session:
/// its lines go to the journal (standard error), and the reaper's report, which kokewm's
/// reaper must write before it starts anything, goes to the runtime directory instead of
/// beside the logs, and is gone after the session.
#[test]
fn a_log_that_cannot_be_opened_does_not_stop_the_session() {
    let installed = Installed::new("kokewm_session_no_log");
    installed.behave("exit 3");
    write(&installed.logs_dir(), "not a directory\n", 0o644);

    let out = output(&mut installed.command(&[]));
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    installed.artifacts.write("run.txt", &stderr);

    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert_eq!(installed.session_argv()[0], "--backend");
    for line in [
        "cannot write the session's log",
        "kokewm-session: kokewm exited with 3",
        "kokewm-session: leftover: pid=4242: TERM",
    ] {
        assert!(stderr.contains(line), "{line}: {stderr}");
    }
    assert_eq!(fs::read_dir(&installed.runtime).unwrap().count(), 0);
}

/// The log's head names the ways out of a session that hangs, by the launcher's PID (the
/// last number of the log's name), not by name: a TERM to the launcher (passed on to
/// kokewm), then a USR1 to its reaper, the launcher's `kokewm-reap` child (it KILLs
/// kokewm's group and ends the leftovers). `pkill -x kokewm` would also reach the agents'
/// test sessions and never the reaper, whose process name is `kokewm-reap`;
/// `docs/daily-use.md` gives the same ways.
#[test]
fn the_log_names_the_ways_out_by_the_launchers_pid() {
    let installed = Installed::new("kokewm_session_ways_out");

    let (code, text) = installed.run("run.txt", &[], &[]);

    assert_eq!(code, Some(0), "{text}");
    let name = installed.logs()[0].clone();
    let pid = name
        .strip_suffix(".log")
        .and_then(|n| n.rsplit_once('-'))
        .map(|(_, pid)| pid.to_owned())
        .unwrap();
    let log = installed.latest();
    for line in [
        format!("kokewm-session: stop: kill -TERM {pid}"),
        format!("pkill -USR1 -P {pid} -x kokewm-reap"),
    ] {
        assert!(log.contains(&line), "{line}: {log}");
    }
    let reaper =
        fs::read_to_string(workspace().join("crates/kokewm-core/src/reap/mod.rs")).unwrap();
    assert!(reaper.contains("set_name(c\"kokewm-reap\")"));
    let docs = fs::read_to_string(workspace().join("docs/daily-use.md")).unwrap();
    for by_name in ["pkill -TERM -x kokewm", "-o -x kokewm"] {
        assert!(!docs.contains(by_name), "a way out by name: {by_name}");
    }
    assert!(docs.contains("pkill -USR1 -P <PID> -x kokewm-reap"));
}
