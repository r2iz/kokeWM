// SPDX-License-Identifier: GPL-3.0-or-later
//! S8, the session that decides the switch from Wayfire (m4-plan 7): `scripts/tty-run.sh`'s
//! S8-1 (the effects' core on the TTY, 7.1) and S8-2 (the real session, 7.2) without a VT, a
//! seat or a device. Their dry runs, the pre-checks that bind them to the build the e2e, the
//! load and the soak passed on (7.0), the artifacts each run records, the Wayfire reference
//! recording s8-anim is judged against (12 の 5), and the helper scripts the user runs in them.
//! Nothing here starts kokewm, a locker or a policy host: stand-ins note how they were called.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use super::sessions::{clients, kokewm_check_config, section, session_dir, shown_file};
use super::{
    SCRIPT, SUBJECT, ScriptRepo, commands, holds, kokewm_args, prechecks, sourced, stdout,
    workspace,
};
use crate::artifacts::Artifacts;

/// S8-1's runs in the order of m4-plan 7.1, each with the seconds after which the outer
/// `timeout` sends TERM.
const S8_1: [(&str, u32); 12] = [
    ("s8-check", 60),
    ("s8-anim", 900),
    ("s8-wobbly", 600),
    ("s8-decor", 900),
    ("s8-groups", 900),
    ("s8-snap-grid", 900),
    ("s8-alpha", 600),
    ("s8-edges", 1200),
    ("s8-policy", 1200),
    ("s8-tier2", 900),
    ("s8-load", 600),
    ("s8-lost", 900),
];

/// S8-2's runs (7.2): the half day of the user's own apps, then kokeWM started again.
const S8_2: [&str; 2] = ["s8-real", "s8-restart"];

/// The staged tree's directories (scripts/stage.sh), from the repository.
const STAGE_DATA: &str = "target/stage/usr/share/kokewm";
const STAGE_LIB: &str = "target/stage/usr/lib/kokewm";

fn executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

impl ScriptRepo {
    /// The staged tree of the build `id`: the host's BUILD and the skel's `sdk_api`.
    fn stage(&self, id: &str) {
        self.write(
            &format!("{STAGE_LIB}/policy/BUILD"),
            &format!("{id}\n"),
            0o644,
        );
        self.write(
            &format!("{STAGE_LIB}/policy/Koke.Policy.Launcher.dll"),
            "not a dll\n",
            0o644,
        );
        self.write(
            &format!("{STAGE_DATA}/skel/skel.toml"),
            "# What this skel is.\nsdk_api = 2\n",
            0o644,
        );
    }

    /// A record of `scripts/effects-run.sh` of `kind` (e2e, load, soak) at `stamp`, of the
    /// build `id`, that ended as `result` says, with the run's length S8 asks for (its
    /// `parameters.txt`: two phases of 120 s, 8 hours); the e2e's with the held packages as
    /// they are now, the load's with its verdict (the A/B of s8-load).
    fn record(&self, kind: &str, stamp: &str, id: &str, result: &str) {
        let dir = format!("target/effects-runs/{kind}-{stamp}");
        self.write(&format!("{dir}/build-id"), &format!("{id}\n"), 0o644);
        self.write(&format!("{dir}/result"), &format!("{result}\n"), 0o644);
        let length = match kind {
            "load" => "load_phase_secs=120\n",
            "soak" => "soak_hours=8\n",
            _ => "",
        };
        self.write(
            &format!("{dir}/parameters.txt"),
            &format!("kind={kind}\n{length}"),
            0o644,
        );
        if kind == "e2e" {
            let held = self.run(&["--held-packages"]);
            assert!(held.status.success(), "{held:?}");
            self.write(&format!("{dir}/held-packages.txt"), &stdout(&held), 0o644);
        }
        if kind == "load" {
            self.write(
                &format!("{dir}/artifacts/verdict.txt"),
                "with the effects: p99 Some(3100000) ns, 0.50 GPU misses per 10k (34560 due)\n\
                 without: p99 Some(1700000) ns, 0.25 GPU misses per 10k (34560 due)\n",
                0o644,
            );
        }
    }

    /// Every record and the staged tree S8 needs, of the repository's build.
    fn ready_for_s8(&self) -> String {
        let id = self.build_id();
        self.build(&id, &id);
        self.stage(&id);
        for kind in ["e2e", "load", "soak"] {
            self.record(kind, "20261020T010000Z", &id, "passed");
        }
        id
    }
}

/// The text of the pre-check `check` (the start of its text) in `checks`, with its verdict:
/// `ok` or `FAIL`.
fn verdict<'a>(checks: &[&'a str], check: &str) -> (&'a str, &'a str) {
    let line = checks
        .iter()
        .find(|l| l[8..].starts_with(check))
        .unwrap_or_else(|| panic!("no pre-check {check} in {checks:#?}"));
    (line[..6].trim(), &line[8..])
}

/// The dry run of S8-1 lists its twelve runs in the order of m4-plan 7.1: each runs the
/// subject on the session's directories and the staged tree (its data and its C# policy
/// host, which builds the session's copy of the default policy), every run but the check
/// ends by the exit binding, s8-lost takes the injection flag; the configuration each run
/// writes is one kokewm takes, s8-lost's and s8-edges' with the slow close and group switch
/// that let the user hit them, s8-lost's with the binding that injects a loss; kokewm's
/// parser takes every command line.
#[test]
fn the_dry_run_of_s8_1_gives_each_row_its_run() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s8_1");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--dry-run", "s8-1"]);
    let text = stdout(&out);
    artifacts.write("s8-1.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    assert!(
        !repo.root.join("target/tty-sessions").exists()
            && !repo.root.join("target/tty-runs").exists(),
        "the dry run wrote nothing: {text}"
    );
    let headings: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("== "))
        .map(|l| l.split_once(':').map_or(l, |(name, _)| name))
        .collect();
    assert_eq!(headings, S8_1.map(|(run, _)| run), "{text}");

    let root = repo.root.canonicalize().unwrap();
    let at = |path: &str| format!("{}/{path}", root.display());
    let runs = commands(&text);
    assert_eq!(runs.len(), S8_1.len(), "{text}");
    for ((run, argv), (expected, limit)) in runs.iter().zip(S8_1) {
        assert_eq!(run, expected);
        let args = kokewm_args(argv).unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"));
        let parsed =
            std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
        if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
            panic!("{run}: kokewm refuses {args:?}: {e}");
        }
        for flags in [
            &["--backend", "tty"][..],
            &["--config-dir", &at(&session_dir("s8-1", "config"))],
            &["--state-dir", &at(&session_dir("s8-1", "state"))],
            &["--cache-dir", &at(&session_dir("s8-1", "cache"))],
            &["--data-dir", &at(STAGE_DATA)],
            &["--lib-dir", &at(STAGE_LIB)],
            &["--census-check"],
        ] {
            assert!(holds(args, flags), "{run}: {flags:?} in {args:?}");
        }
        let timeout = &argv[..argv.len() - args.len()];
        assert!(
            holds(
                timeout,
                &["--signal=TERM", "--kill-after=15s", &format!("{limit}s")]
            ),
            "{run}: {timeout:?}"
        );
        assert_eq!(
            args.iter().any(|a| a == "--debug-allow-gpu-lost"),
            run == "s8-lost",
            "{run}: {args:?}"
        );
        if run == "s8-check" {
            assert!(holds(args, &["--exit-after", "30s"]), "{args:?}");
            assert!(
                clients(args)
                    .iter()
                    .any(|c| c.contains("kokectl effects status")),
                "{args:?}"
            );
        } else {
            assert!(
                !args.iter().any(|a| a == "--exit-after"),
                "{run} ends by the exit binding: {args:?}"
            );
            assert!(
                clients(args)
                    .iter()
                    .any(|c| c.starts_with("foot --config=/dev/null --working-directory ")),
                "{run}: a foot to type in: {args:?}"
            );
        }
    }

    for (run, _) in S8_1 {
        let shown = section(&text, run);
        let config = shown_file(
            shown,
            &format!("{}/config.toml", session_dir("s8-1", "config")),
        );
        for line in [
            "layout = \"jp\"",
            "\"Mod+Shift+E\" = \"exit\"",
            "dpms_timeout = 0",
        ] {
            assert!(
                config.lines().any(|l| l == line),
                "{run}: {line} in {config}"
            );
        }
        let slow = matches!(run, "s8-edges" | "s8-lost");
        assert_eq!(
            config.contains("close = { effect = \"zap\", duration_ms = 5000"),
            slow,
            "{run}: {config}"
        );
        assert_eq!(
            config.contains("group_switch = { effect = \"slide\", duration_ms = 3000"),
            slow,
            "{run}: {config}"
        );
        assert_eq!(
            config.contains("\"Mod+Shift+L\" = { spawn = [\"sh\", "),
            run == "s8-lost",
            "{run}: {config}"
        );
        assert!(
            shown.contains("artifacts.txt (the build"),
            "{run} records its artifacts: {shown}"
        );
        let outputs = shown_file(
            shown,
            &format!("{}/outputs.toml", session_dir("s8-1", "config")),
        );
        let dir = artifacts.path(&format!("check-{run}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), &config).unwrap();
        fs::write(dir.join("outputs.toml"), &outputs).unwrap();
        let (code, said) = kokewm_check_config(&dir);
        assert_eq!(code, 0, "{run}: kokewm refuses the session's files: {said}");
    }
    // The helpers the runs' texts name, each in its run's directory.
    for (run, helper) in [
        ("s8-anim", "apps.sh"),
        ("s8-anim", "mako.conf"),
        ("s8-edges", "edges.sh"),
        ("s8-policy", "reload.sh"),
        ("s8-policy", "giveup.sh"),
        ("s8-load", "load.sh"),
        ("s8-lost", "inject.sh"),
    ] {
        let path = format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/{helper}");
        shown_file(section(&text, run), &path);
    }
}

/// The pre-checks of S8 (m4-plan 7.0): the staged tree is this build's, and the full e2e,
/// the 3-output load and the soak passed on this build, the newest record of each that did
/// (a record of another build, or one that failed, does not count); the packages held back
/// since the full e2e (12 の 17) are as it found them.
#[test]
fn the_s8_pre_checks_bind_the_gates_records_to_the_build() {
    let artifacts = Artifacts::new("tty_run_s8_prechecks");
    let repo = ScriptRepo::new(&artifacts);
    const CHECKS: [&str; 5] = [
        "the staged tree is this build's",
        "the full e2e passed on this build",
        "the 3-output load passed on this build",
        "the effects' 8-hour soak passed on this build",
        "the held packages are as the full e2e found them",
    ];
    let dry = |what: &str| {
        let out = repo.run(&["--dry-run", "s8-wobbly"]);
        let text = stdout(&out);
        artifacts.write(&format!("{what}.txt"), &text);
        text
    };

    let text = dry("none");
    let checks = prechecks(&text);
    for check in CHECKS {
        assert_eq!(verdict(&checks, check).0, "FAIL", "{check}: {text}");
    }

    let id = repo.ready_for_s8();
    let text = dry("ready");
    let checks = prechecks(&text);
    for check in CHECKS {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }
    assert!(
        verdict(&checks, CHECKS[3])
            .1
            .contains("effects-runs/soak-20261020T010000Z"),
        "{text}"
    );

    // A newer soak of another build, and one of this build that failed, do not count; an
    // older one that passed does.
    repo.record("soak", "20261021T010000Z", "another-build", "passed");
    repo.record("soak", "20261022T010000Z", &id, "failed (status 1)");
    let checks_text = dry("others");
    let checks = prechecks(&checks_text);
    let (ok, said) = verdict(&checks, CHECKS[3]);
    assert_eq!(ok, "ok", "{checks_text}");
    assert!(said.contains("soak-20261020T010000Z"), "{said}");
    fs::remove_dir_all(repo.root.join("target/effects-runs/soak-20261020T010000Z")).unwrap();
    let checks_text = dry("no-soak");
    let checks = prechecks(&checks_text);
    let (failed, said) = verdict(&checks, CHECKS[3]);
    assert_eq!(failed, "FAIL", "{checks_text}");
    assert!(
        said.contains("another-build") || said.contains("failed"),
        "names what it found: {said}"
    );

    // A package that moved since the e2e is named.
    repo.write(
        "target/effects-runs/e2e-20261020T010000Z/held-packages.txt",
        "kernel 0.0.0-old\nmesa 1:0.0.1-1\n",
        0o644,
    );
    let checks_text = dry("moved");
    let checks = prechecks(&checks_text);
    let (failed, said) = verdict(&checks, CHECKS[4]);
    assert_eq!(failed, "FAIL", "{checks_text}");
    assert!(said.contains("kernel 0.0.0-old"), "{said}");
}

/// CP-M4-R1's S4-3: a load or a soak that passed on this build counts only when it ran as
/// long as S8 asks (m4-plan 7.0: two phases of at least 120 s, at least 8 hours), as its
/// `parameters.txt` says; a shorter one, one of another kind and one of the old shape
/// without `parameters.txt` do not, and the pre-check names what it found.
#[test]
fn the_s8_pre_checks_take_only_full_length_loads_and_soaks() {
    let artifacts = Artifacts::new("tty_run_s8_prechecks_length");
    let repo = ScriptRepo::new(&artifacts);
    const CHECKS: [(&str, &str); 3] = [
        ("e2e", "the full e2e passed on this build"),
        ("load", "the 3-output load passed on this build"),
        ("soak", "the effects' 8-hour soak passed on this build"),
    ];
    let id = repo.ready_for_s8();
    let mut n = 0;
    let mut check = |kind: &str, parameters: Option<&str>| -> (String, String) {
        n += 1;
        let records = repo.root.join("target/effects-runs");
        for entry in fs::read_dir(&records).unwrap() {
            let entry = entry.unwrap().path();
            if entry
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("{kind}-"))
            {
                fs::remove_dir_all(entry).unwrap();
            }
        }
        repo.record(kind, "20261023T010000Z", &id, "passed");
        let file = format!("target/effects-runs/{kind}-20261023T010000Z/parameters.txt");
        match parameters {
            Some(text) => repo.write(&file, text, 0o644),
            None => fs::remove_file(repo.root.join(&file)).unwrap(),
        }
        let out = repo.run(&["--dry-run", "s8-wobbly"]);
        let text = stdout(&out);
        artifacts.write(&format!("{n:02}-{kind}.txt"), &text);
        let checks = prechecks(&text);
        let what = CHECKS.iter().find(|(k, _)| *k == kind).unwrap().1;
        let (ok, said) = verdict(&checks, what);
        (ok.to_owned(), said.to_owned())
    };

    for (kind, parameters, expected, named) in [
        (
            "soak",
            "kind=soak\nsoak_hours=8\n",
            "ok",
            "soak-20261023T010000Z",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=12\n",
            "ok",
            "soak-20261023T010000Z",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=1\n",
            "FAIL",
            ", passed, 1 h)",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=7\n",
            "FAIL",
            ", passed, 7 h)",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=8.5\n",
            "FAIL",
            ", passed, 8.5 h)",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=08\n",
            "FAIL",
            ", passed, 08 h)",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=\n",
            "FAIL",
            ", passed, no soak_hours)",
        ),
        ("soak", "kind=soak\n", "FAIL", ", passed, no soak_hours)"),
        (
            "soak",
            "kind=load\nsoak_hours=8\n",
            "FAIL",
            ", passed, kind=load)",
        ),
        (
            "soak",
            "kind=soak\nsoak_hours=8\nsoak_hours=1\n",
            "FAIL",
            ", passed, 8/1 h)",
        ),
        (
            "load",
            "kind=load\nload_phase_secs=120\n",
            "ok",
            "load-20261023T010000Z",
        ),
        (
            "load",
            "kind=load\nload_phase_secs=1\n",
            "FAIL",
            ", passed, 1 s)",
        ),
        (
            "load",
            "kind=load\nload_phase_secs=119\n",
            "FAIL",
            ", passed, 119 s)",
        ),
        (
            "load",
            "kind=load\nsoak_hours=8\n",
            "FAIL",
            ", passed, no load_phase_secs)",
        ),
        ("e2e", "kind=e2e\n", "ok", "e2e-20261023T010000Z"),
        (
            "e2e",
            "kind=soak\nsoak_hours=8\n",
            "FAIL",
            ", passed, kind=soak)",
        ),
    ] {
        let (ok, said) = check(kind, Some(parameters));
        assert_eq!(ok, expected, "{kind} with {parameters:?}: {said}");
        assert!(said.contains(named), "{kind} with {parameters:?}: {said}");
    }
    for kind in ["soak", "load", "e2e"] {
        let (ok, said) = check(kind, None);
        assert_eq!(ok, "FAIL", "{kind} of the old shape: {said}");
        assert!(
            said.contains(", passed, no parameters.txt)"),
            "{kind}: {said}"
        );
    }
}

/// The Wayfire reference recording of 12 の 5: the user records it once on Wayfire before
/// S8; the script only says how and where (`--wf-reference`), s8-anim's pre-check needs it,
/// and s8-anim plays the newest one beside the effects it is judged against.
#[test]
fn s8_anim_plays_the_wayfire_reference_the_user_recorded() {
    let artifacts = Artifacts::new("tty_run_s8_reference");
    let repo = ScriptRepo::new(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let dir = format!("{}/target/m4/wf-reference", root.display());

    let out = repo.run(&["--wf-reference"]);
    let said = stdout(&out);
    assert!(out.status.success(), "{out:?}");
    for words in [dir.as_str(), "wf-recorder", "zap", "squeezimize"] {
        assert!(said.contains(words), "{words} in {said}");
    }
    assert!(!Path::new(&dir).exists(), "it records nothing itself");

    let check = "the Wayfire reference recording is there";
    let text = stdout(&repo.run(&["--dry-run", "s8-anim"]));
    assert_eq!(verdict(&prechecks(&text), check).0, "FAIL", "{text}");
    let text = stdout(&repo.run(&["--dry-run", "s8-wobbly"]));
    assert!(
        !prechecks(&text).iter().any(|l| l[8..].starts_with(check)),
        "only s8-anim needs it: {text}"
    );

    repo.write(
        "target/m4/wf-reference/wayfire-20261019.mkv",
        "not a video\n",
        0o644,
    );
    let text = stdout(&repo.run(&["--dry-run", "s8-anim"]));
    artifacts.write("s8-anim.txt", &text);
    assert_eq!(verdict(&prechecks(&text), check).0, "ok", "{text}");
    let anim = commands(&text);
    let args = kokewm_args(&anim[0].1).expect("the subject");
    let reference = format!("{dir}/wayfire-20261019.mkv");
    assert!(
        clients(args)
            .iter()
            .any(|c| c.starts_with("mpv ") && c.contains(&reference)),
        "{args:?}"
    );
}

/// Each S8 run records its artifacts (m4-plan 7.0) in `artifacts.txt` before it starts: the
/// build ID with its commit and kokewm's sha256, the sha256 of the configuration directory as
/// the run reads it, and the staged host's build and the SDK API its skel is written against;
/// the configuration's sha256 follows its contents and names.
#[test]
fn an_s8_run_records_the_artifacts_it_runs() {
    let artifacts = Artifacts::new("tty_run_s8_artifacts");
    let repo = ScriptRepo::new(&artifacts);
    let id = repo.ready_for_s8();
    let config = artifacts.path("config");
    fs::create_dir_all(config.join("policy")).unwrap();
    fs::write(config.join("config.toml"), "[ime]\nenabled = false\n").unwrap();
    fs::write(config.join("policy/Default.cs"), "// the policy\n").unwrap();
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let write = || {
        sourced(
            &repo.script(),
            "tree_id=$(build_id) && write_artifacts \"$1\" \"$2\" && cat \"$1/artifacts.txt\"",
            &[run.to_str().unwrap(), config.to_str().unwrap()],
        )
    };
    let first = write();
    let fields: Vec<(&str, &str)> = first
        .lines()
        .map(|l| l.split_once(": ").unwrap_or_else(|| panic!("{l}")))
        .collect();
    let keys: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        keys,
        [
            "build",
            "commit",
            "kokewm sha256",
            "config sha256",
            "host build",
            "KokeSdkApi"
        ],
        "{first}"
    );
    let value = |key: &str| fields.iter().find(|(k, _)| *k == key).unwrap().1;
    assert_eq!(value("build"), id);
    assert!(id.starts_with(&value("commit")[..12]), "{first}");
    let subject = Command::new("sha256sum")
        .arg(repo.root.join(SUBJECT))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&subject.stdout).starts_with(value("kokewm sha256")),
        "{first}"
    );
    assert_eq!(value("config sha256").len(), 64, "{first}");
    assert_eq!(value("host build"), id);
    assert_eq!(value("KokeSdkApi"), "2");
    assert_eq!(write(), first, "the same files, the same record");
    fs::write(
        config.join("policy/Default.cs"),
        "// the policy, saved again\n",
    )
    .unwrap();
    let edited = write();
    assert_ne!(edited, first, "a file's contents count");
    fs::rename(
        config.join("policy/Default.cs"),
        config.join("policy/Other.cs"),
    )
    .unwrap();
    fs::write(
        config.join("policy/Other.cs"),
        "// the policy, saved again\n",
    )
    .unwrap();
    assert_ne!(write(), edited, "a file's name counts");
}

/// CP-M4-R1 S4-4: a value of the record that cannot be taken (a file of the configuration
/// that cannot be read) fails the record, and no `artifacts.txt` is left: none made of part
/// of the configuration, with a hash of the right form.
#[test]
fn an_s8_record_that_cannot_take_a_value_is_not_written() {
    let artifacts = Artifacts::new("tty_run_s8_artifacts_unreadable");
    let repo = ScriptRepo::new(&artifacts);
    repo.ready_for_s8();
    let config = artifacts.path("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), "[ime]\nenabled = false\n").unwrap();
    let secret = config.join("secret.toml");
    fs::write(&secret, "x = 1\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();

    let text = sourced(
        &repo.script(),
        "tree_id=$(build_id) && { write_artifacts \"$1\" \"$2\"; echo \"status=$?\"; } && ls \"$1\"",
        &[run.to_str().unwrap(), config.to_str().unwrap()],
    );
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();

    assert!(!text.contains("status=0"), "write_artifacts fails: {text}");
    assert!(
        !run.join("artifacts.txt").exists() && !text.contains("artifacts.txt"),
        "no record is left: {text}"
    );
}

/// CP-M4-R1 S4-2: S8-2's ways out stop the run's kokewm by the PID it wrote (kokewm.pid, by
/// its absolute path), never by name: another kokewm (a test's, a session's) is left alone.
#[test]
fn s8_2_ways_out_stop_the_runs_kokewm_by_its_pid() {
    let artifacts = Artifacts::new("tty_run_s8_2_ways_out");
    let repo = ScriptRepo::new(&artifacts);
    let text = stdout(&repo.run(&["--dry-run", "s8-2"]));
    artifacts.write("s8-2.txt", &text);
    let root = repo.root.canonicalize().unwrap();
    for run in S8_2 {
        let pid = format!(
            "{}/target/tty-runs/YYYYmmdd-HHMMSS-{run}/kokewm.pid",
            root.display()
        );
        for said in [
            format!("kill -TERM $(cat {pid})"),
            format!("kill -KILL $(cat {pid})"),
        ] {
            assert!(text.contains(&said), "{run}: {said} in {text}");
        }
    }
    assert!(!text.contains("pkill"), "nothing by name: {text}");
}

/// S8-2 (m4-plan 7.2) runs with Wayfire logged out on the login's own session bus and
/// runtime directory, on a copy of the user's configuration the dry run does not read,
/// stops the portals before and after (7.0's (b)), and needs S8-1 to have run on the same
/// build; it never runs in one invocation with S8-1, whose runs keep Wayfire on its VT.
#[test]
fn s8_2_runs_on_the_logins_bus_with_wayfire_logged_out() {
    let artifacts = Artifacts::new("tty_run_s8_2");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--dry-run", "s8-2"]);
    let text = stdout(&out);
    artifacts.write("s8-2.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    let headings: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("== "))
        .map(|l| l.split_once(':').map_or(l, |(name, _)| name))
        .collect();
    assert_eq!(headings, S8_2, "{text}");
    for said in [
        "  (run) Wayfire is logged out: no Wayland session of yours is live",
        "systemctl --user stop 'xdg-desktop-portal*'",
        "copies ~/.config/kokewm",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    assert!(
        !text.contains("with rt/"),
        "S8-2 makes no runtime directory of its own: {text}"
    );
    assert_eq!(
        verdict(&prechecks(&text), "S8-1 ran on this build").0,
        "FAIL",
        "{text}"
    );
    let root = repo.root.canonicalize().unwrap();
    for (run, argv) in commands(&text) {
        let args = kokewm_args(&argv).expect("the subject");
        let parsed =
            std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
        if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
            panic!("{run}: kokewm refuses {args:?}: {e}");
        }
        assert!(
            holds(
                args,
                &[
                    "--config-dir",
                    &format!("{}/{}", root.display(), session_dir("s8-2", "config"))
                ]
            ),
            "{run}: {args:?}"
        );
        let env = &argv[..argv.len() - args.len()];
        assert!(
            !env.iter()
                .any(|a| a.starts_with("XDG_RUNTIME_DIR=") || a.contains("/rt/bus")),
            "{run}: the login's runtime directory and bus: {env:?}"
        );
        assert!(
            !args.iter().any(|a| a == "--exit-after"),
            "{run} ends by the exit binding: {args:?}"
        );
    }

    // S8-1 on this build: its check's record.
    let id = repo.build_id();
    repo.write(
        "target/tty-runs/20261020-010000-s8-check/start.txt",
        &format!("start: x\ntree: {id}\n"),
        0o644,
    );
    let text = stdout(&repo.run(&["--dry-run", "s8-2"]));
    assert_eq!(
        verdict(&prechecks(&text), "S8-1 ran on this build").0,
        "ok",
        "{text}"
    );

    let mixed = repo.run(&["--dry-run", "s8-check", "s8-real"]);
    assert_eq!(mixed.status.code(), Some(2), "{mixed:?}");
    assert!(
        String::from_utf8_lossy(&mixed.stderr).contains("logged out"),
        "{mixed:?}"
    );
}

/// W9 A2 (J-11484's class): the real runs' copy of the user's configuration (S8-2's, S10-2's
/// and S11-2's) is of the directory kokewm reads: a relative `XDG_CONFIG_HOME` counts for
/// nothing, as kokewm drops it, and the copy is of `$HOME/.config/kokewm`, which copied.txt
/// names.
#[test]
fn the_real_runs_copy_the_users_config_where_kokewm_finds_it() {
    let artifacts = Artifacts::new("tty_run_real_copy_relative_xdg");
    let repo = ScriptRepo::new(&artifacts);
    // Relative to the script's working directory, the repository.
    let relative = repo.root.join("cfg/kokewm/config.toml");
    fs::create_dir_all(relative.parent().unwrap()).unwrap();
    fs::write(&relative, "# relative\n").unwrap();
    let home = artifacts.path("home");
    let user = home.join(".config/kokewm");
    fs::create_dir_all(&user).unwrap();
    fs::write(user.join("config.toml"), "# home\n").unwrap();
    let session = artifacts.path("session");

    let said = sourced(
        &repo.script(),
        "export HOME=\"$1\" XDG_CONFIG_HOME=cfg\ncopy_user_config \"$2\"; echo \"status $?\"",
        &[home.to_str().unwrap(), session.to_str().unwrap()],
    );

    assert_eq!(said, "status 0\n");
    assert_eq!(
        fs::read_to_string(session.join("config/config.toml")).unwrap(),
        "# home\n",
        "the copy is of $HOME/.config/kokewm"
    );
    let copied = fs::read_to_string(session.join("copied.txt")).unwrap();
    assert!(
        copied.starts_with(&format!("copied from {} at ", user.display())),
        "{copied}"
    );
}

/// s8-lost's injections (m4-plan 7.1): the user runs inject.sh (from a foot, with a delay,
/// for expo, which keeps the keyboard; or by the binding, at once): it injects a loss through
/// the run's kokectl only once kokewm rebuilt the one before, and notes each step in
/// lost.log, which a window shows.
#[test]
fn s8_lost_injects_by_hand_one_loss_at_a_time() {
    let artifacts = Artifacts::new("tty_run_s8_inject");
    let dir = artifacts.path("run");
    fs::create_dir_all(dir.join("bin")).unwrap();
    let script = sourced(
        &workspace().join(SCRIPT),
        "inject_script \"$1\"",
        &[dir.to_str().unwrap()],
    );
    fs::write(dir.join("inject.sh"), &script).unwrap();
    fs::write(dir.join("kokewm.log"), "").unwrap();
    executable(
        &dir.join("bin/kokectl"),
        "#!/bin/sh\necho \"kokectl $*\" >>\"$(dirname \"$0\")/../calls\"\n",
    );
    executable(&dir.join("bin/sleep"), "#!/bin/sh\nexit 0\n");
    let inject = |delay: &str| {
        let out = Command::new("sh")
            .arg(dir.join("inject.sh"))
            .arg(delay)
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    dir.join("bin").display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let calls = || fs::read_to_string(dir.join("calls")).unwrap_or_default();

    let (code, said) = inject("5");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(calls(), "kokectl debug gpu-lost\n");
    let (code, said) = inject("0");
    assert_eq!(code, Some(1), "the first is not rebuilt yet: {said}");
    assert_eq!(calls().lines().count(), 1);
    fs::write(
        dir.join("kokewm.log"),
        "2026-10-20T01:00:00.000000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 \
         epoch=1 timeline_from=1 outcome=idle devices=1\n",
    )
    .unwrap();
    let (code, said) = inject("0");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(calls().lines().count(), 2);
    let log = fs::read_to_string(dir.join("lost.log")).unwrap();
    for note in [
        "loss 1 in 5 s",
        "loss 1 injected",
        "not rebuilt yet",
        "loss 2 injected",
    ] {
        assert!(log.contains(note), "{note} in {log}");
    }
}

/// s8-policy's give-up (m4-plan 7.1): giveup.sh kills the run's policy host five times as it
/// comes back (the supervisor's 5 failures in 20 s), each by the PID that pgrep finds among
/// the children of the run's kokewm, and says when kokeWM gave up; reload.sh saves the
/// session's policy source again with a line more, which the host builds and loads.
#[test]
fn s8_policy_gives_the_host_up_and_reloads_its_source() {
    let artifacts = Artifacts::new("tty_run_s8_policy");
    let dir = artifacts.path("run");
    let session = artifacts.path("session");
    fs::create_dir_all(dir.join("bin")).unwrap();
    fs::create_dir_all(session.join("config/policy")).unwrap();
    fs::write(session.join("config/policy/Default.cs"), "// the policy\n").unwrap();
    fs::write(dir.join("kokewm.pid"), "4242\n").unwrap();
    for (name, function) in [
        ("giveup.sh", "giveup_script"),
        ("reload.sh", "reload_script"),
    ] {
        let script = sourced(
            &workspace().join(SCRIPT),
            &format!(
                "session=s8-1 && home=$2 && session_dir() {{ echo \"$home\"; }} && {function} \"$1\""
            ),
            &[dir.to_str().unwrap(), session.to_str().unwrap()],
        );
        fs::write(dir.join(name), &script).unwrap();
    }
    // Five hosts, one after another: real processes this test started, which the script
    // kills.
    let mut hosts: Vec<std::process::Child> = (0..5)
        .map(|_| Command::new("sleep").arg("60").spawn().unwrap())
        .collect();
    let pids: Vec<String> = hosts.iter().map(|h| h.id().to_string()).collect();
    fs::write(dir.join("hosts"), pids.join("\n") + "\n").unwrap();
    executable(
        &dir.join("bin/pgrep"),
        "#!/bin/sh\nd=$(dirname \"$0\")/..\necho \"pgrep $*\" >>\"$d/calls\"\n\
         pid=$(head -n 1 \"$d/hosts\")\n[ -n \"$pid\" ] || exit 1\n\
         sed -i 1d \"$d/hosts\"\necho \"$pid\"\n",
    );
    executable(&dir.join("bin/sleep"), "#!/bin/sh\nexit 0\n");
    let out = Command::new("sh")
        .arg(dir.join("giveup.sh"))
        .env(
            "PATH",
            format!(
                "{}:{}",
                dir.join("bin").display(),
                std::env::var("PATH").unwrap()
            ),
        )
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    artifacts.write("giveup.txt", &said);
    assert_eq!(out.status.code(), Some(0), "{said}");
    for host in &mut hosts {
        let status = host.wait().unwrap();
        assert!(!status.success(), "host {} killed: {status:?}", host.id());
    }
    let calls = fs::read_to_string(dir.join("calls")).unwrap();
    assert!(
        calls
            .lines()
            .all(|l| l == "pgrep -P 4242 -f Koke\\.Policy\\.Launcher\\.dll"),
        "{calls}"
    );
    let log = fs::read_to_string(dir.join("giveup.log")).unwrap();
    assert!(log.contains("kill 5 of 5"), "{log}");

    let out = Command::new("sh")
        .arg(dir.join("reload.sh"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let source = fs::read_to_string(session.join("config/policy/Default.cs")).unwrap();
    assert!(source.starts_with("// the policy\n"), "{source}");
    assert!(
        source
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("// saved again by"),
        "{source}"
    );
}
