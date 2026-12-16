// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/u4-session.sh` (U4, m2-plan 7.7) driven from tests, without a VT, a seat or the
//! user's session: its dry runs and a run in a git repository of its own, with a stand-in
//! subject, stand-ins for what it asks the system (`tty`, `pgrep`, `journalctl`,
//! `coredumpctl`), a home (the configuration) in the test's artifacts and a runtime
//! directory (whose session bus is a socket of the test's own) in a short sandbox. Nothing
//! here starts kokewm or reaches the user's session: the stand-in subject records each
//! start.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use kokewm_core::testkit::sandbox::{Sandbox, SandboxDir};

use crate::artifacts::Artifacts;
use crate::install_session_script::{PORTAL_OWN_DIRS_VAR, portal_own_dirs};
use crate::tty_run_script::{POLICY_HOST_SCRIPT, sourced};

/// The script, from the workspace root, and the one it asks for the tree's build ID.
const SCRIPT: &str = "scripts/u4-session.sh";
const BUILD_ID_SCRIPT: &str = "scripts/tty-run.sh";
/// The subjects of each build and their BUILD file, as the script names them.
const SESSION_SUBJECT: &str = "target/tty-subject/session/kokewm";
const RELEASE_SUBJECT: &str = "target/tty-subject/release/kokewm";
const BUILD_FILE: &str = "target/tty-subject/BUILD";
/// Where the C# policy host is published (W7).
const POLICY_HOST: &str = "target/tty-subject/policy/Koke.Policy.Default.dll";
const POLICY_BUILD: &str = "target/tty-subject/policy/BUILD";
/// The run directory a dry run shows (it has no time yet).
const DRY_RUN_DIR: &str = "target/u4-runs/YYYYmmdd-HHMMSS";
/// What the script must not inherit from the test's environment.
const UNSET: [&str; 14] = [
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_CONNECTION",
    "KOKEWM_LOG",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_VTNR",
    "TTY_RUN_DESKTOP_VT",
];
/// The programs the pre-checks look for, each a stand-in that records its start.
const PROGRAMS: [&str; 3] = ["fcitx5", "xwayland-satellite", "dotnet"];
/// A configuration as the U4 drafts have it, in short.
const CONFIG: &str = r#"[input.keyboard]
layout = "jp"

[ime]
command = ["fcitx5"]

[session]
import_environment = true
"#;

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output(command: &mut Command) -> Output {
    command
        .output()
        .unwrap_or_else(|e| panic!("cannot run {command:?}: {e}"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn write(path: &Path, contents: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A copy of the scripts in a git repository of its own, with subjects built from its tree,
/// stand-ins first in `PATH`, and the user's home in the test's artifacts. The user's
/// runtime directory (with a socket that stands for the session bus) is a short sandbox's,
/// so that the socket's path fits a unix address.
struct Session {
    artifacts: Artifacts,
    root: PathBuf,
    bin: PathBuf,
    home: PathBuf,
    runtime: PathBuf,
    /// Where the stand-ins note each start.
    started: PathBuf,
    _bus: UnixListener,
    _runtime: Sandbox,
}

impl Session {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let root = artifacts.path("repo");
        for script in [SCRIPT, BUILD_ID_SCRIPT, POLICY_HOST_SCRIPT] {
            let to = root.join(script);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(workspace().join(script), &to)
                .unwrap_or_else(|e| panic!("cannot copy {script}: {e}"));
        }
        let sandbox = Sandbox::for_test("u4").expect("the runtime directory's sandbox");
        let runtime = sandbox.dir(SandboxDir::Runtime);
        let bus = UnixListener::bind(runtime.join("bus")).expect("the bus's stand-in socket");
        let session = Self {
            bin: artifacts.path("bin"),
            home: artifacts.path("home"),
            started: artifacts.path("started.log"),
            artifacts,
            root,
            runtime,
            _bus: bus,
            _runtime: sandbox,
        };
        session.git(&["init", "-q"]);
        fs::write(session.root.join(".git/info/exclude"), "target/\n").unwrap();
        session.git(&["add", "-A"]);
        session.git(&["commit", "-q", "-m", "the scripts"]);
        let id = session.build_id();
        for subject in [SESSION_SUBJECT, RELEASE_SUBJECT] {
            session.subject(subject, &id, "");
        }
        write(&session.root.join(BUILD_FILE), &format!("{id}\n"), 0o644);
        let record = session.record();
        for program in PROGRAMS {
            write(
                &session.bin.join(program),
                &format!("#!/bin/sh\n{record}"),
                0o755,
            );
        }
        // On VT 3, where nothing runs, the kernel and the journal tell nothing.
        session.stand_in("tty", "echo /dev/tty3");
        session.stand_in("pgrep", "exit 1");
        session.stand_in("journalctl", &record);
        session.stand_in(
            "coredumpctl",
            &format!("{record}echo 'No coredumps found.' >&2\nexit 1"),
        );
        // The user's systemd manager, whose environment the run leaves as it was.
        session.stand_in(
            "systemctl",
            &format!(
                "{record}[ \"$*\" = '--user show-environment' ] && \
                 printf 'HOME=/home/u\\nWAYLAND_DISPLAY=wayland-1\\nXDG_CURRENT_DESKTOP=Wayfire:wlroots\\n'"
            ),
        );
        session.config(Some(CONFIG));
        session
    }

    /// A line of shell that notes the start of `$0` with its arguments.
    fn record(&self) -> String {
        format!("echo \"$0 $*\" >>'{}'\n", self.started.display())
    }

    /// The stand-in subject at `path`, which embeds `id`: it answers `--check-config` as
    /// kokewm does for a usable configuration, runs the command after its reaper's flag
    /// (`--reap-leftovers REPORT --`, writing an empty report) as kokewm does, and
    /// otherwise notes its start, its environment, and runs `body`.
    fn subject(&self, path: &str, id: &str, body: &str) {
        let env = self.artifacts.path("subject-env.txt");
        write(
            &self.root.join(path),
            &format!(
                "#!/bin/sh\n# not kokewm, built as {id}\n\
                 if [ \"$1\" = --check-config ]; then echo \"kokewm: $3/config.toml: ok\"; exit 0; fi\n\
                 if [ \"$1\" = --reap-leftovers ]; then : >\"$2\"; shift 3; exec \"$@\"; fi\n\
                 {}env | sort >'{}'\n{body}",
                self.record(),
                env.display()
            ),
            0o755,
        );
    }

    fn stand_in(&self, program: &str, body: &str) {
        write(
            &self.bin.join(program),
            &format!("#!/bin/sh\n{body}\n"),
            0o755,
        );
    }

    /// The user's `config.toml`: `Some(text)`, or none at all.
    fn config(&self, text: Option<&str>) {
        let path = self.config_dir().join("config.toml");
        match text {
            Some(text) => write(&path, text, 0o644),
            None => {
                let _ = fs::remove_file(&path);
            }
        }
    }

    fn config_dir(&self) -> PathBuf {
        self.home.join(".config/kokewm")
    }

    /// The user's state and cache directories of kokewm, which the session names
    /// explicitly beside its configuration directory (m3-plan 4.6, A3).
    fn state_dir(&self) -> PathBuf {
        self.home.join(".local/state/kokewm")
    }

    fn cache_dir(&self) -> PathBuf {
        self.home.join(".cache/kokewm")
    }

    fn git(&self, args: &[&str]) {
        let out = output(
            Command::new("git")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .args([
                    "-c",
                    "user.name=e2e",
                    "-c",
                    "user.email=e2e@localhost",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(&self.root),
        );
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn build_id(&self) -> String {
        let out = output(
            self.command(&self.root.join(BUILD_ID_SCRIPT))
                .arg("--build-id"),
        );
        assert!(out.status.success(), "{out:?}");
        stdout(&out).trim().to_owned()
    }

    /// `program` as on a VT login of the test's own: VT 3, a TTY session, the stand-ins
    /// first in `PATH`, the test's home and runtime directory and system XDG directories
    /// (xdg-desktop-portal's own two too), no desktop.
    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        for var in UNSET {
            command.env_remove(var);
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&path));
        command
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_CONFIG_DIRS", self.artifacts.path("system/etc/xdg"))
            .env("XDG_DATA_DIRS", self.artifacts.path("system/usr/share"))
            .env(
                PORTAL_OWN_DIRS_VAR,
                std::env::join_paths(portal_own_dirs(&self.artifacts)).unwrap(),
            )
            .env("XDG_SESSION_TYPE", "tty")
            .env("XDG_VTNR", "3")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .current_dir(&self.root)
            .stdin(Stdio::null());
        command
    }

    /// The script with `args` and `vars` set: its exit code and output (also kept as the
    /// artifact `name`).
    fn run(&self, name: &str, args: &[&str], vars: &[(&str, &str)]) -> (Option<i32>, String) {
        let mut command = self.command(&self.root.join(SCRIPT));
        command.args(args).envs(vars.iter().copied());
        let out = output(&mut command);
        let text = stdout(&out);
        self.artifacts.write(
            name,
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        (out.status.code(), text)
    }

    /// Every path under the repository (but git's own) and the home, with its size.
    fn files(&self) -> Vec<(PathBuf, u64)> {
        fn walk(dir: &Path, into: &mut Vec<(PathBuf, u64)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.ends_with(".git") {
                    continue;
                }
                let meta = fs::symlink_metadata(&path).unwrap();
                into.push((path.clone(), meta.len()));
                if meta.is_dir() {
                    walk(&path, into);
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.root, &mut files);
        walk(&self.home, &mut files);
        files.sort();
        files
    }

    /// What was started.
    fn started(&self) -> String {
        fs::read_to_string(&self.started).unwrap_or_default()
    }

    /// The user's systemd manager: its n-th `systemctl --user show-environment` prints
    /// `answers[n]`, or fails where it is `None`; the last answer stays.
    fn manager(&self, answers: &[Option<&str>]) {
        let dir = self.artifacts.path("manager");
        fs::create_dir_all(&dir).unwrap();
        for (n, answer) in answers.iter().enumerate() {
            if let Some(answer) = answer {
                fs::write(dir.join(n.to_string()), answer).unwrap();
            }
        }
        self.stand_in(
            "systemctl",
            &format!(
                "{}[ \"$*\" = '--user show-environment' ] || exit 1\n\
                 d='{}'\nn=$(cat \"$d/count\" 2>/dev/null || echo 0)\n\
                 echo $((n + 1)) >\"$d/count\"\n\
                 [ \"$n\" -lt {last} ] || n={last}\n[ -e \"$d/$n\" ] && cat \"$d/$n\"",
                self.record(),
                dir.display(),
                last = answers.len() - 1
            ),
        );
    }

    /// A run of the session build, started by Enter: its exit code and output (also kept as
    /// the artifact `name`).
    fn run_entered(&self, name: &str) -> (Option<i32>, String) {
        let mut command = self.command(&self.root.join(SCRIPT));
        command.args(["--build", "session"]).stdin(Stdio::piped());
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the script");
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"\n").unwrap();
        let out = child.wait_with_output().expect("the script ends");
        let text = stdout(&out);
        self.artifacts.write(
            name,
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        (out.status.code(), text)
    }

    /// The directory of the latest run (`target/u4-runs/latest`).
    fn latest_run(&self) -> PathBuf {
        let runs = self.root.join("target/u4-runs");
        runs.join(fs::read_link(runs.join("latest")).expect("latest"))
    }

    /// The lines of what was started that are starts of a subject.
    fn subject_runs(&self) -> Vec<String> {
        self.started()
            .lines()
            .filter(|l| l.contains("tty-subject"))
            .map(str::to_owned)
            .collect()
    }
}

/// The pre-check lines of a dry run's output.
fn prechecks(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            ["  ok    ", "  FAIL  ", "  note  "]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .collect()
}

/// The argv of the output's one `command:` line: the script prints it with `printf %q`,
/// which bash's `eval` reverses.
fn command_argv(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("   command: "))
        .collect();
    assert_eq!(lines.len(), 1, "one command: {text}");
    let out = output(
        Command::new("bash")
            .arg("-c")
            .arg("eval \"argv=($1)\" && printf '%s\\0' \"${argv[@]}\"")
            .arg("bash")
            .arg(lines[0]),
    );
    assert!(out.status.success(), "{}: {out:?}", lines[0]);
    out.stdout
        .split(|&b| b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8(a.to_vec()).unwrap())
        .collect()
}

/// The arguments kokewm gets in `argv` from `subject` on, and what comes before it.
fn split_at<'a>(argv: &'a [String], subject: &str) -> (&'a [String], &'a [String]) {
    let at = argv
        .iter()
        .position(|a| a == subject)
        .unwrap_or_else(|| panic!("no {subject} in {argv:?}"));
    (&argv[..at], &argv[at + 1..])
}

/// kokewm takes `args` as a session's command line.
fn assert_kokewm_takes(args: &[String]) {
    let argv = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
    if let Err(e) = kokewm_core::app::LaunchConfig::parse(argv) {
        panic!("kokewm refuses {args:?}: {e}");
    }
}

/// The dry run shows a whole U4 session and neither starts nor writes anything: every
/// pre-check passes on a VT login without the desktop; the TTY kokewm of the chosen build
/// gets the user's configuration, state and cache directories and the census check,
/// neither stats nor a time limit; the session bus is the login's (here the runtime
/// directory's socket); the desktop's variables are removed and kokewm logs at info; the
/// run's directory and the ways out are shown.
#[test]
fn the_dry_run_shows_the_session_and_starts_and_writes_nothing() {
    let session = Session::new("u4_session_dry_run");
    let before = session.files();
    let (code, text) = session.run("dry-run.txt", &["--dry-run", "--build", "session"], &[]);
    assert_eq!(session.files(), before, "the dry run wrote: {text}");
    assert_eq!(
        session.started(),
        "",
        "the dry run started something: {text}"
    );
    assert_eq!(code, Some(0), "{text}");
    let checks = prechecks(&text);
    assert!(
        checks.iter().all(|l| !l.starts_with("  FAIL  ")),
        "{checks:#?}"
    );
    let config_dir = session.config_dir();
    let config_dir = config_dir.to_str().unwrap();
    for line in [
        "  ok    on a VT (tty: /dev/tty3)".to_owned(),
        "  ok    no Wayfire runs (decision 10 (a): log out of Wayfire first)".to_owned(),
        format!("  ok    the subject {SESSION_SUBJECT} is built"),
        format!("  ok    the configuration {config_dir}/config.toml is there"),
        format!("  ok    kokewm --check-config takes {config_dir}"),
        "  ok    the configuration imports the session's environment ([session] import_environment)"
            .to_owned(),
    ] {
        assert!(checks.contains(&line.as_str()), "{line:?} in {checks:#?}");
    }

    let argv = command_argv(&text);
    let (wrapper, args) = split_at(&argv, SESSION_SUBJECT);
    let (state_dir, cache_dir) = (session.state_dir(), session.cache_dir());
    assert_eq!(
        args,
        [
            "--backend",
            "tty",
            "--config-dir",
            config_dir,
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--cache-dir",
            cache_dir.to_str().unwrap(),
            "--census-check"
        ],
        "{argv:?}"
    );
    assert_kokewm_takes(args);
    let bus = format!(
        "DBUS_SESSION_BUS_ADDRESS=unix:path={}/bus",
        session.runtime.display()
    );
    for var in [bus.as_str(), "KOKEWM_LOG=info", "RUST_BACKTRACE=1"] {
        assert!(wrapper.iter().any(|a| a == var), "{var} in {wrapper:?}");
    }
    for var in ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"] {
        assert!(
            wrapper.windows(2).any(|w| w[0] == "-u" && w[1] == var),
            "{var} removed in {wrapper:?}"
        );
    }
    assert!(!wrapper.iter().any(|a| a == "timeout"), "{wrapper:?}");

    for line in [
        format!("   directory: {DRY_RUN_DIR} (target/u4-runs/latest points at it)"),
        "   1. Mod+Shift+E twice within 2 s: kokeWM ends, and every program in it.".to_owned(),
        "   2. Ctrl+Alt+F2 shows VT 2: log in there; pkill -TERM -x kokewm ends kokeWM.".to_owned(),
    ] {
        assert!(text.lines().any(|l| l == line), "{line:?} in {text}");
    }
    assert!(text.ends_with("dry run: the pre-checks passed\n"), "{text}");
}

/// The state and cache directories follow the login's `XDG_STATE_HOME` and
/// `XDG_CACHE_HOME`, as the configuration directory follows `XDG_CONFIG_HOME`: kokewm gets,
/// by name, the directories it would choose itself.
#[test]
fn the_state_and_cache_directories_follow_the_login() {
    let session = Session::new("u4_session_xdg_dirs");
    let vars = [
        ("XDG_STATE_HOME", "/x/state"),
        ("XDG_CACHE_HOME", "/x/cache"),
    ];
    let (code, text) = session.run("xdg.txt", &["--dry-run", "--build", "session"], &vars);
    assert_eq!(code, Some(0), "{text}");
    let argv = command_argv(&text);
    let (_, args) = split_at(&argv, SESSION_SUBJECT);
    for [flag, dir] in [
        ["--state-dir", "/x/state/kokewm"],
        ["--cache-dir", "/x/cache/kokewm"],
    ] {
        assert!(
            args.windows(2).any(|w| w[0] == flag && w[1] == dir),
            "{flag} {dir} in {args:?}"
        );
    }
}

/// J-11484's rest (W9 A3): a relative `XDG_CONFIG_HOME`, `XDG_STATE_HOME` or `XDG_CACHE_HOME`
/// counts for nothing, as kokewm drops it: the directories kokewm gets by name are then the
/// ones under `$HOME` that it would choose itself.
#[test]
fn a_relative_xdg_base_directory_counts_for_nothing() {
    let dirs = sourced(
        &workspace().join(SCRIPT),
        "export HOME=/x/home XDG_CONFIG_HOME=cfg XDG_STATE_HOME=state XDG_CACHE_HOME=cache\n\
         config_dir_of && state_dir_of && cache_dir_of",
        &[],
    );
    assert_eq!(
        dirs,
        "/x/home/.config/kokewm\n/x/home/.local/state/kokewm\n/x/home/.cache/kokewm\n"
    );
}

/// The build is the user's choice and must be given: `--build release` runs the release
/// subject; without `--build` (or with another word, such as the unoptimized debug build's
/// name) the script only says how to use it.
#[test]
fn the_build_is_chosen_and_release_runs_the_release_subject() {
    let session = Session::new("u4_session_release");
    let (code, text) = session.run("release.txt", &["--dry-run", "--build", "release"], &[]);
    assert_eq!(code, Some(0), "{text}");
    let argv = command_argv(&text);
    let (_, args) = split_at(&argv, RELEASE_SUBJECT);
    assert!(
        args.starts_with(&["--backend".to_owned(), "tty".to_owned()]),
        "{args:?}"
    );
    assert!(
        prechecks(&text)
            .contains(&format!("  ok    the subject {RELEASE_SUBJECT} is built").as_str()),
        "{text}"
    );
    for args in [
        &["--dry-run"][..],
        &["--dry-run", "--build", "fast"],
        &["--dry-run", "--build", "debug"],
    ] {
        let (code, text) = session.run("usage.txt", args, &[]);
        assert_eq!(code, Some(2), "{args:?}: {text}");
        assert_eq!(text, "", "{args:?}");
    }
    assert_eq!(session.started(), "");
}

/// The pre-checks refuse what would make the run something else than U4's kokeWM-only
/// session: the desktop still running (Wayfire, its fcitx5, or a kokewm), a terminal of a
/// desktop, a missing configuration or subject; and a real run then starts nothing. Portals
/// left from the desktop are noted.
#[test]
fn the_pre_checks_refuse_the_desktop_a_running_fcitx5_and_a_missing_configuration() {
    let session = Session::new("u4_session_refusals");
    // pgrep finds Wayfire and fcitx5 of the user's.
    session.stand_in(
        "pgrep",
        "case \"$*\" in *wayfire*) echo 4242 ;; *fcitx5*) echo 4343 ;; \
         *xdg-desktop-portal*) echo 4444; echo 4545 ;; *) exit 1 ;; esac",
    );
    session.config(None);
    fs::remove_file(session.root.join(SESSION_SUBJECT)).unwrap();
    let (code, text) = session.run(
        "refused.txt",
        &["--dry-run", "--build", "session"],
        &[("WAYLAND_DISPLAY", "wayland-1")],
    );
    assert_eq!(code, Some(1), "{text}");
    let config = session.config_dir().join("config.toml");
    for line in [
        "  FAIL  no Wayfire runs (decision 10 (a): log out of Wayfire first) (running: 4242)"
            .to_owned(),
        "  FAIL  no fcitx5 runs (kokeWM starts its own through [ime]) (running: 4343)".to_owned(),
        "  FAIL  WAYLAND_DISPLAY is not set".to_owned(),
        format!("  FAIL  the subject {SESSION_SUBJECT} is built"),
        format!(
            "  FAIL  the configuration {} is there (install the U4 drafts there first)",
            config.display()
        ),
        "  note  portals run from before (pids 4444 4545), with the environment of the session \
         they started in: systemctl --user stop 'xdg-desktop-portal*' (D-Bus starts them again \
         for kokeWM)"
            .to_owned(),
    ] {
        assert!(
            prechecks(&text).contains(&line.as_str()),
            "{line:?} in {text}"
        );
    }
    assert!(text.ends_with("a real run would not start\n"), "{text}");

    let (code, text) = session.run("refused-run.txt", &["--build", "session"], &[]);
    assert_eq!(code, Some(2), "{text}");
    assert_eq!(session.started(), "", "{text}");
    assert!(!session.root.join("target/u4-runs").exists(), "{text}");
}

/// The policy host is what the configuration starts: the pre-checks say whether the C#
/// host it names is published, and from the subject's build (its contract is the subject's
/// then), and what runs without one; without a host in the configuration, they show the
/// section of the host published for the subject's build (scripts/policy-host.sh).
#[test]
fn the_pre_checks_tell_whether_the_policy_host_is_published() {
    let session = Session::new("u4_session_policy_host");
    let (_, text) = session.run("no-host.txt", &["--dry-run", "--build", "session"], &[]);
    let none =
        "  note  no [policy] host: kokeWM's built-in policy places the windows (no workspaces)";
    assert!(prechecks(&text).contains(&none), "{text}");
    let section = |text: &str| -> Vec<String> {
        text.lines()
            .filter_map(|l| l.strip_prefix("          "))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        section(&text),
        [] as [String; 0],
        "nothing published: {text}"
    );

    let host = session.root.join(POLICY_HOST);
    session.config(Some(&format!(
        "{CONFIG}\n[policy]\nhost = [\"dotnet\", \"{}\"]\n",
        host.display()
    )));
    let (code, text) = session.run("unpublished.txt", &["--dry-run", "--build", "session"], &[]);
    assert_eq!(code, Some(0), "a note, not a failure: {text}");
    let unpublished = format!(
        "  note  the policy host {} is not there: kokeWM falls back to its built-in policy",
        host.display()
    );
    assert!(prechecks(&text).contains(&unpublished.as_str()), "{text}");

    write(&host, "not a .NET assembly\n", 0o644);
    let (_, text) = session.run("published.txt", &["--dry-run", "--build", "session"], &[]);
    let published = format!(
        "  ok    the policy host is there ([policy] host: {})",
        host.display()
    );
    assert!(prechecks(&text).contains(&published.as_str()), "{text}");
    let other_build = "  note  the C# host in target/tty-subject/policy is not published from the \
                       subject's build";
    assert!(
        prechecks(&text).iter().any(|l| l.starts_with(other_build)),
        "no BUILD beside it: {text}"
    );

    write(
        &session.root.join(POLICY_BUILD),
        &format!("{}\n", session.build_id()),
        0o644,
    );
    let (code, text) = session.run("built.txt", &["--dry-run", "--build", "session"], &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(prechecks(&text).contains(&published.as_str()), "{text}");
    assert!(
        !prechecks(&text).iter().any(|l| l.starts_with(other_build)),
        "{text}"
    );

    session.config(Some(CONFIG));
    let (_, text) = session.run("suggested.txt", &["--dry-run", "--build", "session"], &[]);
    assert!(prechecks(&text).contains(&none), "{text}");
    assert_eq!(
        section(&text),
        [
            "[policy]".to_owned(),
            format!(
                "host = [\"env\", \"DOTNET_EnableDiagnostics=0\", \"dotnet\", \"{}\"]",
                host.display()
            )
        ],
        "the section of the host published for the subject's build: {text}"
    );
}

/// The pre-checks look for `kokewm-portals.conf` where the installer and the launcher do (in
/// xdg-desktop-portal's configuration directories by the XDG variables, a relative one
/// counting for nothing, and its own two): here only in a system configuration directory,
/// then only in the user's own while `XDG_CONFIG_HOME` is relative, then only in each of its
/// own; with none anywhere the note names the installer and the command that installs the
/// sample.
#[test]
fn the_pre_checks_look_for_the_portals_configuration_where_the_scripts_do() {
    let session = Session::new("u4_session_portals");
    let config_dirs = session.artifacts.path("system/etc/xdg");
    let data_dirs = session.artifacts.path("system/usr/share");
    let data_home = session.home.join(".local/share");
    fs::create_dir_all(&data_dirs).unwrap();
    let mut vars = vec![
        ("XDG_CONFIG_DIRS", config_dirs.to_str().unwrap()),
        ("XDG_DATA_DIRS", data_dirs.to_str().unwrap()),
        ("XDG_DATA_HOME", data_home.to_str().unwrap()),
    ];
    let found =
        "  ok    a kokewm-portals.conf is in xdg-desktop-portal's configuration directories";
    let args = ["--dry-run", "--build", "session"];

    let system = config_dirs.join("xdg-desktop-portal/kokewm-portals.conf");
    write(&system, "[preferred]\ndefault=kde\n", 0o644);
    let (_, text) = session.run("system.txt", &args, &vars);
    assert!(prechecks(&text).contains(&found), "{text}");
    fs::remove_file(&system).unwrap();

    let own = session
        .home
        .join(".config/xdg-desktop-portal/kokewm-portals.conf");
    write(&own, "[preferred]\ndefault=kde\n", 0o644);
    vars.push(("XDG_CONFIG_HOME", "relative"));
    let (_, text) = session.run("relative.txt", &args, &vars);
    assert!(prechecks(&text).contains(&found), "{text}");
    vars.pop();
    fs::remove_file(&own).unwrap();

    for (n, dir) in portal_own_dirs(&session.artifacts).iter().enumerate() {
        let theirs = dir.join("kokewm-portals.conf");
        write(&theirs, "[preferred]\ndefault=kde\n", 0o644);
        let (_, text) = session.run(&format!("own-{n}.txt"), &args, &vars);
        assert!(
            prechecks(&text).contains(&found),
            "{}: {text}",
            theirs.display()
        );
        fs::remove_file(&theirs).unwrap();
    }

    let (_, text) = session.run("none.txt", &args, &vars);
    let missing = format!(
        "  note  no kokewm-portals.conf in xdg-desktop-portal's configuration directories: \
         scripts/install-session.sh installs one, or by hand: install -D -m 644 \
         data/kokewm-portals.conf {}",
        own.display()
    );
    assert!(
        prechecks(&text).contains(&missing.as_str()),
        "{missing}: {text}"
    );
}

/// W8 review m4: the pre-checks find the user's own `kokewm-portals.conf` whole, as the
/// installer does: also in a configuration directory whose path holds a newline (which
/// splits the list of the portal's directories, a line each, and hides the file from it).
#[test]
fn the_pre_checks_find_a_portals_conf_at_a_config_home_with_a_newline() {
    let session = Session::new("u4_session_portals_newline");
    let config_home = session.artifacts.path("a\nb");
    let portals = config_home.join("xdg-desktop-portal/kokewm-portals.conf");
    write(&portals, "[preferred]\ndefault=kde\n", 0o644);
    let found =
        "  ok    a kokewm-portals.conf is in xdg-desktop-portal's configuration directories";

    let (_, text) = session.run(
        "newline.txt",
        &["--dry-run", "--build", "session"],
        &[("XDG_CONFIG_HOME", config_home.to_str().unwrap())],
    );

    assert!(
        prechecks(&text).contains(&found),
        "{}: {text}",
        portals.display()
    );
}

/// The notes on the configuration read a value with blanks after it (and no comment) as the
/// value, as kokewm does: `enabled = false ` turns the input method off and
/// `import_environment = false` with a tab after it the import.
#[test]
fn the_notes_read_a_value_with_blanks_after_it() {
    let session = Session::new("u4_session_trailing_blanks");
    session.config(Some(
        "[ime]\nenabled = false \n\n[session]\nimport_environment = false\t\n",
    ));

    let (_, text) = session.run("dry-run.txt", &["--dry-run", "--build", "session"], &[]);

    let checks = prechecks(&text);
    for line in [
        "  note  no input method ([ime] enabled = false)",
        "  note  the configuration does not import the session's environment: what systemd and \
         D-Bus start (the portals) does not reach kokeWM ([session] import_environment = false)",
    ] {
        assert!(checks.contains(&line), "{line:?} in {text}");
    }
}

/// W8-R4#7: a comment right after `true` or `false` (TOML needs no blank before its `#`) ends
/// the value, as kokewm reads it: `enabled = false# off` turns the input method off and
/// `import_environment = false#off` the import.
#[test]
fn a_toml_value_with_a_hash_right_after_it_is_read() {
    let session = Session::new("u4_session_hash_after_value");
    session.config(Some(
        "[ime]\nenabled = false# off\n\n[session]\nimport_environment = false#off\n",
    ));

    let (_, text) = session.run("dry-run.txt", &["--dry-run", "--build", "session"], &[]);

    let checks = prechecks(&text);
    for line in [
        "  note  no input method ([ime] enabled = false)",
        "  note  the configuration does not import the session's environment: what systemd and \
         D-Bus start (the portals) does not reach kokeWM ([session] import_environment = false)",
    ] {
        assert!(checks.contains(&line), "{line:?} in {text}");
    }
}

/// A run, started by Enter: kokewm runs with the shown command until it ends; its directory
/// keeps the command, the configuration it read, its log and pid, the census lines as a
/// table, and the summary (how it ended, the census curve, the exit line); `latest` points
/// at it; the user's configuration is left as it was.
#[test]
fn a_run_keeps_the_session_and_its_census_curve() {
    let session = Session::new("u4_session_run");
    let id = session.build_id();
    let lines = [
        "2026-10-06T01:00:00.000000Z  INFO kokewm: kokewm starting build=BUILD",
        "2026-10-06T01:00:01.000000Z  INFO kokewm_core::app::services: started client pid=999999 service=InputMethod",
        "2026-10-06T01:15:00.000000Z  INFO kokewm_core::app::census_curve: census at=interval n=1 uptime_s=900 rss_kib=150000 fds=120 kinds=clients:5,surfaces:40,toplevels:6",
        "2026-10-06T01:30:00.000000Z  INFO kokewm_core::app::census_curve: census at=interval n=2 uptime_s=1800 rss_kib=151000 fds=121 kinds=clients:6,surfaces:44,toplevels:7",
        "2026-10-06T01:31:00.000000Z  WARN kokewm_core::app::services: a warning",
        "2026-10-06T01:40:00.000000Z  INFO kokewm_core::app::actions: exiting on a binding",
        "2026-10-06T01:40:00.100000Z  INFO kokewm_core::app::census_curve: census at=exit n=3 uptime_s=2400 rss_kib=151200 fds=121 kinds=clients:6,surfaces:44,toplevels:7",
        "2026-10-06T01:40:01.000000Z  INFO kokewm_core::app::stop: exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=2 device=destroyed",
    ]
    .join("\n")
    .replace("BUILD", &id);
    session.subject(
        SESSION_SUBJECT,
        &id,
        &format!("cat >&2 <<'EOF'\n{lines}\nEOF\n"),
    );
    let config_before = fs::read_to_string(session.config_dir().join("config.toml")).unwrap();

    let (code, text) = session.run_entered("run.txt");
    assert_eq!(code, Some(0), "{text}");

    let dir = session.latest_run();
    for file in [
        "u4-session.sh",
        "cmd.txt",
        "env.txt",
        "start.txt",
        "config/config.toml",
        "check-config.txt",
        "imported-before.txt",
        "imported-after.txt",
        "stdout.log",
        "kokewm.log",
        "kokewm.pid",
        "notes.txt",
        "exit-code",
        "kernel.log",
        "coredumps.txt",
        "census.txt",
        "cleanup.txt",
        "summary.txt",
    ] {
        assert!(
            dir.join(file).exists(),
            "{file} in {}: {text}",
            dir.display()
        );
    }
    assert_eq!(fs::read_to_string(dir.join("exit-code")).unwrap(), "0\n");
    assert_eq!(
        fs::read_to_string(dir.join("config/config.toml")).unwrap(),
        config_before
    );
    assert_eq!(
        fs::read_to_string(session.config_dir().join("config.toml")).unwrap(),
        config_before,
        "the user's configuration is left as it was"
    );

    // The subject ran once, with the command the run shows and keeps.
    let config_dir = session.config_dir();
    let subject_runs = session.subject_runs();
    let shown_run = format!(
        "{SESSION_SUBJECT} --backend tty --config-dir {} --state-dir {} --cache-dir {} \
         --census-check",
        config_dir.display(),
        session.state_dir().display(),
        session.cache_dir().display()
    );
    assert!(
        matches!(&subject_runs[..], [run] if run.ends_with(&shown_run)),
        "{subject_runs:?}"
    );
    let kept = fs::read_to_string(dir.join("cmd.txt")).unwrap();
    let kept = command_argv(&format!("   command: {}", kept.trim_end()));
    let (wrapper, args) = split_at(&kept, SESSION_SUBJECT);
    assert_eq!(
        args,
        [
            "--backend",
            "tty",
            "--config-dir",
            config_dir.to_str().unwrap(),
            "--state-dir",
            session.state_dir().to_str().unwrap(),
            "--cache-dir",
            session.cache_dir().to_str().unwrap(),
            "--census-check"
        ]
    );
    let pid_file = dir.canonicalize().unwrap().join("kokewm.pid");
    assert!(
        wrapper.iter().any(|a| Path::new(a) == pid_file),
        "{pid_file:?} in {wrapper:?}"
    );
    let pid = fs::read_to_string(&pid_file).unwrap();
    assert!(pid.trim().parse::<u32>().is_ok(), "{pid:?}");
    let env = fs::read_to_string(session.artifacts.path("subject-env.txt")).unwrap();
    for var in ["KOKEWM_LOG=info", "RUST_BACKTRACE=1"] {
        assert!(env.lines().any(|l| l == var), "{var} in {env}");
    }
    assert!(
        !env.lines()
            .any(|l| l.starts_with("WAYLAND_DISPLAY=") || l.starts_with("DISPLAY=")),
        "{env}"
    );

    let census = fs::read_to_string(dir.join("census.txt")).unwrap();
    let rows: Vec<Vec<&str>> = census
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(
        rows,
        [
            vec![
                "time",
                "at",
                "n",
                "uptime_s",
                "rss_kib",
                "fds",
                "clients",
                "surfaces",
                "toplevels"
            ],
            vec![
                "01:15:00", "interval", "1", "900", "150000", "120", "5", "40", "6"
            ],
            vec![
                "01:30:00", "interval", "2", "1800", "151000", "121", "6", "44", "7"
            ],
            vec![
                "01:40:00", "exit", "3", "2400", "151200", "121", "6", "44", "7"
            ],
        ],
        "{census}"
    );

    let summary = fs::read_to_string(dir.join("summary.txt")).unwrap();
    for line in [
        "u4 (session): exit code 0".to_owned(),
        "how it ended: exiting on a binding".to_owned(),
        format!("build: {id}"),
        "census lines: 3 (2 every 15 minutes, 1 at the exit), over 40 min".to_owned(),
        "exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=2 device=destroyed"
            .to_owned(),
        "WARN lines: 1, ERROR lines: 0".to_owned(),
        "core dumps since the start: none".to_owned(),
        "notes: 0 lines".to_owned(),
    ] {
        assert!(summary.lines().any(|l| l == line), "{line:?} in {summary}");
    }
    assert!(!summary.contains("WARNING"), "{summary}");
    assert_eq!(
        fs::read_to_string(dir.join("imported-before.txt")).unwrap(),
        "WAYLAND_DISPLAY=wayland-1\nXDG_CURRENT_DESKTOP=Wayfire:wlroots\n"
    );
    assert!(text.contains(&summary), "the summary is shown: {text}");
}

/// A run whose systemd manager does not tell its environment starts nothing: with no
/// snapshot before, nothing could tell what kokewm's import changed, nor how to put it back.
#[test]
fn a_run_does_not_start_when_the_managers_environment_cannot_be_read() {
    let session = Session::new("u4_session_unreadable_manager");
    session.manager(&[None]);

    let (code, text) = session.run_entered("run.txt");

    assert_eq!(code, Some(1), "{text}");
    assert!(session.subject_runs().is_empty(), "{}", session.started());
    let dir = session.latest_run();
    let why = fs::read_to_string(dir.join("not-started.txt")).expect("not-started.txt");
    assert!(why.contains("systemd user manager"), "{why}");
    let summary = fs::read_to_string(dir.join("summary.txt")).unwrap();
    assert!(
        summary.lines().any(|l| l == "u4 (session): not started"),
        "{summary}"
    );
}

/// When the manager cannot tell its environment after the run, the summary says so and
/// gives no command: an empty snapshot would read as "kokewm left nothing" and advise
/// setting the variables of the snapshot before.
#[test]
fn the_summary_warns_when_the_managers_environment_cannot_be_read_after_the_run() {
    let session = Session::new("u4_session_unreadable_manager_after");
    session.manager(&[Some("HOME=/home/u\nWAYLAND_DISPLAY=wayland-1\n"), None]);

    let (code, text) = session.run_entered("run.txt");

    assert_eq!(code, Some(0), "{text}");
    assert_eq!(session.subject_runs().len(), 1, "{}", session.started());
    let dir = session.latest_run();
    assert_eq!(
        fs::read_to_string(dir.join("imported-before.txt")).unwrap(),
        "WAYLAND_DISPLAY=wayland-1\n"
    );
    assert!(!dir.join("imported-after.txt").exists());
    let summary = fs::read_to_string(dir.join("summary.txt")).unwrap();
    assert!(
        summary.contains("could not be read after the run"),
        "{summary}"
    );
    assert!(
        !summary.contains("still in systemd's environment"),
        "{summary}"
    );
    assert!(
        !summary
            .lines()
            .any(|l| l.starts_with("  systemctl --user set-environment")),
        "{summary}"
    );
}

/// The runtime directory, with the bus's stand-in socket, is a short sandbox's: a unix
/// address holds 107 bytes, and the artifacts' path grows with the test's name and the
/// worktree's depth (J-1043: this file's longest name failed under `target/wt-*`).
#[test]
fn the_bus_stand_in_fits_a_unix_address_whatever_the_tests_name() {
    let session = Session::new(&format!("u4_session_{}", "long_name_".repeat(6)));

    assert!(session.runtime.join("bus").exists());
}

/// A manager that has none of the variables kokewm imports gives empty snapshots, before
/// and after: the run starts, and nothing is left to put back.
#[test]
fn a_manager_without_the_variables_is_an_empty_snapshot() {
    let session = Session::new("u4_session_empty_snapshot");
    session.manager(&[Some("HOME=/home/u\n")]);

    let (code, text) = session.run_entered("run.txt");

    assert_eq!(code, Some(0), "{text}");
    assert_eq!(session.subject_runs().len(), 1, "{}", session.started());
    let dir = session.latest_run();
    for file in ["imported-before.txt", "imported-after.txt"] {
        assert_eq!(fs::read_to_string(dir.join(file)).unwrap(), "", "{file}");
    }
    let summary = fs::read_to_string(dir.join("summary.txt")).unwrap();
    assert!(!summary.contains("WARNING"), "{summary}");
}

/// The commands that put the variables back keep systemd's quoting of a value
/// (`show-environment` prints `KEY=$'value'` for a value with a `;`), so that the shell
/// hands `set-environment` the value itself.
#[test]
fn the_restore_advice_keeps_systemds_quoting() {
    let session = Session::new("u4_session_restore_quoting");
    session.manager(&[
        Some("QT_IM_MODULES=$'ibus;fcitx'\n"),
        Some("QT_IM_MODULES=$'wayland;fcitx'\n"),
    ]);

    let (code, text) = session.run_entered("run.txt");

    assert_eq!(code, Some(0), "{text}");
    let summary = fs::read_to_string(session.latest_run().join("summary.txt")).unwrap();
    let advice: Vec<&str> = summary
        .lines()
        .filter(|l| l.starts_with("  systemctl --user set-environment"))
        .collect();
    assert_eq!(
        advice,
        ["  systemctl --user set-environment QT_IM_MODULES=$'ibus;fcitx'"],
        "{summary}"
    );
    let rest = advice[0]
        .trim_start()
        .strip_prefix("systemctl --user ")
        .unwrap();
    let words = output(
        Command::new("bash")
            .arg("-c")
            .arg(format!("printf '%s\\n' {rest}")),
    );
    assert_eq!(
        stdout(&words),
        "set-environment\nQT_IM_MODULES=ibus;fcitx\n"
    );
}

/// The summary of a session that crashed: no line tells how it ended, the exit code names
/// the signal, the core dumps since the start are listed, and the variables kokewm imported
/// and could not put back are told with the commands that put them back.
#[test]
fn the_summary_of_a_crash_names_the_signal_and_the_core_dumps() {
    let artifacts = Artifacts::new("u4_session_crash_summary");
    artifacts.write(
        "kokewm.log",
        "2026-10-06T01:00:00.000000Z  INFO kokewm: kokewm starting build=b\n\
         2026-10-06T01:15:00.000000Z  INFO kokewm_core::app::census_curve: census at=interval n=1 uptime_s=900 rss_kib=1 fds=2 kinds=clients:3\n\
         2026-10-06T01:16:00.000000Z ERROR kokewm_core::app::tty: something failed\n",
    );
    artifacts.write(
        "coredumps.txt",
        "TIME                           PID  UID  GID SIG     COREFILE EXE                 SIZE\n\
         Tue 2026-10-06 10:16:01 JST 4242 1000 1000 SIGSEGV present  /usr/bin/kokewm  1.2M\n",
    );
    artifacts.write("notes.txt", "# header\n10:10 a note\n10:15 another\n");
    artifacts.write(
        "imported-before.txt",
        "WAYLAND_DISPLAY=wayland-1\nXDG_CURRENT_DESKTOP=Wayfire:wlroots\n",
    );
    artifacts.write(
        "imported-after.txt",
        "DISPLAY=:1\nWAYLAND_DISPLAY=kokewm-0\nXDG_CURRENT_DESKTOP=kokeWM\n",
    );
    let dir = artifacts.dir().to_str().unwrap().to_owned();
    let summary = sourced(
        &workspace().join(SCRIPT),
        "build=release\ncensus_table \"$1/kokewm.log\" >\"$1/census.txt\"\nsummarize \"$1\" 139",
        &[&dir],
    );
    artifacts.write("summary.txt", &summary);
    for line in [
        "u4 (release): exit code 139",
        "how it ended: no line tells; exit code 139 is signal 11 (a crash? see coredumps.txt)",
        "build: b",
        "census lines: 1 (1 every 15 minutes, 0 at the exit), over 15 min",
        "no exit line",
        "WARN lines: 0, ERROR lines: 1",
        "core dumps since the start (coredumpctl info PID tells more):",
        "  Tue 2026-10-06 10:16:01 JST 4242 1000 1000 SIGSEGV present  /usr/bin/kokewm  1.2M",
        "notes: 2 lines",
        "WARNING: the session's variables kokewm imported are still in systemd's environment",
        "  systemctl --user set-environment WAYLAND_DISPLAY=wayland-1",
        "  systemctl --user set-environment XDG_CURRENT_DESKTOP=Wayfire:wlroots",
        "  systemctl --user unset-environment DISPLAY",
    ] {
        assert!(summary.lines().any(|l| l == line), "{line:?} in {summary}");
    }
}
