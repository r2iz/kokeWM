// SPDX-License-Identifier: GPL-3.0-or-later
//! S9a and S9, M5a's sessions on the TTY (m5a-plan 7.1–7.5; docs/design/m5a-s9.md):
//! `scripts/tty-run.sh`'s s9a (the drm_info dump, the K0 probe and the optional baseline)
//! and the S9 sessions s9-1, s9-2, s9-3 and s9-4 without a VT, a seat or a device. Their dry
//! runs, the pre-checks that bind them to the build the gate passed on (7.0), the artifacts
//! each run records with its build ID, and the helper the user runs in them, which marks each
//! step for the report. Nothing here starts kokewm, the probe or drm_info: stand-ins note
//! how they were called.

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use super::sessions::{clients, kokewm_check_config, section, session_dir, shown_file};
use super::{
    SCRIPT, SUBJECT, ScriptRepo, command, commands, holds, kokewm_args, outside_the_allowlist,
    prechecks, sourced, stdout, workspace,
};
use crate::artifacts::Artifacts;

/// S9-1's runs in the order of m5a-plan 7.2, each with the seconds after which the outer
/// `timeout` sends TERM (the check and the hygiene run end by themselves after 30 s).
const S9_1: [(&str, u32); 9] = [
    ("s9-check", 60),
    ("s9-cursor", 900),
    ("s9-cursor-48", 900),
    ("s9-scanout", 1200),
    ("s9-holds", 900),
    ("s9-feedback", 600),
    ("s9-capture", 900),
    ("s9-effects", 900),
    ("s9-hygiene", 60),
];
/// S9-2's (7.3).
const S9_2: [(&str, u32); 6] = [
    ("s9-check", 60),
    ("s9-vrr", 900),
    ("s9-vrr-toggle", 900),
    ("s9-vrr-cursor", 600),
    ("s9-sched", 1500),
    ("s9-hygiene", 60),
];
/// S9-3's (7.4).
const S9_3: [(&str, u32); 6] = [
    ("s9-check", 60),
    ("s9-hdr", 900),
    ("s9-edges", 1200),
    ("s9-config", 600),
    ("s9-lost", 900),
    ("s9-hygiene", 60),
];
/// S9-4's when the user has not switched (7.5): two hours of use after the check.
const S9_4: [(&str, u32); 2] = [("s9-check", 60), ("s9-use", 7800)];

/// The staged tree's directories (scripts/stage.sh), from the repository.
const STAGE_DATA: &str = "target/stage/usr/share/kokewm";
const STAGE_LIB: &str = "target/stage/usr/lib/kokewm";
/// The K0 probe as S9a runs it (target/m5a/s9a/procedure.md), from the main checkout.
const PROBE: &str = "target/m5a/s9a/bin/kms-probe";

fn executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The headings of a dry run's runs, in order.
fn headings(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|l| l.strip_prefix("== "))
        .filter(|l| !l.starts_with("before "))
        .map(|l| l.split_once(':').map_or(l, |(name, _)| name))
        .collect()
}

/// The text of the pre-check `check` (the start of its text) in `checks`, with its verdict.
fn verdict<'a>(checks: &[&'a str], check: &str) -> (&'a str, &'a str) {
    let line = checks
        .iter()
        .find(|l| l[8..].starts_with(check))
        .unwrap_or_else(|| panic!("no pre-check {check} in {checks:#?}"));
    (line[..6].trim(), &line[8..])
}

impl ScriptRepo {
    /// The staged tree of the build `id` (scripts/stage.sh): the host's BUILD and the skel.
    fn stage_s9(&self, id: &str) {
        self.write(
            &format!("{STAGE_LIB}/policy/BUILD"),
            &format!("{id}\n"),
            0o644,
        );
        self.write(
            &format!("{STAGE_DATA}/skel/skel.toml"),
            "sdk_api = 2\n",
            0o644,
        );
    }

    /// The gate's record of S9 for the build `id` (m5a-plan 7.0): each stage with its result.
    fn s9_gate(&self, id: &str, stages: &str) {
        self.write(&format!("target/m5a/s9/gate-{id}.txt"), stages, 0o644);
    }

    /// The packages as the gate's e2e found them for the build `id` (12 の 15).
    fn s9_packages(&self, id: &str, text: &str) {
        self.write(&format!("target/m5a/s9/pacman-q-{id}.txt"), text, 0o644);
    }

    /// Every record S9 needs, of the repository's build.
    fn ready_for_s9(&self) -> String {
        let id = self.build_id();
        self.build(&id, &id);
        self.stage_s9(&id);
        self.s9_gate(
            &id,
            "e2e passed 2026-10-20T01:00:00Z\nheadless_scheduler_ab passed 2026-10-20T02:00:00Z\n",
        );
        let held = self.run(&["--held-packages"]);
        assert!(held.status.success(), "{held:?}");
        self.s9_packages(&id, &stdout(&held));
        id
    }

    /// A stand-in K0 probe that prints its arguments and exits with `status`, and the
    /// record of its sha256 beside it (`recorded`: its own, or another).
    fn k0_probe(&self, status: u8, recorded: Option<&str>) {
        self.write(
            PROBE,
            &format!("#!/bin/sh\necho \"kms-probe $*\"\nexit {status}\n"),
            0o755,
        );
        let sha = match recorded {
            Some(sha) => sha.to_owned(),
            None => {
                let out = Command::new("sha256sum")
                    .arg(self.root.join(PROBE))
                    .output()
                    .unwrap();
                String::from_utf8_lossy(&out.stdout)[..64].to_owned()
            }
        };
        self.write(
            &format!("{PROBE}.sha256"),
            &format!("{sha}  {PROBE}\n"),
            0o644,
        );
    }
}

/// The dry run of each S9 session lists its runs in the order of m5a-plan 7.2–7.5: each
/// runs the subject on the session's directories and the staged tree (its data and its C#
/// policy host, as S8-1's), the check and the hygiene run end by themselves after 30 s,
/// every other run by the exit binding with a foot to type in, s9-lost takes the injection
/// flag and s9-effects the frame-buffer effect's stand-in; the configuration each run writes
/// is one kokewm takes (s9-cursor-48's with the cursor at 48); kokewm's parser takes every
/// command line; every run records its artifacts (7.0).
#[test]
fn the_dry_run_of_each_s9_session_gives_each_row_its_run() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s9");
    let repo = ScriptRepo::new(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let at = |path: &str| format!("{}/{path}", root.display());
    for (scenario, rows) in [
        ("s9-1", &S9_1[..]),
        ("s9-2", &S9_2[..]),
        ("s9-3", &S9_3[..]),
        ("s9-4", &S9_4[..]),
    ] {
        let out = repo.run(&["--dry-run", scenario]);
        let text = stdout(&out);
        artifacts.write(&format!("{scenario}.txt"), &text);
        assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
        assert!(
            !repo.root.join("target/tty-sessions").exists()
                && !repo.root.join("target/tty-runs").exists(),
            "the dry run wrote nothing: {text}"
        );
        let expected: Vec<&str> = rows.iter().map(|(run, _)| *run).collect();
        assert_eq!(headings(&text), expected, "{scenario}: {text}");
        // s9-check's row needs the cursor taken on each of the three heads (m5a-plan 7.2), so
        // the pointer has to visit each.
        assert!(
            text.contains("move the pointer over each of the three monitors"),
            "{scenario}: {text}"
        );
        let runs = commands(&text);
        assert_eq!(runs.len(), rows.len(), "{text}");
        for ((run, argv), &(expected, limit)) in runs.iter().zip(rows) {
            assert_eq!(run, expected);
            let args = kokewm_args(argv).unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"));
            let parsed =
                std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
            if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
                panic!("{run}: kokewm refuses {args:?}: {e}");
            }
            for flags in [
                &["--backend", "tty"][..],
                &["--config-dir", &at(&session_dir("s9", "config"))],
                &["--state-dir", &at(&session_dir("s9", "state"))],
                &["--cache-dir", &at(&session_dir("s9", "cache"))],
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
                *run == "s9-lost",
                "{run}: {args:?}"
            );
            assert_eq!(
                args.iter().any(|a| a == "--debug-invert"),
                *run == "s9-effects",
                "{run}: {args:?}"
            );
            let own_end = matches!(run.as_str(), "s9-check" | "s9-hygiene");
            assert_eq!(
                holds(args, &["--exit-after", "30s"]),
                own_end,
                "{run}: {args:?}"
            );
            let runs = clients(args);
            if own_end {
                assert!(
                    runs.iter().any(|c| c.contains("kokectl debug census")),
                    "{run}: the census at its start: {args:?}"
                );
            } else {
                assert!(
                    runs.iter()
                        .any(|c| c.starts_with("foot --config=/dev/null --working-directory ")),
                    "{run}: a foot to type in: {args:?}"
                );
            }
            if run == "s9-check" {
                for asked in ["kokectl output status", "kokectl debug frames"] {
                    assert!(runs.iter().any(|c| c.contains(asked)), "{asked}: {args:?}");
                }
            }
            if run == "s9-sched" {
                let dir = at("target/tty-runs/YYYYmmdd-HHMMSS-s9-sched");
                assert!(
                    runs.iter().any(|c| *c == format!("sh {dir}/s9.sh sched")),
                    "the scheduler's A/B is driven from within: {args:?}"
                );
                // A client drawing on each head all along (J-1800): vkcube for DP-2, a
                // video for each 60 Hz head.
                let videos = runs.iter().filter(|c| c.starts_with("mpv ")).count();
                let cubes = runs.iter().filter(|c| c.contains("vkcube")).count();
                assert_eq!((videos, cubes), (2, 1), "{args:?}");
            }
            if run == "s9-feedback" {
                assert!(
                    runs.iter()
                        .any(|c| c.contains("weston-simple-dmabuf-feedback")
                            && c.contains("/feedback.log")),
                    "the client's output is kept: {args:?}"
                );
            }
        }

        for &(run, _) in rows {
            let shown = section(&text, run);
            let config = shown_file(
                shown,
                &format!("{}/config.toml", session_dir("s9", "config")),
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
            let size = if run == "s9-cursor-48" { 48 } else { 24 };
            assert!(
                config.lines().any(|l| l == format!("size = {size}")),
                "{run}: the cursor at {size}: {config}"
            );
            assert!(
                shown.contains("artifacts.txt (the build"),
                "{run} records its artifacts: {shown}"
            );
            let outputs = shown_file(
                shown,
                &format!("{}/outputs.toml", session_dir("s9", "config")),
            );
            // HDR runs up to 60 Hz (hdr_max_refresh_hz): s9-hdr drives DP-2 at 60 Hz.
            let dp2 = if run == "s9-hdr" { 60 } else { 144 };
            assert!(
                outputs.contains(&format!("mode = \"3840x2160@{dp2}\"")),
                "{run}: {outputs}"
            );
            let dir = artifacts.path(&format!("check-{scenario}-{run}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("config.toml"), &config).unwrap();
            fs::write(dir.join("outputs.toml"), &outputs).unwrap();
            let (code, said) = kokewm_check_config(&dir);
            assert_eq!(code, 0, "{run}: kokewm refuses the session's files: {said}");
            if !matches!(run, "s9-check" | "s9-hygiene") {
                let path = format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/s9.sh");
                shown_file(shown, &path);
            }
        }
    }
}

/// S9a (m5a-plan 7.1, target/m5a/s9a/procedure.md): drm_info's dump, then the K0 probe from
/// the main checkout's target/m5a/s9a/bin with its output in the run's directory; the
/// baseline runs by its name alone, as s7a-baseline on a session of its own. The pre-checks
/// find the probe built, as the record beside it says (its sha256), and its dry run passing.
#[test]
fn the_dry_run_of_s9a_runs_drm_info_and_the_k0_probe() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s9a");
    let repo = ScriptRepo::new(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let out = repo.run(&["--dry-run", "s9a"]);
    let text = stdout(&out);
    artifacts.write("s9a.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no probe: {text}");
    assert_eq!(headings(&text), ["s9a-info", "s9a-probe"], "{text}");
    let runs = commands(&text);
    let (_, info) = &runs[0];
    assert!(holds(info, &["drm_info", "-j"]), "{info:?}");
    let (_, probe) = &runs[1];
    let dir = format!(
        "{}/target/tty-runs/YYYYmmdd-HHMMSS-s9a-probe",
        root.display()
    );
    assert!(
        holds(
            probe,
            &[
                &format!("{}/{PROBE}", root.display()),
                "--out",
                &format!("{dir}/k0")
            ]
        ),
        "{probe:?}"
    );
    assert!(
        holds(probe, &["--signal=TERM", "--kill-after=30s", "600s"]),
        "{probe:?}"
    );
    assert!(
        section(&text, "s9a-info").contains("drm_info.json"),
        "{text}"
    );
    let checks = prechecks(&text);
    assert_eq!(
        verdict(&checks, "the K0 probe is built").0,
        "FAIL",
        "{text}"
    );

    repo.k0_probe(0, None);
    let text = stdout(&repo.run(&["--dry-run", "s9a"]));
    artifacts.write("s9a-probe-built.txt", &text);
    let checks = prechecks(&text);
    for check in [
        "the K0 probe is built",
        "the K0 probe is the one recorded",
        "the K0 probe's dry run passes",
    ] {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }
    assert!(
        !checks.iter().any(|l| l.contains("the subject")),
        "S9a's own runs need no subject: {text}"
    );

    repo.k0_probe(0, Some(&"0".repeat(64)));
    let text = stdout(&repo.run(&["--dry-run", "s9a"]));
    let checks = prechecks(&text);
    assert_eq!(
        verdict(&checks, "the K0 probe is the one recorded").0,
        "FAIL",
        "{text}"
    );
    repo.k0_probe(4, None);
    let text = stdout(&repo.run(&["--dry-run", "s9a"]));
    let checks = prechecks(&text);
    assert_eq!(
        verdict(&checks, "the K0 probe's dry run passes").0,
        "FAIL",
        "{text}"
    );

    let text = stdout(&repo.run(&["--dry-run", "s9a-baseline"]));
    artifacts.write("s9a-baseline.txt", &text);
    assert_eq!(headings(&text), ["s9a-baseline"], "{text}");
    let (_, argv) = &commands(&text)[0];
    let args = kokewm_args(argv).expect("the subject");
    assert!(holds(args, &["--exit-after", "600s"]), "{args:?}");
    assert!(
        holds(
            args,
            &[
                "--config-dir",
                &format!("{}/{}", root.display(), session_dir("s9a", "config"))
            ]
        ),
        "{args:?}"
    );
}

/// The pre-checks of S9 (m5a-plan 7.0; m5a-s9 1.2): the staged tree is this build's, the
/// gate's record of this build has every stage passed (the whole e2e and the headless A/B),
/// and the packages held back are as the gate's e2e found them; another build's records do
/// not count.
#[test]
fn the_s9_pre_checks_bind_the_gates_record_to_the_build() {
    let artifacts = Artifacts::new("tty_run_s9_prechecks");
    let repo = ScriptRepo::new(&artifacts);
    const CHECKS: [&str; 3] = [
        "the staged tree is this build's",
        "the gate passed on this build",
        "the held packages are as the gate found them",
    ];
    let dry = |what: &str| {
        let text = stdout(&repo.run(&["--dry-run", "s9-scanout"]));
        artifacts.write(&format!("{what}.txt"), &text);
        text
    };
    let text = dry("none");
    let checks = prechecks(&text);
    for check in CHECKS {
        assert_eq!(verdict(&checks, check).0, "FAIL", "{check}: {text}");
    }

    let id = repo.ready_for_s9();
    let text = dry("ready");
    let checks = prechecks(&text);
    for check in CHECKS {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }

    repo.s9_gate(
        &id,
        "e2e passed 2026-10-20T01:00:00Z\nheadless_scheduler_ab failed 2026-10-20T02:00:00Z\n",
    );
    let text = dry("ab-failed");
    let (failed, said) = verdict(&prechecks(&text), CHECKS[1]);
    assert_eq!(failed, "FAIL", "{text}");
    assert!(said.contains("headless_scheduler_ab failed"), "{said}");
    repo.s9_gate(&id, "e2e passed 2026-10-20T01:00:00Z\n");
    let text = dry("no-ab");
    let (failed, said) = verdict(&prechecks(&text), CHECKS[1]);
    assert_eq!(failed, "FAIL", "{text}");
    assert!(said.contains("no headless_scheduler_ab"), "{said}");
    repo.s9_gate(
        "another-build",
        "e2e passed 2026-10-20T01:00:00Z\nheadless_scheduler_ab passed 2026-10-20T02:00:00Z\n",
    );
    fs::remove_file(repo.root.join(format!("target/m5a/s9/gate-{id}.txt"))).unwrap();
    let text = dry("other-build");
    assert_eq!(verdict(&prechecks(&text), CHECKS[1]).0, "FAIL", "{text}");

    repo.s9_packages(&id, "kernel 0.0.0-old\nmesa 1:0.0.1-1\n");
    let text = dry("moved");
    let (failed, said) = verdict(&prechecks(&text), CHECKS[2]);
    assert_eq!(failed, "FAIL", "{text}");
    assert!(said.contains("kernel 0.0.0-old"), "{said}");
}

/// What an S9 run runs (m5a-plan 7.0; m5a-s9 1.3), recorded before it starts as S8's are,
/// with kokectl's sha256 and Smithay's pinned rev and kokeWM's patch of it beside them; a
/// probe run of S9a records the probe's sha256 instead of the subject's.
#[test]
fn an_s9_run_records_the_artifacts_it_runs() {
    let artifacts = Artifacts::new("tty_run_s9_artifacts");
    let repo = ScriptRepo::new(&artifacts);
    repo.write(
        "Cargo.toml",
        "[workspace.dependencies]\nsmithay = { git = \"https://github.com/Smithay/smithay.git\", \
         rev = \"8a270232f1bfc416c781273c98a3f52a812a0bba\", default-features = false }\n",
        0o644,
    );
    repo.write("third_party/smithay/kokewm.patch", "the patch\n", 0o644);
    repo.write("target/tty-subject/session/kokectl", "not kokectl\n", 0o755);
    let id = repo.ready_for_s9();
    let config = artifacts.path("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), "[ime]\nenabled = false\n").unwrap();
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let text = sourced(
        &repo.script(),
        "tree_id=$(build_id) && write_artifacts \"$1\" \"$2\" s9 && cat \"$1/artifacts.txt\"",
        &[run.to_str().unwrap(), config.to_str().unwrap()],
    );
    let keys: Vec<&str> = text
        .lines()
        .map(|l| l.split_once(": ").unwrap_or_else(|| panic!("{l}")).0)
        .collect();
    assert_eq!(
        keys,
        [
            "build",
            "commit",
            "kokewm sha256",
            "config sha256",
            "host build",
            "KokeSdkApi",
            "kokectl sha256",
            "smithay"
        ],
        "{text}"
    );
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}: ")))
            .unwrap()
            .to_owned()
    };
    assert_eq!(value("build"), id);
    let kokectl = Command::new("sha256sum")
        .arg(repo.root.join("target/tty-subject/session/kokectl"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&kokectl.stdout).starts_with(&value("kokectl sha256")),
        "{text}"
    );
    let smithay = value("smithay");
    let (rev, patch) = smithay.split_once(" patch sha256 ").expect("rev and patch");
    assert_eq!(rev, "8a270232f1bfc416c781273c98a3f52a812a0bba");
    assert_eq!(patch.len(), 64, "{smithay}");

    // The probe's run: the probe and its recorded sha256 instead of the subject.
    repo.k0_probe(0, None);
    let text = sourced(
        &repo.script(),
        "tree_id=$(build_id) && write_probe_artifacts \"$1\" && cat \"$1/artifacts.txt\"",
        &[run.to_str().unwrap()],
    );
    let probe = Command::new("sha256sum")
        .arg(repo.root.join(PROBE))
        .output()
        .unwrap();
    let probe_sha = String::from_utf8_lossy(&probe.stdout)[..64].to_owned();
    assert_eq!(
        text,
        format!("build: {id}\nprobe sha256: {probe_sha}\nprobe recorded sha256: {probe_sha}\n"),
    );
}

/// The S9 runs' helper (m5a-s9 2): each step the user (or the run itself) takes goes to
/// marks.log with the time, as the report reads its sections; kokectl is the run's; the
/// scheduler's A/B switches the prediction on and off in turns after its warm-up; a loss is
/// injected only once kokewm rebuilt the one before.
#[test]
fn the_s9_helper_marks_each_step_for_the_report() {
    let artifacts = Artifacts::new("tty_run_s9_helper");
    let dir = artifacts.path("run");
    fs::create_dir_all(dir.join("bin")).unwrap();
    let script = sourced(
        &workspace().join(SCRIPT),
        "s9_helper \"$1\"",
        &[dir.to_str().unwrap()],
    );
    fs::write(dir.join("s9.sh"), &script).unwrap();
    fs::write(dir.join("kokewm.log"), "").unwrap();
    for tool in ["kokectl", "grim", "swaylock", "mpv", "notify-send"] {
        executable(
            &dir.join(format!("bin/{tool}")),
            &format!(
                "#!/bin/sh\necho \"{tool} $*\" >>\"$(dirname \"$0\")/../calls\"\n\
                 [ \"{tool}\" != grim ] || [ ! -e \"$(dirname \"$0\")/../fail-grim\" ] || exit 1\n\
                 [ \"{tool}\" != grim ] || echo png >\"$(eval echo \\${{$#}})\"\n\
                 [ \"$*\" != \"debug gpu-lost\" ] || \
                 [ ! -e \"$(dirname \"$0\")/../fail-gpu-lost\" ] || exit 1\n"
            ),
        );
    }
    executable(&dir.join("bin/sleep"), "#!/bin/sh\nexit 0\n");
    let helper = |args: &[&str]| {
        let out = Command::new("sh")
            .arg(dir.join("s9.sh"))
            .args(args)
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
    let marks = || {
        fs::read_to_string(dir.join("marks.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| {
                let (time, mark) = l.split_once(' ').unwrap();
                assert!(
                    time.len() == 27 && time.ends_with('Z') && time.as_bytes()[10] == b'T',
                    "{l}"
                );
                mark.to_owned()
            })
            .collect::<Vec<_>>()
    };
    let calls = || fs::read_to_string(dir.join("calls")).unwrap_or_default();

    for args in [
        &["census"][..],
        &["capture"],
        &["capture", "cursor"],
        &["lock"],
        &["dpms"],
        &["hdr"],
        &["still"],
        &["sdr"],
        &["output-off"],
        &["notify"],
        &["video"],
        &["config"],
    ] {
        let (code, said) = helper(args);
        assert_eq!(code, Some(0), "{args:?}: {said}");
    }
    let got = marks();
    let shots = |name: &str| -> Vec<&str> {
        got.iter()
            .filter(|m| m.starts_with(&format!("{name}-shot ")))
            .map(String::as_str)
            .collect()
    };
    for name in ["capture", "capture-cursor"] {
        let expected: Vec<String> = (1..=20)
            .flat_map(|i| {
                [
                    format!("{name}-shot start"),
                    format!("{name}-shot end ok {i}"),
                ]
            })
            .collect();
        assert_eq!(shots(name), expected, "{got:?}");
    }
    let without_values: Vec<&str> = got
        .iter()
        .filter(|m| !m.contains("-shot "))
        .map(|m| m.split(" captures=").next().unwrap())
        .collect();
    assert_eq!(
        without_values,
        [
            "census",
            "capture start",
            "capture end",
            "capture-cursor start",
            "capture-cursor end",
            "lock start",
            "lock end",
            "dpms start",
            "dpms end",
            "hdr start",
            "still start",
            "still end",
            "hdr end",
            "output-off start",
            "output-off end",
            "notify",
            "video start",
            "video end",
            "config start",
            "config end",
        ],
        "{got:?}"
    );
    let capture_end = got.iter().find(|m| m.starts_with("capture end")).unwrap();
    assert!(
        capture_end.contains(" captures=20") && capture_end.contains(" sha256="),
        "{capture_end}"
    );
    let called = calls();
    for call in [
        "kokectl debug census",
        "grim -o DP-2 ",
        "grim -c -o DP-2 ",
        "swaylock",
        "kokectl output * power off",
        "kokectl output * power on",
        "kokectl output DP-2 hdr on",
        "kokectl output DP-2 hdr off",
        "kokectl output DP-4 power off",
        "notify-send",
        "mpv --no-config --fs --length=60",
        "kokectl output test",
    ] {
        assert!(called.contains(call), "{call} in {called}");
    }

    // A shot grim failed is marked so and not counted.
    fs::remove_file(dir.join("marks.log")).unwrap();
    fs::write(dir.join("fail-grim"), "").unwrap();
    let (code, said) = helper(&["capture"]);
    assert_eq!(code, Some(0), "{said}");
    fs::remove_file(dir.join("fail-grim")).unwrap();
    let got = marks();
    let failed = got
        .iter()
        .filter(|m| m.starts_with("capture-shot end failed "))
        .count();
    assert_eq!(failed, 20, "{got:?}");
    assert!(
        got.last().unwrap().starts_with("capture end captures=0 "),
        "{got:?}"
    );

    // The still section starts once the pointer moves and ends before it may stop: the gaps
    // at its edges count (the report's longest wait).
    let (code, said) = helper(&["still"]);
    assert_eq!(code, Some(0), "{said}");
    let moving = said.find("keep moving").expect(&said);
    let start = said.find("still start").expect(&said);
    let end = said.find("still end").expect(&said);
    let stop = said.find("stop moving").expect(&said);
    assert!(moving < start && start < end && end < stop, "{said}");

    fs::remove_file(dir.join("marks.log")).unwrap();
    fs::remove_file(dir.join("calls")).unwrap();
    let (code, said) = helper(&["sched", "0", "0"]);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(
        marks(),
        [
            "sched warm-up",
            "sched on",
            "sched off",
            "sched on",
            "sched off",
            "sched on",
            "sched off",
            "sched on",
            "sched off",
            "sched end",
        ]
    );
    assert_eq!(
        calls()
            .lines()
            .filter(|l| l.starts_with("kokectl debug scheduler predictive "))
            .count(),
        8,
        "{}",
        calls()
    );

    fs::remove_file(dir.join("marks.log")).unwrap();
    fs::remove_file(dir.join("calls")).unwrap();
    let (code, said) = helper(&["lost"]);
    assert_eq!(code, Some(1), "kokewm never logged the rebuild: {said}");
    assert_eq!(marks(), ["lost 1 start", "lost 1 not rebuilt"]);
    let (code, said) = helper(&["lost"]);
    assert_eq!(code, Some(1), "the first is not rebuilt yet: {said}");
    assert_eq!(calls().lines().count(), 1, "{}", calls());
    fs::write(
        dir.join("kokewm.log"),
        "2026-10-20T01:00:00.000000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 \
         epoch=1 timeline_from=1 outcome=idle devices=1\n",
    )
    .unwrap();
    fs::write(dir.join("marks.log"), "").unwrap();
    let (code, said) = helper(&["lost", "dpms"]);
    assert_eq!(code, Some(1), "the second is not rebuilt: {said}");
    let called = calls();
    for call in [
        "kokectl debug gpu-lost",
        "kokectl output DP-4 power off",
        "kokectl output DP-4 power on",
    ] {
        assert!(called.contains(call), "{call} in {called}");
    }
    assert_eq!(marks(), ["lost 2 start", "lost 2 not rebuilt"]);

    // A loss kokectl did not inject may be tried again.
    fs::write(
        dir.join("kokewm.log"),
        "2026-10-20T01:00:00.000000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 \
         epoch=1 timeline_from=1 outcome=idle devices=1\n\
         2026-10-20T01:01:00.000000Z  INFO kokewm_core::app::recovery: gpu recovered n=2 \
         epoch=2 timeline_from=1 outcome=idle devices=1\n",
    )
    .unwrap();
    fs::write(dir.join("marks.log"), "").unwrap();
    fs::write(dir.join("fail-gpu-lost"), "").unwrap();
    let injections = || calls().matches("kokectl debug gpu-lost").count();
    let before = injections();
    let (code, said) = helper(&["lost"]);
    assert_eq!(code, Some(1), "kokectl refused it: {said}");
    assert_eq!(marks(), ["lost 3 start", "lost 3 failed"]);
    fs::remove_file(dir.join("fail-gpu-lost")).unwrap();
    let (code, said) = helper(&["lost"]);
    assert_eq!(code, Some(1), "the third is not rebuilt: {said}");
    assert_eq!(injections(), before + 2, "{}", calls());
    assert_eq!(
        marks(),
        [
            "lost 3 start",
            "lost 3 failed",
            "lost 3 start",
            "lost 3 not rebuilt"
        ]
    );
}

/// S9's runs go to the desktop and back only in s9-edges, which waits for the routing gate
/// as S8's s8-edges does; s9-lost's injected losses are allowed in its log, and only there.
#[test]
fn s9_edges_goes_through_the_routing_gate_and_s9_lost_allows_its_losses() {
    let artifacts = Artifacts::new("tty_run_s9_edges_and_lost");
    let repo = ScriptRepo::new(&artifacts);
    let text = stdout(&repo.run(&["--dry-run", "s9-3"]));
    for (run, gated) in [
        ("s9-check", false),
        ("s9-hdr", false),
        ("s9-edges", true),
        ("s9-lost", false),
    ] {
        assert_eq!(
            section(&text, run).contains("the routing gate"),
            gated,
            "{run}: {text}"
        );
    }
    let lost = "2026-10-20T01:00:00.000000Z  WARN kokewm_core::app::recovery: gpu lost \
                epoch=1 reason=injected\n";
    assert!(outside_the_allowlist(&artifacts, "lost.log", lost, "s9-lost").is_empty());
    assert_eq!(
        outside_the_allowlist(&artifacts, "edges.log", lost, "s9-edges").len(),
        1
    );
}

/// The list names S9a's and S9's sessions with their runs; the subject's path is the one the
/// pre-checks look for.
#[test]
fn the_list_names_s9a_and_the_s9_sessions() {
    let artifacts = Artifacts::new("tty_run_s9_list");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--list"]);
    let text = stdout(&out);
    for line in [
        "s9a: s9a-info s9a-probe",
        "s9a-baseline",
        "s9-1: s9-check s9-cursor s9-cursor-48 s9-scanout s9-holds s9-feedback s9-capture \
         s9-effects s9-hygiene",
        "s9-2: s9-check s9-vrr s9-vrr-toggle s9-vrr-cursor s9-sched s9-hygiene",
        "s9-3: s9-check s9-hdr s9-edges s9-config s9-lost s9-hygiene",
        "s9-4: s9-check s9-use",
    ] {
        assert!(text.lines().any(|l| l == line), "{line} in {text}");
    }
    assert!(SUBJECT.ends_with("/kokewm"));
}

/// After S9a's probe the summary says what its pass line said and what to do next
/// (target/m5a/s9a/procedure.md), from the lines its summary.txt really has (the probe's
/// `report.rs`: the `session:` line's restore, `RESTORE FAILED` and `RESTORE UNVERIFIED`,
/// the pass line's `restored` verdict): the restore's evidence before the exit code
/// (cp-m5a-2-review B4-1). Without evidence that DP-2 was put back or never touched, it says
/// stop and fails.
#[test]
fn the_summary_of_the_probe_run_follows_its_pass_line() {
    let artifacts = Artifacts::new("tty_run_s9a_next_step");
    let dir = artifacts.path("run");
    fs::create_dir_all(dir.join("k0")).unwrap();
    let next = |rc: &str| {
        sourced(
            &workspace().join(SCRIPT),
            "k0_next_step \"$1\" \"$2\"; echo \"status $?\"",
            &[rc, dir.to_str().unwrap()],
        )
    };
    let summary = |restore: &str, after: &str, pass_line: &str| {
        fs::write(
            dir.join("k0/summary.txt"),
            format!(
                "kms-probe  end: done\nsession: 0 pause(s), 0 KMS call(s) refused while \
                 paused, restore {restore}\n{after}{pass_line}\n"
            ),
        )
        .unwrap();
    };
    let said = next("0");
    assert!(said.contains("no summary.txt"), "{said}");
    assert!(
        said.contains("next: stop"),
        "no summary, no evidence: {said}"
    );
    assert!(said.ends_with("status 1\n"), "{said}");

    summary("ok", "", K0_PASSED);
    let said = next("0");
    assert!(said.contains("K0 pass line: PASS"), "{said}");
    assert!(said.contains("next: go on"), "{said}");
    assert!(said.ends_with("status 0\n"), "{said}");

    summary("ok", "", K0_NOT_PASSED_RESTORED);
    let said = next("3");
    assert!(said.contains("ran to the end"), "{said}");
    assert!(said.contains("go on"), "{said}");

    summary(
        "refused (EINVAL)",
        "RESTORE FAILED: the restore commit was refused (EINVAL). Go back to the desktop with \
         Ctrl+Alt+F<its VT>: it sets every output again.\n",
        K0_NOT_PASSED,
    );
    let said = next("3");
    assert!(
        said.contains("next: stop"),
        "exit 3 with a failed restore: {said}"
    );
    assert!(!said.contains("go on"), "{said}");
    assert!(said.ends_with("status 1\n"), "{said}");

    summary(
        "committed, but not read back",
        "RESTORE UNVERIFIED: the restore commit was taken, but the device could not be read \
         back (EIO). Go back to the desktop with Ctrl+Alt+F<its VT>: it sets every output \
         again.\n",
        K0_NOT_PASSED_RESTORED,
    );
    let said = next("0");
    assert!(said.contains("next: stop"), "an unverified restore: {said}");

    summary(
        "skipped (stopped before any change: no commit reached the device)",
        "",
        K0_NOT_PASSED_UNTOUCHED,
    );
    let said = next("4");
    assert!(said.contains("touched nothing"), "{said}");
    assert!(said.contains("go on"), "{said}");
    assert!(said.ends_with("status 0\n"), "{said}");

    // The probe's own table (target/m5a/s9a/procedure.md 5; cp-m5a-4-review G4-3): a probe
    // that changed DP-2 and put it back, then stopped early (4 after the gray), or that the
    // outer timeout ended, stops S9a there; one stopped before any change goes on only when
    // it stopped by itself (4).
    summary("ok", "", K0_NOT_PASSED_RESTORED);
    for rc in ["4", "124", "137", "101"] {
        let said = next(rc);
        assert!(said.contains("next: stop"), "exit {rc}, put back: {said}");
        assert!(!said.contains("go on"), "{said}");
        assert!(said.ends_with("status 1\n"), "{said}");
    }
    summary(
        "skipped (stopped before any change: no commit reached the device)",
        "",
        K0_NOT_PASSED_UNTOUCHED,
    );
    for rc in ["124", "137"] {
        let said = next(rc);
        assert!(said.contains("next: stop"), "exit {rc}, untouched: {said}");
        assert!(said.ends_with("status 1\n"), "{said}");
    }

    summary("not reached", "", K0_NOT_PASSED);
    for rc in ["4", "124", "137"] {
        let said = next(rc);
        assert!(said.contains("next: stop"), "exit {rc}, no restore: {said}");
        assert!(said.ends_with("status 1\n"), "{said}");
    }

    // 1 without a summary: the probe ended before it took the seat (its one line on stderr)
    // and changed nothing, unless an earlier probe still runs, which stops S9a.
    fs::remove_file(dir.join("k0/summary.txt")).unwrap();
    let said = next("1");
    assert!(said.contains("next: stop"), "exit 1, no reason: {said}");
    fs::write(
        dir.join("stderr.log"),
        "kms-probe: no connector DP-2 on any card\n",
    )
    .unwrap();
    let said = next("1");
    assert!(said.contains("changed nothing"), "{said}");
    assert!(said.contains("go on"), "{said}");
    assert!(said.ends_with("status 0\n"), "{said}");
    fs::write(
        dir.join("stderr.log"),
        "kms-probe: run/k0/kms-probe.pid: kms-probe 777 is still running; do not go on: stop \
         it by its pid from the desktop first\n",
    )
    .unwrap();
    let said = next("1");
    assert!(
        said.contains("next: stop"),
        "an earlier probe still runs: {said}"
    );
    assert!(said.contains("still running"), "{said}");
    assert!(said.ends_with("status 1\n"), "{said}");
    let said = next("0");
    assert!(
        said.contains("next: stop"),
        "exit 0 without a summary: {said}"
    );
}

/// cp-m5a-4-review G4-3: S9a goes on after its probe only as the probe's next step says. A
/// probe that ends with 0 but leaves no summary.txt (its write failed) shows nothing of
/// DP-2's restore: `run_all` stops after it with a status that is not 0, and the run after
/// it does not start. Nothing here touches the machine: the probe is a stand-in, and the
/// script's looks at the display, the journal and udev answer nothing.
#[test]
fn a_probe_run_without_evidence_stops_the_runs_after_it() {
    let artifacts = Artifacts::new("tty_run_s9a_no_evidence_stops");
    let repo = ScriptRepo::new(&artifacts);
    repo.k0_probe(0, None);
    let mut child = command("bash")
        .arg("-c")
        .arg(
            r#"source "$1" || exit 99
eval "real_$(declare -f run_one)"
run_one() {
  if [[ $1 == s9a-probe ]]; then
    real_run_one "$@"
  else
    echo "started $1"
    started=true passed=true rc=0
  fi
}
tree_id=stand-in
snapshot_state() { :; }
snapshot_session() { :; }
settle_state() { :; }
desktop_log() { :; }
journalctl() { :; }
start_hotplug() { :; }
stop_hotplug() { :; }
flush_input() { :; }
sleep() { :; }
run_all s9a-probe s9a-baseline
echo "run_all $?""#,
        )
        .arg("bash")
        .arg(repo.script())
        .current_dir(&repo.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("bash runs");
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let said = stdout(&out);
    artifacts.write("said.txt", &said);
    artifacts.write("stderr.txt", &out.stderr);
    assert_ne!(out.status.code(), Some(99), "{out:?}");
    assert!(said.contains("== s9a-probe"), "{said}");
    let runs: Vec<_> = fs::read_dir(repo.root.join("target/tty-runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let [run] = &runs[..] else {
        panic!("one run: {runs:?}");
    };
    let probe_said = fs::read_to_string(run.join("stdout.log")).unwrap();
    assert!(
        probe_said.contains("kms-probe --out "),
        "the stand-in ran: {probe_said}"
    );
    assert!(said.contains("no summary.txt"), "{said}");
    assert!(said.contains("next: stop"), "{said}");
    assert!(said.contains("stopped after s9a-probe"), "{said}");
    assert!(!said.contains("started s9a-baseline"), "{said}");
    assert!(said.ends_with("run_all 1\n"), "{said}");
}

/// The K0 probe's pass lines as its summary writes them (the probe's `report.rs`; the same
/// as `tty_report::s9`'s): passed, not passed with the restore failed, with it passed, and
/// stopped before any change (nothing exercised; the restore's verdict is Pass or Fail only).
const K0_PASSED: &str = "K0 pass line: PASS (seat Pass, no call while paused Pass, resumed Pass, \
                         restored Pass, nothing left Pass)";
const K0_NOT_PASSED: &str = "K0 pass line: NOT PASSED (seat Pass, no call while paused \
                             NotExercised, resumed NotExercised, restored Fail, nothing left \
                             Pass)";
const K0_NOT_PASSED_RESTORED: &str = "K0 pass line: NOT PASSED (seat Pass, no call while paused \
                                      Pass, resumed Fail, restored Pass, nothing left Pass)";
const K0_NOT_PASSED_UNTOUCHED: &str = "K0 pass line: NOT PASSED (seat Pass, no call while \
                                       paused NotExercised, resumed NotExercised, restored \
                                       Fail, nothing left Pass)";

/// cp-m5a-2-review B4-2: the probe's ways out stop it from the desktop by the PID of its
/// file only once `/proc/<pid>/exe` is the probe (J-1686's line), TERM and then KILL alike.
#[test]
fn the_probes_ways_out_signal_only_the_probe() {
    let artifacts = Artifacts::new("tty_run_s9a_ways_out");
    let repo = ScriptRepo::new(&artifacts);
    repo.k0_probe(0, None);
    let text = stdout(&repo.run(&["--dry-run", "s9a"]));
    artifacts.write("s9a.txt", &text);
    let probe = section(&text, "s9a-probe");
    assert!(probe.contains("readlink /proc/$p/exe"), "{probe}");
    assert!(probe.contains("readlink -f "), "{probe}");
    assert!(
        probe.contains("kill -TERM $p || echo 'not the probe'"),
        "{probe}"
    );
    assert!(probe.contains("-KILL"), "{probe}");
    assert!(!probe.contains("kill -TERM $(cat"), "{probe}");
}

/// cp-m5a-2-review B4-4: an S9 run whose session's first desktop fingerprint cannot be
/// taken does not start (its reason says so); once the session has one, it is kept and the
/// next runs start whatever the fingerprint does.
#[test]
fn an_s9_run_does_not_start_without_the_sessions_first_fingerprint() {
    let artifacts = Artifacts::new("tty_run_s9_fingerprint_start");
    let repo = ScriptRepo::new(&artifacts);
    repo.write(SUBJECT, "#!/bin/sh\nexit 0\n", 0o755);
    let fingerprint = |works: bool| {
        repo.write(
            "scripts/desktop-fingerprint.sh",
            if works {
                "#!/bin/sh\necho 'process Xwayland 1'\n"
            } else {
                "#!/bin/sh\necho 'no session bus' >&2\nexit 1\n"
            },
            0o755,
        );
    };
    let home = repo.root.join("session");
    fs::create_dir_all(home.join("config")).unwrap();
    fs::write(home.join("config/config.toml"), "").unwrap();
    let problem = || {
        sourced(
            &repo.script(),
            "s8= s9=true\nprepare_run() { :; }\nwrite_artifacts() { :; }\nmkdir -p run\n\
             session_run_problem \"$1\" run; echo \"status $?\"",
            &[home.to_str().unwrap()],
        )
    };

    fingerprint(false);
    let said = problem();
    assert!(
        said.contains("cannot record the desktop fingerprint before the first S9 run"),
        "{said}"
    );
    assert!(said.ends_with("status 1\n"), "{said}");
    assert!(!home.join("fingerprint-before.txt").exists());

    fingerprint(true);
    assert_eq!(problem(), "status 0\n");
    let kept = fs::read_to_string(home.join("fingerprint-before.txt")).unwrap();
    assert_eq!(kept, "process Xwayland 1\n");
    fingerprint(false);
    assert_eq!(problem(), "status 0\n", "the session's start is kept");
}
