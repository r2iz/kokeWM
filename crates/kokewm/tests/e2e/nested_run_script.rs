// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/nested-run.sh` driven from tests, without a desktop: its dry runs in a git
//! repository of its own, with a stand-in subject, stand-in programs and a socket of the
//! test's own as the host (so that the pre-checks pass and nothing reaches a desktop), and
//! its functions sourced in bash (the script runs nothing when sourced). Nothing here starts
//! kokewm, a bus or a client: the stand-ins record any start.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;
use crate::tty_run_script::{POLICY_HOST_SCRIPT, sourced};

/// The script, from the workspace root, and the one it asks for the tree's build ID.
const SCRIPT: &str = "scripts/nested-run.sh";
const BUILD_ID_SCRIPT: &str = "scripts/tty-run.sh";
/// The subject and its BUILD file, as the script names them.
const SUBJECT: &str = "target/tty-subject/session/kokewm";
const BUILD_FILE: &str = "target/tty-subject/BUILD";
/// The programs the pre-checks of U1 and U3 look for.
const PROGRAMS: [&str; 8] = [
    "foot",
    "gtk4-demo",
    "vkcube",
    "weston-simple-dmabuf-feedback",
    "firefox",
    "thunar",
    "dbus-daemon",
    "perl",
];
/// What the script must not see: a desktop session, its runtime directory, a log filter.
const UNSET: [&str; 6] = [
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "KOKEWM_LOG",
];
/// The run directory a dry run shows (it has no time yet).
const DRY_RUN_DIR: &str = "target/nested-runs/YYYYmmdd-HHMMSS";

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

/// A copy of the workspace's scripts in a git repository of its own, with a subject built
/// from its tree, stand-ins for the programs, and a socket that stands for the desktop's.
struct ScriptRepo {
    artifacts: Artifacts,
    root: PathBuf,
    /// The stand-in programs, before `PATH`.
    bin: PathBuf,
    /// Where the subject and the stand-ins note each start.
    started: PathBuf,
    host: PathBuf,
    _listener: UnixListener,
}

impl ScriptRepo {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let root = artifacts.path("repo");
        for script in [SCRIPT, BUILD_ID_SCRIPT, POLICY_HOST_SCRIPT] {
            let to = root.join(script);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(workspace().join(script), &to)
                .unwrap_or_else(|e| panic!("cannot copy {script}: {e}"));
        }
        let host = artifacts.path("host.sock");
        let listener = UnixListener::bind(&host).expect("the host's stand-in socket");
        let repo = Self {
            bin: artifacts.path("bin"),
            started: artifacts.path("started.log"),
            artifacts,
            root,
            host,
            _listener: listener,
        };
        repo.git(&["init", "-q"]);
        // As in the workspace, what the runs and builds write is not part of the tree.
        fs::write(repo.root.join(".git/info/exclude"), "target/\n").unwrap();
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "-m", "the scripts"]);
        let id = repo.build_id();
        let record = format!("echo \"$0 $*\" >>'{}'\n", repo.started.display());
        write(
            &repo.root.join(SUBJECT),
            &format!(
                "#!/bin/sh\n# not kokewm, built as {id}\n\
                 if [ \"$1\" = --reap-leftovers ]; then : >\"$2\"; shift 3; exec \"$@\"; fi\n{record}"
            ),
            0o755,
        );
        write(&repo.root.join(BUILD_FILE), &format!("{id}\n"), 0o644);
        for program in PROGRAMS {
            write(
                &repo.bin.join(program),
                &format!("#!/bin/sh\n{record}"),
                0o755,
            );
        }
        repo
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

    /// `program` without a desktop, with the stand-ins first in `PATH` and the test's socket
    /// as the host.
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
            .env("WAYLAND_DISPLAY", &self.host)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .current_dir(&self.root)
            .stdin(Stdio::null());
        command
    }

    /// The script's dry run with `args`: its output, also kept as the artifact `name`.
    fn dry_run(&self, name: &str, args: &[&str]) -> (Option<i32>, String) {
        let out = output(
            self.command(&self.root.join(SCRIPT))
                .arg("--dry-run")
                .args(args),
        );
        let text = stdout(&out);
        self.artifacts.write(
            name,
            format!("{text}\n{}", String::from_utf8_lossy(&out.stderr)),
        );
        (out.status.code(), text)
    }

    /// Every path in the repository but git's own, with its size.
    fn files(&self) -> Vec<(PathBuf, u64)> {
        fn walk(dir: &Path, root: &Path, into: &mut Vec<(PathBuf, u64)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path == root.join(".git") {
                    continue;
                }
                let meta = fs::symlink_metadata(&path).unwrap();
                into.push((path.strip_prefix(root).unwrap().to_owned(), meta.len()));
                if meta.is_dir() {
                    walk(&path, root, into);
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.root, &self.root, &mut files);
        files.sort();
        files
    }

    /// What was started: nothing, for a dry run.
    fn started(&self) -> String {
        fs::read_to_string(&self.started).unwrap_or_default()
    }
}

/// The pre-check lines of a dry run's output.
fn prechecks(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("  ok    ") || l.starts_with("  FAIL  "))
        .collect()
}

/// The longest runtime directory the script takes (kokewm's IPC socket in it).
const MAX_RUNTIME_DIR_LEN: usize = 84;

/// Checks the pre-checks of a dry run in `repo` whose run directory is called `name`: all
/// pass, but the length of the runtime directory, which follows where the test's artifacts
/// are. Returns the exit code the dry run must have.
fn assert_prechecks(text: &str, repo: &ScriptRepo, name: &str, programs: &str) -> i32 {
    let root = repo.root.canonicalize().unwrap();
    let rt = format!("{}/{DRY_RUN_DIR}-{name}/rt", root.display());
    let fits = rt.len() <= MAX_RUNTIME_DIR_LEN;
    let length = format!(
        "the runtime directory is short enough for kokewm's sockets ({} of at most \
         {MAX_RUNTIME_DIR_LEN} bytes)",
        rt.len()
    );
    let checks = prechecks(text);
    let mut expected = vec![format!("  ok    {programs} are installed")];
    expected.push(format!(
        "  {}{length}",
        if fits { "ok    " } else { "FAIL  " }
    ));
    for line in &expected {
        assert!(checks.contains(&line.as_str()), "{line} in {text}");
    }
    let others: Vec<&&str> = checks.iter().filter(|l| !l.ends_with(&length)).collect();
    assert!(
        others.iter().all(|l| l.starts_with("  ok    ")),
        "{others:?}"
    );
    if fits { 0 } else { 1 }
}

/// The argv of the dry run's one `command:` line: the script prints it with `printf %q`,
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

/// The arguments kokewm gets in `argv`, after the subject, and what comes before it.
fn split_at_subject(argv: &[String]) -> (&[String], &[String]) {
    let subject = argv
        .iter()
        .position(|a| a == SUBJECT)
        .unwrap_or_else(|| panic!("no subject in {argv:?}"));
    (&argv[..subject], &argv[subject + 1..])
}

/// Whether `args` holds `wanted` in a row.
fn holds(args: &[String], wanted: &[&str]) -> bool {
    args.windows(wanted.len()).any(|w| w == wanted)
}

/// kokewm takes `args` as a session's command line.
fn assert_kokewm_takes(args: &[String]) {
    let argv = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
    if let Err(e) = kokewm_core::app::LaunchConfig::parse(argv) {
        panic!("kokewm refuses {args:?}: {e}");
    }
}

/// The file the output shows as `path:` followed by its lines, each after `   | `.
fn shown_file(text: &str, path: &str) -> String {
    let heading = format!("   {path}:");
    let mut lines = text.lines().skip_while(|l| *l != heading);
    assert!(lines.next().is_some(), "no {heading} in {text}");
    let mut file: String = lines
        .map_while(|l| l.strip_prefix("   | "))
        .collect::<Vec<_>>()
        .join("\n");
    file.push('\n');
    file
}

/// What `kokewm --check-config --config-dir dir` says: its exit code and output.
fn kokewm_check_config(dir: &Path) -> (i32, String) {
    let argv = ["kokewm", "--check-config", "--config-dir"]
        .map(OsString::from)
        .into_iter()
        .chain([dir.as_os_str().to_owned()]);
    let layout = kokewm_core::app::InstallLayout::default();
    let Ok(kokewm_core::app::Command::CheckConfig(check)) =
        kokewm_core::app::Command::parse(argv, layout)
    else {
        panic!("--check-config is not a check");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = check.run(&mut out, &mut err);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
    (code, said)
}

/// The lines of each `header` section of `config` (up to the next header), without the
/// blank and comment lines.
fn sections<'a>(config: &'a str, header: &str) -> Vec<Vec<&'a str>> {
    let mut found = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in config.lines() {
        if line.starts_with('[') {
            found.extend(current.take());
            if line == header {
                current = Some(Vec::new());
            }
        } else if let Some(lines) = &mut current
            && !line.is_empty()
            && !line.starts_with('#')
        {
            lines.push(line);
        }
    }
    found.extend(current);
    found
}

/// The one `header` section of `config`.
fn section<'a>(config: &'a str, header: &str) -> Vec<&'a str> {
    let mut all = sections(config, header);
    assert_eq!(all.len(), 1, "one {header} in {config}");
    all.remove(0)
}

/// The config.toml of a U3 run in `dir`: the user's keyboard (plan 1.3), Mod through the
/// host's shortcuts inhibitor, appendix A's default bindings, the default cursor, no input
/// method and no X (they are U3b's and S5's), and the four clients, Firefox with a
/// throwaway profile in the run's directory. kokewm takes it.
fn assert_u3_config(config: &str, dir: &str, artifacts: &Artifacts) {
    let keyboard = section(config, "[input.keyboard]");
    for line in [
        r#"layout = "jp""#,
        r#"model = "pc105""#,
        "repeat = { delay_ms = 400, rate_hz = 40 }",
    ] {
        assert!(keyboard.contains(&line), "{line} in {keyboard:?}");
    }
    let bindings = section(config, "[bindings]");
    for line in [
        r#"mod = "auto""#,
        r#""Mod+Shift+E" = "exit""#,
        r#""Mod+Return" = { spawn = ["alacritty"] }"#,
        r#""Mod+R" = { spawn = ["wofi", "--show", "drun"] }"#,
        r#""Mod+Shift+Return" = { spawn = ["wofi", "--show", "run"] }"#,
        r#""Mod+F" = { spawn = ["dolphin"] }"#,
        r#""Mod+Shift+Escape" = { spawn = ["swaylock"], when_locked = true }"#,
    ] {
        assert!(bindings.contains(&line), "{line} in {bindings:?}");
    }
    assert!(
        section(config, "[cursor]").contains(&r#"theme = "default""#),
        "{config}"
    );
    for off in ["[ime]", "[xwayland]"] {
        assert_eq!(section(config, off), ["enabled = false"], "{off}");
    }
    let startup: Vec<Vec<&str>> = sections(config, "[[startup]]");
    let commands = [
        r#"command = ["foot", "--config=/dev/null", "sh"]"#.to_owned(),
        r#"command = ["env", "GTK_A11Y=none", "gtk4-demo"]"#.to_owned(),
        format!(
            r#"command = ["firefox", "--no-remote", "--profile", "{dir}/ff", "{dir}/page.html"]"#
        ),
        format!(r#"command = ["thunar", "{dir}"]"#),
    ];
    assert_eq!(
        startup,
        commands
            .iter()
            .map(|c| vec![c.as_str()])
            .collect::<Vec<_>>()
    );

    let check = artifacts.path("check");
    fs::create_dir_all(&check).unwrap();
    fs::write(check.join("config.toml"), config).unwrap();
    let (code, said) = kokewm_check_config(&check);
    assert_eq!(code, 0, "kokewm refuses the config: {said}");
    assert!(said.contains(": ok"), "{said}");
}

/// The dry run of U3 (`--interactive`) shows everything a real run does, starts nothing and
/// writes nothing: its pre-checks (with U3's clients), kokewm's command (the session's
/// config, state and cache directories in the run's directory, about 40 minutes, U1's
/// validation and census checks, no `--run` clients), the files the run writes
/// (config.toml, which kokewm takes, the throwaway profile's prefs and the test page) and
/// where to edit the configuration.
#[test]
fn the_interactive_dry_run_shows_the_u3_session_and_writes_nothing() {
    let repo = ScriptRepo::new("nested_run_u3_dry_run");
    let before = repo.files();
    let (code, text) = repo.dry_run("u3.txt", &["--interactive"]);
    assert_eq!(repo.files(), before, "the dry run wrote: {text}");
    assert_eq!(repo.started(), "", "the dry run started something: {text}");
    let programs = "foot gtk4-demo firefox thunar dbus-daemon perl";
    let expected = assert_prechecks(&text, &repo, "u3-all", programs);
    assert_eq!(code, Some(expected), "{text}");
    assert!(
        text.contains("\n== nested --interactive --modifiers all\n"),
        "{text}"
    );

    let argv = command_argv(&text);
    let (wrapper, args) = split_at_subject(&argv);
    let root = repo.root.canonicalize().unwrap();
    let dir = format!("{}/{DRY_RUN_DIR}-u3-all", root.display());
    for flags in [
        &["--backend", "nested"][..],
        &["--modifiers", "all"],
        &["--config-dir", &format!("{dir}/config")],
        &["--state-dir", &format!("{dir}/state")],
        &["--cache-dir", &format!("{dir}/cache")],
        &["--exit-after", "2400s"],
        &["--validation", "fatal"],
        &["--census-check"],
        &["--stats", &format!("{dir}/stats.log")],
    ] {
        assert!(holds(args, flags), "{flags:?} in {args:?}");
    }
    assert!(!args.iter().any(|a| a == "--run"), "no --run in {args:?}");
    assert!(
        holds(wrapper, &["--signal=TERM", "--kill-after=15s", "2430s"]),
        "{wrapper:?}"
    );
    let host = format!("WAYLAND_DISPLAY={}", repo.host.display());
    for var in [host.as_str(), &format!("XDG_RUNTIME_DIR={dir}/rt")] {
        assert!(wrapper.iter().any(|a| a == var), "{var} in {wrapper:?}");
    }
    assert_kokewm_takes(args);

    let shown = format!("{DRY_RUN_DIR}-u3-all");
    let config = shown_file(&text, &format!("{shown}/config/config.toml"));
    assert_u3_config(&config, &dir, &repo.artifacts);
    let prefs = shown_file(&text, &format!("{shown}/ff/user.js"));
    assert!(
        prefs.contains(r#"user_pref("browser.shell.checkDefaultBrowser", false);"#),
        "{prefs}"
    );
    let page = shown_file(&text, &format!("{shown}/page.html"));
    assert!(page.contains("<textarea"), "{page}");
    assert!(
        text.contains(&format!(
            "kokeWM reads {shown}/config/config.toml again each time it is saved"
        )),
        "{text}"
    );
}

/// Without `--interactive` the dry run is U1's as before: its programs, its four `--run`
/// clients, 20 minutes, and no config directory of its own.
#[test]
fn the_dry_run_without_interactive_is_still_u1() {
    let repo = ScriptRepo::new("nested_run_u1_dry_run");
    let before = repo.files();
    let (code, text) = repo.dry_run("u1.txt", &["--modifiers", "linear"]);
    assert_eq!(repo.files(), before, "the dry run wrote: {text}");
    assert_eq!(repo.started(), "", "the dry run started something: {text}");
    let programs = "foot gtk4-demo vkcube weston-simple-dmabuf-feedback dbus-daemon perl";
    let expected = assert_prechecks(&text, &repo, "linear", programs);
    assert_eq!(code, Some(expected), "{text}");
    assert!(text.contains("\n== nested --modifiers linear\n"), "{text}");
    let argv = command_argv(&text);
    let (wrapper, args) = split_at_subject(&argv);
    assert!(holds(args, &["--exit-after", "1200s"]), "{args:?}");
    assert!(holds(args, &["--modifiers", "linear"]), "{args:?}");
    assert!(holds(wrapper, &["1230s"]), "{wrapper:?}");
    assert_eq!(args.iter().filter(|a| *a == "--run").count(), 4, "{args:?}");
    for flag in ["--config-dir", "--state-dir", "--cache-dir"] {
        assert!(!args.iter().any(|a| a == flag), "{flag} in {args:?}");
    }
    assert!(!text.contains("config.toml"), "{text}");
    assert_kokewm_takes(args);
}

/// A real U3 run writes, in its directory, the very files its dry run shows, and kokewm
/// takes the configuration it writes.
#[test]
fn an_interactive_run_writes_the_files_it_shows() {
    let artifacts = Artifacts::new("nested_run_u3_session_files");
    let dir = artifacts.path("run");
    let shown = sourced(
        &workspace().join(SCRIPT),
        "interactive=true\nwrite_session \"$1\" && show_session \"$1\"",
        &[dir.to_str().unwrap()],
    );
    artifacts.write("shown.txt", &shown);
    let dir_shown = dir
        .strip_prefix(workspace().canonicalize().unwrap())
        .unwrap()
        .display()
        .to_string();
    for file in ["config/config.toml", "ff/user.js", "page.html"] {
        let written = fs::read_to_string(dir.join(file))
            .unwrap_or_else(|e| panic!("{file} is not written: {e}: {shown}"));
        assert_eq!(
            shown_file(&shown, &format!("{dir_shown}/{file}")),
            written,
            "{file}"
        );
    }
    let config = fs::read_to_string(dir.join("config/config.toml")).unwrap();
    assert_u3_config(&config, dir.to_str().unwrap(), &artifacts);
}

/// The summary tells how the run ended, an exit by the binding included; the Mod kokeWM
/// chose and how often the host passed its shortcuts; the configuration's reloads; and how
/// the clients that the configuration and its bindings started ended.
#[test]
fn the_summary_tells_the_exit_by_a_binding_the_mod_and_the_reloads() {
    let artifacts = Artifacts::new("nested_run_summary");
    let lines = [
        "2026-10-04T10:00:00.000000Z  INFO kokewm: kokewm starting build=t",
        "2026-10-04T10:00:00.100000Z  INFO kokewm_core::app::nested: the Mod key of the nested mode mod_key=Super",
        "2026-10-04T10:00:01.000000Z DEBUG kokewm_core::backend::nested::host: the host leaves its shortcuts to the window",
        "2026-10-04T10:00:05.000000Z DEBUG kokewm_core::backend::nested::host: the host takes its shortcuts again",
        "2026-10-04T10:00:06.000000Z DEBUG kokewm_core::backend::nested::host: the host leaves its shortcuts to the window",
        "2026-10-04T10:01:00.000000Z  INFO kokewm_core::app::config: configuration reloaded",
        "2026-10-04T10:02:00.000000Z  WARN kokewm_core::app::config: the configuration is not reloaded; the current one stays error=x",
        "2026-10-04T10:03:00.000000Z  INFO kokewm_core::app::config: configuration reloaded",
        "2026-10-04T10:03:10.000000Z  INFO kokewm_core::app::services: started client pid=41 service=Startup(0)",
        "2026-10-04T10:03:20.000000Z  INFO kokewm_core::app::services: started client pid=42 program=\"foot\"",
        "2026-10-04T10:03:30.000000Z  INFO kokewm_core::app::services: program exited pid=42 status=Exited(Pid(42), 0)",
        "2026-10-04T10:03:40.000000Z  INFO kokewm_core::app::services: service exited pid=41 service=Startup(0) status=Exited(Pid(41), 1)",
        "2026-10-04T10:04:00.000000Z  INFO kokewm_core::app::actions: exiting on a binding",
    ];
    artifacts.write("kokewm.log", lines.join("\n") + "\n");
    artifacts.write("steps.log", "# header\n");
    let summary = sourced(
        &workspace().join(SCRIPT),
        "tree_id=t\ninteractive=true\nsummarize \"$1\" all 0",
        &[artifacts.dir().to_str().unwrap()],
    );
    artifacts.write("summary.txt", &summary);
    for line in [
        "nested --interactive --modifiers all: exit code 0",
        "how it ended: exiting on a binding",
        "kokeWM's Mod: Super; the host passed its shortcuts to kokeWM's window 2 times and took them back 1 times",
        "configuration reloads: 2 applied, 1 refused (the current one stayed)",
        "clients started: 2",
        "program exited pid=42 status=Exited(Pid(42), 0)",
        "service exited pid=41 service=Startup(0) status=Exited(Pid(41), 1)",
    ] {
        assert!(summary.lines().any(|l| l == line), "{line} in {summary}");
    }
    assert!(
        !summary.contains("WARNING: kokewm ended on a signal"),
        "{summary}"
    );
}
