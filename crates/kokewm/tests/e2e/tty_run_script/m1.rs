// SPDX-License-Identifier: GPL-3.0-or-later
//! The runs of kokewm without a session in `scripts/tty-run.sh` (M1's check, smoke,
//! pattern-*, flips600 and the others on `--connector`): each reads a copy of the user's
//! configuration made in its own directory, whose import of the session's environment is off
//! (its bus is its own: the user's 2026-12-04 answer to J-12074) and which starts none of the
//! user's `[[startup]]` programs (the user's answer to J-12094 (2)); and `run_one`'s check
//! before a run starts, for a run of a session too. The user's home is the test's: nothing
//! here reads the real one.

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use super::sessions::{kokewm_check_config, section};
use super::{SUBJECT, ScriptRepo, command, commands, holds, kokewm_args, sourced, stdout};
use crate::artifacts::Artifacts;

/// The head of every copy's config.toml: no `[[startup]]` program, and a form of one the
/// script does not read refused by kokewm (an array given twice).
const NO_STARTUP: &str =
    "startup = [] # tty-run.sh: a run without a session starts none of your startup programs\n";

/// The user's config.toml in the tests: a table of its own and the import on, as in the
/// user's own session.
const USER_CONFIG: &str = "# The user's own.\n[cursor]\ntheme = \"default\"\nsize = 24\n\n\
                           [session]\n# On in the user's session.\nimport_environment = true\n";
/// The user's outputs.toml in the tests.
const USER_OUTPUTS: &str = "[[output]]\nmatch = { connector = \"DP-2\" }\n\
                            mode = \"3840x2160@144\"\nposition = [0, 0]\nscale = 1.5\n";

/// A home whose `.config/kokewm` holds `files` (none: no directory), in the artifacts.
fn home(artifacts: &Artifacts, files: &[(&str, &str)]) -> PathBuf {
    let home = artifacts.path("home");
    fs::create_dir_all(&home).unwrap();
    for (name, contents) in files {
        let path = home.join(".config/kokewm").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    home
}

/// The lines of the TOML text's `[session]` table, without blank and comment lines.
fn session_table(toml: &str) -> Vec<&str> {
    toml.lines()
        .skip_while(|l| *l != "[session]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// kokewm's arguments in the command `command_of` makes for `run` in directory `dir`, given
/// in the repository's script.
fn command_of(repo: &ScriptRepo, run: &str, dir: &Path) -> Vec<String> {
    let argv = sourced(
        &repo.script(),
        "spec \"$1\" \"$2\" && command_of \"$2\" && printf '%s\\n' \"${cmd[@]}\"",
        &[run, dir.to_str().unwrap()],
    );
    let argv: Vec<String> = argv.lines().map(str::to_owned).collect();
    kokewm_args(&argv)
        .unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"))
        .to_vec()
}

/// A subject that notes each call (`kokewm.calls` beside it) and answers `--check-config`
/// with `refuses` deciding its exit code.
fn subject(repo: &ScriptRepo, refuses: bool) {
    let (said, code) = if refuses {
        ("config.toml: refused", 1)
    } else {
        ("config.toml: ok", 0)
    };
    repo.write(
        SUBJECT,
        &format!(
            "#!/bin/sh\necho \"$*\" >>\"$0.calls\"\n\
             [ \"$1\" != --check-config ] || {{ echo '{said}'; exit {code}; }}\nexit 0\n"
        ),
        0o755,
    );
}

/// The calls the subject of `subject` noted.
fn subject_calls(repo: &ScriptRepo) -> String {
    fs::read_to_string(repo.root.join(format!("{SUBJECT}.calls"))).unwrap_or_default()
}

/// `copy_config_for_run` for a run in `dir` of the repository's script, with `home` as
/// `HOME` and `config_home` as `XDG_CONFIG_HOME` (none: unset): the copy's directory, made
/// without a word.
fn copy(repo: &ScriptRepo, home: &Path, config_home: Option<&str>, dir: &Path) -> PathBuf {
    let said = sourced(
        &repo.script(),
        "export HOME=\"$1\"\nif [[ -n $3 ]]; then export XDG_CONFIG_HOME=\"$3\"; else unset \
         XDG_CONFIG_HOME; fi\ncopy_config_for_run \"$2\" 2>&1; echo \"status $?\"",
        &[
            home.to_str().unwrap(),
            dir.to_str().unwrap(),
            config_home.unwrap_or(""),
        ],
    );
    assert_eq!(said, "status 0\n", "{}", dir.display());
    dir.join("config")
}

/// J-12074 Q1 (the user's 「回だけの写し (Recommended)」): a run of kokewm without a session
/// (here the check of M1) gives kokewm `--config-dir` in its own directory beside its
/// `--connector`, in the command it runs and in the one its dry run shows (which says what it
/// would copy and writes nothing). Before it starts, that directory gets a copy of the user's
/// configuration whose `[session]` turns the import off, the rest as the user's, which the
/// subject checks and kokewm takes; the user's files stay as they were. A copy the subject
/// refuses is not run.
#[test]
fn a_run_without_a_session_reads_a_copy_of_the_users_config_without_the_import() {
    let artifacts = Artifacts::new("tty_run_m1_config_copy");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(
        &artifacts,
        &[("config.toml", USER_CONFIG), ("outputs.toml", USER_OUTPUTS)],
    );
    let user = home.join(".config/kokewm");
    let run = artifacts.path("run");
    let config = run.join("config");

    let args = command_of(&repo, "check", &run);
    assert!(
        holds(&args, &["--config-dir", config.to_str().unwrap()]),
        "kokewm does not read the run's copy {}: {args:?}",
        config.display()
    );
    assert!(holds(&args, &["--connector", "DP-2"]), "{args:?}");
    assert!(holds(&args, &["--tty-check"]), "{args:?}");

    let out = repo.run_with(&["--dry-run", "check"], &[("HOME", home.as_os_str())]);
    let text = stdout(&out);
    artifacts.write("check.txt", &text);
    assert!(
        !repo.root.join("target/tty-runs").exists(),
        "the dry run wrote nothing: {text}"
    );
    let dry_dir = "target/tty-runs/YYYYmmdd-HHMMSS-check";
    let root = repo.root.canonicalize().unwrap();
    let [(_, argv)] = &commands(&text)[..] else {
        panic!("one command: {text}");
    };
    let args = kokewm_args(argv).expect("the subject");
    assert!(
        holds(
            args,
            &[
                "--config-dir",
                &format!("{}/{dry_dir}/config", root.display())
            ]
        ),
        "{args:?}"
    );
    assert!(holds(args, &["--connector", "DP-2"]), "{args:?}");
    let parsed = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
    if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
        panic!("kokewm refuses {args:?}: {e}");
    }
    let shown = section(&text, "check");
    for said in [
        format!(
            "copies config.toml and outputs.toml of {} into {dry_dir}/config/",
            user.display()
        ),
        "a dry run reads none of it".to_owned(),
        "import_environment = false".to_owned(),
        "no [[startup]] program".to_owned(),
        "--check-config".to_owned(),
    ] {
        assert!(shown.contains(&said), "{said:?} in {shown}");
    }

    subject(&repo, false);
    let problem = |run: &Path| {
        sourced(
            &repo.script(),
            "export HOME=\"$1\"\nunset XDG_CONFIG_HOME\nmkdir -p \"$2\"\n\
             spec check \"$2\" && sessionless_run_problem \"$2\"; echo \"status $?\"",
            &[home.to_str().unwrap(), run.to_str().unwrap()],
        )
    };
    assert_eq!(problem(&run), "status 0\n");
    assert_eq!(
        subject_calls(&repo),
        format!("--check-config --config-dir {}\n", config.display())
    );
    let copied = fs::read_to_string(config.join("config.toml")).unwrap();
    artifacts.write("copied-config.toml", &copied);
    assert_eq!(
        session_table(&copied),
        ["import_environment = false"],
        "{copied}"
    );
    let rest = copied
        .strip_prefix(NO_STARTUP)
        .unwrap_or_else(|| panic!("no [[startup]] program: {copied}"));
    assert_eq!(
        rest.replace("import_environment = false", "import_environment = true"),
        USER_CONFIG,
        "the rest is the user's"
    );
    assert_eq!(
        fs::read_to_string(config.join("outputs.toml")).unwrap(),
        USER_OUTPUTS
    );
    assert_eq!(
        fs::read_to_string(user.join("config.toml")).unwrap(),
        USER_CONFIG
    );
    assert_eq!(
        fs::read_to_string(user.join("outputs.toml")).unwrap(),
        USER_OUTPUTS
    );
    let (code, said) = kokewm_check_config(&config);
    assert_eq!(code, 0, "kokewm refuses the copy: {said}");
    assert!(said.contains("config.toml: ok"), "{said}");

    subject(&repo, true);
    let refused = artifacts.path("refused");
    let said = problem(&refused);
    assert!(
        said.contains("the subject refuses the run's copy of your configuration")
            && said.contains("check-config.txt"),
        "{said}"
    );
    assert!(said.ends_with("status 1\n"), "{said}");
    assert_eq!(
        fs::read_to_string(refused.join("check-config.txt")).unwrap(),
        "config.toml: refused\n"
    );
}

/// The copy turns the import off whatever the user's directory holds: a config.toml without
/// `[session]` gets the table added, a `[session]` without the key gets it, a dotted
/// `session.import_environment` before any table is set, and with no directory at all the
/// copy is that table alone. It is made of the directory kokewm reads: `$XDG_CONFIG_HOME`'s
/// when that is absolute, `$HOME/.config`'s when it is relative (kokewm drops it); links
/// are followed, so the copy holds files of its own.
#[test]
fn the_copy_turns_the_import_off_whatever_the_user_has() {
    let artifacts = Artifacts::new("tty_run_m1_config_copy_cases");
    let repo = ScriptRepo::new(&artifacts);
    let run = |name: &str| artifacts.path(name);

    let cursor = "[cursor]\nsize = 24\n";
    let home = home(&artifacts, &[("config.toml", cursor)]);
    let copied = copy(&repo, &home, None, &run("no-table"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    assert_eq!(
        toml,
        format!("{NO_STARTUP}{cursor}\n[session]\nimport_environment = false\n")
    );
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "{said}");

    let empty_table = "[session]\n# nothing yet\n\n[cursor]\nsize = 24\n";
    fs::write(home.join(".config/kokewm/config.toml"), empty_table).unwrap();
    let copied = copy(&repo, &home, None, &run("empty-table"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    assert_eq!(
        toml,
        format!(
            "{NO_STARTUP}[session]\nimport_environment = false\n# nothing yet\n\n[cursor]\nsize = 24\n"
        )
    );

    let dotted = "session.import_environment = true\n\n[cursor]\nsize = 24\n";
    fs::write(home.join(".config/kokewm/config.toml"), dotted).unwrap();
    let copied = copy(&repo, &home, None, &run("dotted"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    assert_eq!(
        toml,
        format!("{NO_STARTUP}session.import_environment = false\n\n[cursor]\nsize = 24\n")
    );
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "{said}");

    let nobody = artifacts.path("nobody");
    fs::create_dir_all(&nobody).unwrap();
    let copied = copy(&repo, &nobody, None, &run("none"));
    let names: Vec<_> = fs::read_dir(&copied)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["config.toml"]);
    assert_eq!(
        fs::read_to_string(copied.join("config.toml")).unwrap(),
        format!("{NO_STARTUP}[session]\nimport_environment = false\n")
    );
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "{said}");

    // A relative XDG_CONFIG_HOME, against the script's working directory (the repository).
    fs::write(home.join(".config/kokewm/config.toml"), "# home\n").unwrap();
    let relative = repo.root.join("cfg/kokewm/config.toml");
    fs::create_dir_all(relative.parent().unwrap()).unwrap();
    fs::write(&relative, "# relative\n").unwrap();
    let copied = copy(&repo, &home, Some("cfg"), &run("relative"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    assert!(toml.starts_with(&format!("{NO_STARTUP}# home\n")), "{toml}");

    let absolute = artifacts.path("xdg");
    fs::create_dir_all(absolute.join("kokewm")).unwrap();
    let links = [
        (
            "config.toml",
            USER_CONFIG,
            artifacts.path("linked-config.toml"),
        ),
        (
            "outputs.toml",
            USER_OUTPUTS,
            artifacts.path("linked-outputs.toml"),
        ),
    ];
    for (name, contents, target) in &links {
        fs::write(target, contents).unwrap();
        symlink(target, absolute.join("kokewm").join(name)).unwrap();
    }
    let copied = copy(&repo, &home, absolute.to_str(), &run("absolute"));
    for (name, contents, target) in &links {
        let path = copied.join(name);
        assert!(
            !fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink(),
            "{name}: the link is followed"
        );
        assert_eq!(fs::read_to_string(target).unwrap(), *contents, "{name}");
    }
    assert_eq!(
        session_table(&fs::read_to_string(copied.join("config.toml")).unwrap()),
        ["import_environment = false"]
    );
    assert_eq!(
        fs::read_to_string(copied.join("outputs.toml")).unwrap(),
        USER_OUTPUTS
    );
}

/// `run_one` of the run `run` (M1's check, or a run of a session) in the repository's
/// script, with `home` as `HOME`, SIGINT's default action (so that the script can trap it)
/// and Enter typed, in a process group of its own (so that a stand-in's `kill -INT 0`, as a
/// Ctrl+C reaches the terminal's group, reaches only the script and its children): its
/// output. Nothing here starts kokewm or a bus: the subject (also the reaper kokewm would run
/// under) is the test's, the bus and the system's helpers are stand-ins, and `stand_ins`
/// (bash) may stand in for more.
fn run_one_of(
    artifacts: &Artifacts,
    repo: &ScriptRepo,
    home: &Path,
    run: &str,
    stand_ins: &str,
) -> Output {
    let mut child = command("env")
        .args(["--default-signal=INT", "bash", "-c"])
        .arg(
            r#"source "$1" || exit 99
export HOME=$2
unset XDG_CONFIG_HOME
tree_id=stand-in
# The test's run directory is longer than a socket's path may be; nothing binds one here.
die() { echo "die: $*"; }
start_bus() { echo "start_bus"; return 1; }
stop_bus() { :; }
clock_line() { :; }
snapshot_state() { :; }
snapshot_session() { :; }
settle_state() { :; }
desktop_log() { :; }
journalctl() { :; }
start_hotplug() { :; }
stop_hotplug() { :; }
flush_input() { :; }
sleep() { :; }
eval "$3"
run_one "$4" "" ""
echo "run_one $rc""#,
        )
        .arg("bash")
        .arg(repo.script())
        .arg(home)
        .arg(stand_ins)
        .arg(run)
        .current_dir(&repo.root)
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bash runs");
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    let out = child.wait_with_output().unwrap();
    artifacts.write("said.txt", &out.stdout);
    artifacts.write("stderr.txt", &out.stderr);
    assert_ne!(out.status.code(), Some(99), "{out:?}");
    out
}

/// The run itself: `run_one` makes the copy before kokewm starts and does not start a run
/// whose copy the subject refuses, saying why.
#[test]
fn a_run_without_a_session_does_not_start_on_a_copy_the_subject_refuses() {
    let artifacts = Artifacts::new("tty_run_m1_refused_copy");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    subject(&repo, true);
    let said = stdout(&run_one_of(&artifacts, &repo, &home, "check", ""));
    assert!(
        said.contains("not started: the subject refuses the run's copy of your configuration"),
        "{said}"
    );
    assert!(said.ends_with("run_one 1\n"), "{said}");
    let calls = subject_calls(&repo);
    let runs_dir = format!("{}/target/tty-runs/", repo.root.display());
    assert!(
        calls.starts_with(&format!("--check-config --config-dir {runs_dir}"))
            && calls.lines().count() == 1,
        "only the check (of an absolute directory, as kokewm takes), no kokewm: {calls}"
    );
    let runs: Vec<_> = fs::read_dir(repo.root.join("target/tty-runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let [dir] = &runs[..] else {
        panic!("one run: {runs:?}");
    };
    let copied = fs::read_to_string(dir.join("config/config.toml")).unwrap();
    assert_eq!(session_table(&copied), ["import_environment = false"]);
}

/// J-12094 (2) (the user's 「写しから外す (Recommended)」): the copy keeps none of the user's
/// `[[startup]]` programs (as the user's own: waybar, a mail client on its real profile), so
/// a run without a session starts none of them; every other line is the user's, byte for
/// byte. Its head says `startup = []`, so that a form of one the script does not read (a
/// quoted `[["startup"]]`, a root `startup = [...]`) makes kokewm refuse the copy instead.
#[test]
fn a_run_without_a_session_starts_none_of_the_users_startup_programs() {
    let artifacts = Artifacts::new("tty_run_m1_no_startup");
    let repo = ScriptRepo::new(&artifacts);
    let before = "# The user's own.\n[cursor]\ntheme = \"default\"\n\n\
                  [outputs]\nhdr_max_refresh_hz = 160\n\n";
    let entries = "[[startup]]\ncommand = [\"waybar\"]\nrestart = \"on-failure\"\n\n\
                   [[ startup ]] # mail\n# on the user's own profile\n\
                   command = [\"thunderbird\"]\n\n";
    let after = "[scanout]\noverlay = false\n";
    let user_config = format!("{before}{entries}{after}");
    let home = home(&artifacts, &[("config.toml", &user_config)]);

    let copied = copy(&repo, &home, None, &artifacts.path("run"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    artifacts.write("copied-config.toml", &toml);
    let programs: Vec<&str> = toml
        .lines()
        .filter(|l| l.starts_with("[[") || l.starts_with("command"))
        .collect();
    assert!(
        programs.is_empty(),
        "the copy starts the user's programs: {programs:?} in\n{toml}"
    );
    assert_eq!(
        toml,
        format!("{NO_STARTUP}{before}{after}\n[session]\nimport_environment = false\n")
    );
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "kokewm refuses the copy: {said}");
    assert_eq!(
        fs::read_to_string(home.join(".config/kokewm/config.toml")).unwrap(),
        user_config
    );

    for (name, form) in [
        (
            "quoted",
            "[cursor]\nsize = 24\n\n[[\"startup\"]]\ncommand = [\"waybar\"]\n",
        ),
        (
            "root",
            "startup = [{ command = [\"waybar\"] }]\n\n[cursor]\nsize = 24\n",
        ),
    ] {
        fs::write(home.join(".config/kokewm/config.toml"), form).unwrap();
        let copied = copy(&repo, &home, None, &artifacts.path(name));
        let (code, said) = kokewm_check_config(&copied);
        artifacts.write(&format!("{name}-check.txt"), &said);
        assert!(
            code != 0 && said.contains("duplicate key"),
            "{name}: kokewm takes a copy that starts waybar: {said}"
        );
    }
}

/// J-12128 (3): a line inside a multi-line string (`'''` or `"""`, here a script given to
/// sh) or inside an array over several lines is a value, not a header or a key: a
/// `[session]` or `[[startup]]` line in one changes nothing and the copy keeps it whole,
/// while the `[[startup]]` table after it is dropped up to the next header, which may be
/// indented. A config.toml that ends inside a string or an array is not copied.
#[test]
fn the_copy_does_not_read_lines_inside_a_multi_line_string() {
    let artifacts = Artifacts::new("tty_run_m1_multi_line_strings");
    let repo = ScriptRepo::new(&artifacts);
    let ime = r##"# No [session] of the user's: the copy adds the table.
[ime]
command = [
  "sh",
  "-c",
  '''
]
[session]
[[startup]]
exec fcitx5 -d
''',
  """
]
[session]
[[startup]]
\""" still the string
""",
]

"##;
    // An array of arrays (TOML's, not kokewm's: the table is dropped).
    let entry = "[[startup]]\ncommand = [\n[\"waybar\"],\n]\nrestart = \"on-failure\"\n\n";
    let after = "  [cursor]\n  size = 24\n";
    let home = home(
        &artifacts,
        &[("config.toml", &format!("{ime}{entry}{after}"))],
    );

    let copied = copy(&repo, &home, None, &artifacts.path("run"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    artifacts.write("copied-config.toml", &toml);
    assert!(
        toml.contains(ime),
        "the strings are not the user's:\n{toml}"
    );
    assert_eq!(
        toml,
        format!("{NO_STARTUP}{ime}{after}\n[session]\nimport_environment = false\n")
    );
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "kokewm refuses the copy: {said}");

    let open = "[ime]\ncommand = [\"sh\", \"-c\", '''\nexec fcitx5 -d\n";
    fs::write(home.join(".config/kokewm/config.toml"), open).unwrap();
    let said = sourced(
        &repo.script(),
        "export HOME=\"$1\"\nunset XDG_CONFIG_HOME\ncopy_config_for_run \"$2\" 2>&1\n\
         echo \"status $?\"",
        &[
            home.to_str().unwrap(),
            artifacts.path("open").to_str().unwrap(),
        ],
    );
    assert!(
        said.contains("config.toml ends inside a multi-line string or array")
            && said.ends_with("status 1\n"),
        "{said}"
    );
}

/// The names in the directory `dir`, sorted.
fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// J-12128 (2): the copy holds only what kokewm given `--config-dir` alone reads,
/// config.toml and outputs.toml, each when it is there; nothing else of the user's directory
/// (the policy's sources and their git, an archive, fcitx5's file, a dangling link, a file no
/// one may read) is copied or keeps a run from starting. A dangling outputs.toml counts as
/// none, as kokewm takes it.
#[test]
fn the_copy_holds_only_what_kokewm_reads() {
    let artifacts = Artifacts::new("tty_run_m1_copy_only_what_is_read");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(
        &artifacts,
        &[
            ("config.toml", USER_CONFIG),
            ("outputs.toml", USER_OUTPUTS),
            ("policy/.git/HEAD", "ref: refs/heads/main\n"),
            ("policy/Policy.cs", "// the user's policy\n"),
            ("policy.zip", "PK\x03\x04"),
            ("fcitx5.env", "GTK_IM_MODULE=fcitx\n"),
            ("unreadable", "no one may read this\n"),
        ],
    );
    let user = home.join(".config/kokewm");
    symlink("nowhere", user.join("broken")).unwrap();
    fs::set_permissions(user.join("unreadable"), fs::Permissions::from_mode(0o000)).unwrap();

    let copied = copy(&repo, &home, None, &artifacts.path("run"));
    assert_eq!(listing(&copied), ["config.toml", "outputs.toml"]);
    assert_eq!(
        fs::read_to_string(copied.join("outputs.toml")).unwrap(),
        USER_OUTPUTS
    );

    let dangling = artifacts.path("dangling");
    fs::create_dir_all(dangling.join(".config/kokewm")).unwrap();
    fs::write(dangling.join(".config/kokewm/config.toml"), USER_CONFIG).unwrap();
    symlink("nowhere.toml", dangling.join(".config/kokewm/outputs.toml")).unwrap();
    let copied = copy(&repo, &dangling, None, &artifacts.path("run-dangling"));
    assert_eq!(listing(&copied), ["config.toml"]);
}

/// J-12128 (4): a Ctrl+C after Enter while the copy is made (its cp or awk cut short) is
/// told as the interruption it is, not as a copy that cannot be made, and nothing starts.
#[test]
fn a_ctrl_c_while_the_copy_is_made_is_told_as_an_interruption() {
    let artifacts = Artifacts::new("tty_run_m1_interrupted_copy");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    subject(&repo, false);
    let said = stdout(&run_one_of(
        &artifacts,
        &repo,
        &home,
        "check",
        "copy_config_for_run() { kill -INT \"$$\"; return 1; }",
    ));
    assert!(
        said.contains("not started: interrupted before the start"),
        "{said}"
    );
    assert!(said.ends_with("run_one 130\n"), "{said}");
    assert_eq!(subject_calls(&repo), "", "no check and no kokewm");
}

/// J-12163 (1) (W10's review, tests-docs n-1): the same for a run of a session (S5a's 60 Hz
/// run): a Ctrl+C after Enter while its session's files are prepared is told as the
/// interruption, not as files that cannot be prepared, and nothing starts.
#[test]
fn a_ctrl_c_while_a_session_runs_files_are_made_is_told_as_an_interruption() {
    let artifacts = Artifacts::new("tty_run_m1_interrupted_session_files");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    subject(&repo, false);
    let said = stdout(&run_one_of(
        &artifacts,
        &repo,
        &home,
        "s5a-60hz",
        "prepare_run() { echo \"$1\" >\"$HOME/prepare_run.txt\"; kill -INT \"$$\"; return 1; }",
    ));
    let prepared = fs::read_to_string(home.join("prepare_run.txt")).unwrap_or_default();
    assert!(
        prepared.trim_end().ends_with("-s5a"),
        "the session's files were not prepared: {prepared:?}\n{said}"
    );
    assert!(
        said.contains("not started: interrupted before the start"),
        "{said}"
    );
    assert!(said.ends_with("run_one 130\n"), "{said}");
    assert_eq!(subject_calls(&repo), "", "no check and no kokewm");
}

/// W10#7 and W11#8 (J-12192 (1), queued by J-12195): a Ctrl+C after Enter while the copy is
/// made reaches the whole group, the copy's command substitution and its awk too, which end
/// before they can remove the part file the awk was writing; the run is told as interrupted,
/// nothing starts, and no `config.toml.part` is left in the run's `config/`. The stand-in
/// copy writes the part file and sends SIGINT to its group, as the terminal does.
#[test]
fn an_interrupted_copy_leaves_no_part_file() {
    let artifacts = Artifacts::new("tty_run_m1_interrupted_copy_part");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    subject(&repo, false);
    let out = run_one_of(
        &artifacts,
        &repo,
        &home,
        "check",
        "copy_config_for_run() {\n\
           [[ $(cut -d ' ' -f 5 /proc/$$/stat) == \"$$\" ]] || { echo 'not a group of its own'; exit 98; }\n\
           mkdir -p \"$1/config\" && echo '# part' >\"$1/config/config.toml.part\"\n\
           kill -INT 0\n\
           return 1\n\
         }",
    );
    let said = stdout(&out);
    assert_ne!(out.status.code(), Some(98), "{said}");
    let runs: Vec<_> = fs::read_dir(repo.root.join("target/tty-runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let [dir] = &runs[..] else {
        panic!("one run: {runs:?}\n{said}");
    };
    assert!(
        !dir.join("config/config.toml.part").exists(),
        "the interrupted copy left its part file: {:?}\n{said}",
        listing(&dir.join("config"))
    );
    assert!(
        said.contains("not started: interrupted before the start"),
        "{said}"
    );
    assert!(said.ends_with("run_one 130\n"), "{said}");
    assert_eq!(subject_calls(&repo), "", "no check and no kokewm");
}

/// W9#1 and W10#5: a run whose directory (named by the second the run was set up in, and the
/// run) is there already, as a run set up in the same second made it, does not share it:
/// the script stops, saying so, before it copies, checks or starts anything, and the other
/// run's files stay as they are.
#[test]
fn a_run_dir_of_the_same_second_is_not_shared() {
    let artifacts = Artifacts::new("tty_run_m1_same_second");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    subject(&repo, false);
    let other = repo.root.join("target/tty-runs/20261212-010203-check");
    let marker = "# the copy of a run set up in the same second\n";
    fs::create_dir_all(other.join("config")).unwrap();
    fs::write(other.join("config/config.toml"), marker).unwrap();

    let out = run_one_of(
        &artifacts,
        &repo,
        &home,
        "check",
        "die() { echo \"die: $*\"; exit 2; }\n\
         date() {\n\
           if [[ $* == +%Y%m%d-%H%M%S ]]; then echo 20261212-010203; else command date \"$@\"; fi\n\
         }",
    );

    let said = stdout(&out);
    assert_eq!(
        fs::read_to_string(other.join("config/config.toml")).unwrap(),
        marker,
        "the other run's copy was written over: {said}"
    );
    assert!(
        said.contains("die: cannot create target/tty-runs/20261212-010203-check"),
        "{said}"
    );
    assert_eq!(out.status.code(), Some(2), "{said}");
    assert_eq!(subject_calls(&repo), "", "no check and no kokewm: {said}");
    assert!(!said.contains("start_bus"), "a bus was started: {said}");
}

/// W10's review (correctness m2 = adversarial A1): a config.toml that starts with a UTF-8
/// byte-order mark, which kokewm takes there, is copied without it, so that the mark is not
/// left after the copy's head line, where kokewm refuses it.
#[test]
fn a_config_that_starts_with_a_byte_order_mark_is_copied_without_it() {
    let artifacts = Artifacts::new("tty_run_m1_byte_order_mark");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(
        &artifacts,
        &[("config.toml", &format!("\u{feff}{USER_CONFIG}"))],
    );

    let copied = copy(&repo, &home, None, &artifacts.path("run"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    artifacts.write("copied-config.toml", &toml);
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "kokewm refuses the copy: {said}");
    assert_eq!(
        toml,
        format!(
            "{NO_STARTUP}{}",
            USER_CONFIG.replace("import_environment = true", "import_environment = false")
        )
    );
}

/// `copy_config_for_run` for a run in `dir` of the repository's script, with `home` as
/// `HOME`: what it says, then its status.
fn copy_said(repo: &ScriptRepo, home: &Path, dir: &Path) -> String {
    sourced(
        &repo.script(),
        "export HOME=\"$1\"\nunset XDG_CONFIG_HOME\ncopy_config_for_run \"$2\" 2>&1\n\
         echo \"status $?\"",
        &[home.to_str().unwrap(), dir.to_str().unwrap()],
    )
}

/// W10's review (adversarial A3): a config.toml or outputs.toml of the user's that is not a
/// regular file (here a FIFO; kokewm refuses one) is not copied and not opened: the copy is
/// refused, saying why, where cp would read the FIFO and wait for a writer.
#[test]
fn a_user_file_that_is_not_a_regular_file_is_not_copied() {
    let artifacts = Artifacts::new("tty_run_m1_not_a_regular_file");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    let fifo = home.join(".config/kokewm/outputs.toml");
    let made = command("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success(), "mkfifo {}", fifo.display());

    // A writer that opens the FIFO and closes it, so that a read of it ends; a reader of
    // the test's own lets it go when nothing opened the FIFO to read.
    let said = sourced(
        &repo.script(),
        "export HOME=\"$1\"\nunset XDG_CONFIG_HOME\n( exec 3>\"$3\" ) &\nwriter=$!\n\
         copy_config_for_run \"$2\" 2>&1\necho \"status $?\"\nexec 4<>\"$3\"\nwait \"$writer\"",
        &[
            home.to_str().unwrap(),
            artifacts.path("run").to_str().unwrap(),
            fifo.to_str().unwrap(),
        ],
    );
    assert!(
        said.contains(&format!("{} is not a regular file", fifo.display()))
            && said.ends_with("status 1\n"),
        "{said}"
    );
    assert!(
        !artifacts.path("run/config/outputs.toml").exists(),
        "the FIFO was copied"
    );
}

/// W10's review (correctness m6): a config.toml that closes a bracket it did not open is
/// refused as such, not as one that ends inside a string or an array; one that ends inside
/// an array alone is refused as that. W10#6: so is one that closes a bracket it did not
/// open and opens one later, whose depth is back at 0 at its end.
#[test]
fn a_config_whose_brackets_do_not_pair_is_refused_as_such() {
    let artifacts = Artifacts::new("tty_run_m1_brackets_do_not_pair");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    for (name, config, reason) in [
        (
            "stray",
            "[cursor]\nsize = 24\n]\n",
            "config.toml closes more brackets or braces than it opens",
        ),
        (
            "open",
            "[ime]\ncommand = [\n  \"fcitx5\",\n",
            "config.toml ends inside a multi-line string or array",
        ),
        (
            "back to 0",
            "]\n[\n",
            "config.toml closes more brackets or braces than it opens",
        ),
    ] {
        fs::write(home.join(".config/kokewm/config.toml"), config).unwrap();
        let said = copy_said(&repo, &home, &artifacts.path(name));
        assert!(
            said.contains(reason) && said.ends_with("status 1\n"),
            "{name}: {said}"
        );
    }
}

/// W11#7: the copy's rules read TOML's blanks inside a line, space and tab, and no others: a
/// root `startup = [...]` with a vertical tab or a carriage return inside its brackets, which
/// kokewm refuses in the user's own config.toml, is kept in the copy, which kokewm then
/// refuses too (before, it was dropped as a `startup = []`, and the copy was taken). A line
/// end of CRLF is a line end: a root `startup = []` there is dropped and its `[session]` read.
/// A line the rules no longer read as a table or a key is kept, never dropped: one that
/// starts with a vertical tab and a bracket still ends the `[[startup]]` table before it.
/// The rules kept as they were: a byte-order mark, a tab, `startup=[]`, `startup = [ ]`, and
/// a comment with quotes and brackets after it.
#[test]
fn the_copys_rules_take_only_tomls_blanks() {
    let artifacts = Artifacts::new("tty_run_m1_toml_blanks");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[]);
    let user = home.join(".config/kokewm");
    fs::create_dir_all(&user).unwrap();
    let session = "[session]\nimport_environment = true\n";
    let mut taken = Vec::new();
    for (name, config, kokewm_takes_it) in [
        (
            "vertical tab",
            format!("startup = [\u{b}]\n{session}"),
            false,
        ),
        (
            "carriage return",
            format!("startup = [\r]\n{session}"),
            false,
        ),
        (
            "vertical tab before a header",
            format!("[[startup]]\ncommand = [\"waybar\"]\n\u{b}[cursor]\nsize = 24\n{session}"),
            false,
        ),
        (
            "byte-order mark",
            format!("\u{feff}startup = []\n{session}"),
            true,
        ),
        (
            "crlf",
            "startup = []\r\n[session]\r\nimport_environment = true\r\n".to_owned(),
            true,
        ),
        ("tab", format!("startup\t=\t[\t]\t\n{session}"), true),
        ("no blanks", format!("startup=[]\n{session}"), true),
        ("blank inside", format!("startup = [ ]\n{session}"), true),
        (
            "comment",
            format!("startup = [] # \"x\" ['y'] ]] [[startup]]\n{session}"),
            true,
        ),
    ] {
        fs::write(user.join("config.toml"), &config).unwrap();
        let (code, said) = kokewm_check_config(&user);
        assert_eq!(code == 0, kokewm_takes_it, "{name}: the user's own: {said}");
        let copied = copy(&repo, &home, None, &artifacts.path(name));
        let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
        artifacts.write(&format!("{name}-copy.toml"), &toml);
        let (code, said) = kokewm_check_config(&copied);
        if code == 0 && !kokewm_takes_it {
            taken.push(format!("{name}: {toml:?}"));
        }
        if kokewm_takes_it {
            assert_eq!(code, 0, "{name}: kokewm refuses the copy: {said}\n{toml:?}");
            assert!(
                !toml.contains("import_environment = true"),
                "{name}: the copy keeps the import: {toml:?}"
            );
        }
    }
    assert!(
        taken.is_empty(),
        "kokewm takes a copy of a config.toml it refuses: {taken:#?}"
    );
}

/// J-12175 (3): a copy whose last step, the rename of its part file over config.toml, fails
/// leaves no `config.toml.part` (only the user's config.toml as cp copied it), and is refused.
#[test]
fn a_copy_whose_rename_fails_leaves_no_part_file() {
    let artifacts = Artifacts::new("tty_run_m1_rename_fails");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", USER_CONFIG)]);
    let run = artifacts.path("run");

    let said = sourced(
        &repo.script(),
        "export HOME=\"$1\"\nunset XDG_CONFIG_HOME\nmv() { echo 'mv: cannot move'; return 1; }\n\
         copy_config_for_run \"$2\" 2>&1\necho \"status $?\"",
        &[home.to_str().unwrap(), run.to_str().unwrap()],
    );

    assert_eq!(
        listing(&run.join("config")),
        ["config.toml"],
        "the failed rename left its part file: {said}"
    );
    assert!(said.ends_with("status 1\n"), "{said}");
}

/// check-final K5 of W10: a config.toml the copy refuses (here one that closes a bracket it
/// did not open) leaves no partial file in the run's config/, which keeps only the user's
/// config.toml as cp copied it; the run is not started, and the reason is told.
#[test]
fn a_refused_copy_leaves_no_partial_file() {
    let artifacts = Artifacts::new("tty_run_m1_refused_copy_no_part");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(&artifacts, &[("config.toml", "[cursor]\nsize = 24\n]\n")]);
    let run = artifacts.path("run");

    let said = copy_said(&repo, &home, &run);
    assert!(
        said.contains("config.toml closes more brackets or braces than it opens")
            && said.ends_with("status 1\n"),
        "{said}"
    );
    assert_eq!(listing(&run.join("config")), ["config.toml"]);
}

/// J-12152 (3) (W10's S remnant): a root `startup = []` of the user's, which starts nothing
/// and which kokewm takes, is left out of the copy, whose head says the same, so that the
/// copy does not give the key twice and is not refused; every other line is the user's. Any
/// other root startup is still refused (the cases of
/// `a_run_without_a_session_starts_none_of_the_users_startup_programs`).
#[test]
fn a_root_startup_that_starts_nothing_does_not_refuse_the_copy() {
    let artifacts = Artifacts::new("tty_run_m1_root_startup_none");
    let repo = ScriptRepo::new(&artifacts);
    let home = home(
        &artifacts,
        &[(
            "config.toml",
            &format!("startup = [] # none\n{USER_CONFIG}"),
        )],
    );
    let (code, said) = kokewm_check_config(&home.join(".config/kokewm"));
    assert_eq!(code, 0, "kokewm refuses the user's own: {said}");

    let copied = copy(&repo, &home, None, &artifacts.path("run"));
    let toml = fs::read_to_string(copied.join("config.toml")).unwrap();
    artifacts.write("copied-config.toml", &toml);
    let (code, said) = kokewm_check_config(&copied);
    assert_eq!(code, 0, "kokewm refuses the copy: {said}\n{toml}");
    assert_eq!(
        toml,
        format!(
            "{NO_STARTUP}{}",
            USER_CONFIG.replace("import_environment = true", "import_environment = false")
        )
    );
}
