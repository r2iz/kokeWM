// SPDX-License-Identifier: GPL-3.0-or-later
//! S10, M5b's sessions on the TTY (m5b-plan 7.0–7.3; docs/design/m5b-s10.md):
//! `scripts/tty-run.sh`'s s10-1a, s10-1b and s10-1c without a VT, a seat or a device. Their
//! dry runs, the pre-checks that bind them to the build the gate passed on and to S9 (the way
//! back to S9's build taken once, S9 passed), the test patterns as their manifest says, the
//! artifacts each run records, the way back to S9 itself (`--s9-return`), and the helper the
//! user runs in them. Nothing here starts kokewm, mpv, grim or the WSI client: stand-ins note
//! how they were called.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use super::sessions::{clients, kokewm_check_config, section, session_dir, shown_file};
use super::{
    BUILD_FILE, SCRIPT, ScriptRepo, commands, holds, kokewm_args, outside_the_allowlist, prechecks,
    sourced, stdout, workspace,
};
use crate::artifacts::Artifacts;

/// S10-1a's runs in the order of m5b-plan 7.1, each with the seconds after which the outer
/// `timeout` sends TERM (the check and the hygiene run end by themselves after 30 s).
const S10_1A: [(&str, u32); 6] = [
    ("s10-check", 60),
    ("s10-sdr", 900),
    ("s10-mpv", 1200),
    ("s10-path", 900),
    ("s10-wsi", 600),
    ("s10-hygiene", 60),
];
/// S10-1b's (7.2).
const S10_1B: [(&str, u32); 6] = [
    ("s10-check", 60),
    ("s10-yuv", 1200),
    ("s10-capture", 900),
    ("s10-switch", 900),
    ("s10-lost", 1200),
    ("s10-hygiene", 60),
];
/// S10-1c's (7.3): s10-144 with drm.debug held, then its comparison at 60 Hz.
const S10_1C: [(&str, u32); 4] = [
    ("s10-check", 60),
    ("s10-144", 900),
    ("s10-144-60", 600),
    ("s10-hygiene", 60),
];

/// S10-2's runs (7.4): the real session, each ended by the exit binding.
const S10_2: [(&str, u32); 4] = [
    ("s10-game", 1800),
    ("s10-portal", 900),
    ("s10-chromium", 900),
    ("s10-daily", 2400),
];

/// The staged tree's directories (scripts/stage.sh), from the repository.
const STAGE_DATA: &str = "target/stage/usr/share/kokewm";
const STAGE_LIB: &str = "target/stage/usr/lib/kokewm";
/// S10's records (the gate's, the way back to S9) and test patterns, in the main checkout.
const RECORDS: &str = "target/m5b/s10";
const MEDIA: &str = "target/m5b/media";
/// The S9 tree in the main checkout, and the WSI test client beside the subject.
const S9_TREE: &str = "target/session-s9";
const WSI_CLIENT: &str = "target/tty-subject/session/examples/wsi_client";
/// The pre-checks S10 adds to a session run's, by the start of their text.
const S10_CHECKS: [&str; 7] = [
    "the staged tree is this build's",
    "the gate passed on this build",
    "the packages S10 holds back are as the gate found them",
    "S9 passed",
    "the way back to S9's build was taken once",
    "the test patterns are as their manifest says",
    "the WSI test client",
];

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

fn sha256(path: &Path) -> String {
    let out = Command::new("sha256sum").arg(path).output().unwrap();
    String::from_utf8_lossy(&out.stdout)[..64].to_owned()
}

impl ScriptRepo {
    /// Sets the modification time of `path` in the repository to `when` (touch -d).
    fn age(&self, path: &str, when: &str) {
        let status = Command::new("touch")
            .arg("-d")
            .arg(when)
            .arg(self.root.join(path))
            .status()
            .unwrap();
        assert!(status.success(), "touch -d {when} {path}");
    }

    /// The staged tree of the build `id` (scripts/stage.sh): the host's BUILD and the skel.
    fn stage_s10(&self, id: &str) {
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

    /// The gate's record of S10 for the build `id` (m5b-plan 7.0).
    fn s10_gate(&self, id: &str, stages: &str) {
        self.write(&format!("{RECORDS}/gate-{id}.txt"), stages, 0o644);
    }

    /// The test patterns and their manifest (m5b-s10 3.2): two files with their sha256.
    fn s10_patterns(&self) {
        let mut listed = Vec::new();
        for name in ["pq-steps", "hdr10-motion"] {
            let file = format!("{name}-3840x2160.mkv");
            self.write(&format!("{MEDIA}/{file}"), &format!("{name}\n"), 0o644);
            let sha = sha256(&self.root.join(format!("{MEDIA}/{file}")));
            listed.push(format!("{{\"file\": \"{file}\", \"sha256\": \"{sha}\"}}"));
        }
        self.write(
            &format!("{MEDIA}/manifest-3840x2160.json"),
            &format!(
                "{{\"generator_sha256\": \"{}\", \"patterns\": [{}]}}\n",
                "0".repeat(64),
                listed.join(", ")
            ),
            0o644,
        );
    }

    /// The S9 tree (a checkout of its own in the main checkout's target/session-s9) with its
    /// subject built, its summary saying S9 passed on `passed` (its own build if `None`), and
    /// an s9-check of its build that ended with `check` (none if `None`). Its build ID.
    fn s9_tree(&self, passed: Option<&str>, check: Option<u8>) -> String {
        let root = self.root.join(S9_TREE);
        let s9 = if root.join(".git").exists() {
            ScriptRepo { root }
        } else {
            ScriptRepo::at(root)
        };
        let id = s9.build_id();
        s9.build(&id, &id);
        s9.write(
            "target/tty-runs/s9-summary.txt",
            &format!(
                "S9 rows on build {id} (m5a-plan 7.6):\n  s9-check       PASS\nS9: PASS on build {}\n",
                passed.unwrap_or(&id)
            ),
            0o644,
        );
        if let Some(code) = check {
            let run = "target/tty-runs/20261020-010000-s9-check";
            s9.write(&format!("{run}/start.txt"), &format!("tree: {id}\n"), 0o644);
            s9.write(&format!("{run}/exit-code"), &format!("{code}\n"), 0o644);
        }
        id
    }

    /// Every record S10 needs, of the repository's build: its ID.
    fn ready_for_s10(&self) -> String {
        let id = self.build_id();
        self.build(&id, &id);
        // The S9 tree's s9-check below is the way back taken after this build.
        self.age(BUILD_FILE, "2026-10-21 00:00:00");
        self.stage_s10(&id);
        self.s10_gate(
            &id,
            "e2e passed 2026-10-22T01:00:00Z\next passed 2026-10-22T02:00:00Z\n\
             headless_color_budget passed 2026-10-22T03:00:00Z\n",
        );
        let held = self.run(&["--s10-packages"]);
        assert!(held.status.success(), "{held:?}");
        self.write(
            &format!("{RECORDS}/pacman-q-{id}.txt"),
            &stdout(&held),
            0o644,
        );
        self.s10_patterns();
        self.s9_tree(None, Some(0));
        let recorded = self.run(&["--s9-return", "record"]);
        assert!(recorded.status.success(), "{recorded:?}");
        self.write(
            WSI_CLIENT,
            &format!("#!/bin/sh\n# wsi_client {id}\n"),
            0o755,
        );
        id
    }
}

/// The dry run of each S10 session lists its runs in the order of m5b-plan 7.1–7.3: each runs
/// the subject on the session's directories and the staged tree, the check and the hygiene run
/// end by themselves after 30 s, every other run by the exit binding with a foot to type in and
/// the helper; s10-lost takes the injection flag and goes through the routing gate; s10-144
/// holds drm.debug at 0x4 and drives DP-2 in HDR at 144 Hz on a configuration that lets it
/// (hdr_max_refresh_hz = 160), s10-switch starts in SDR at 144 Hz, the other runs show DP-2 in
/// HDR at 60 Hz (the hygiene run in SDR); every configuration is one kokewm takes; kokewm's
/// parser takes every command line; every run records its artifacts (7.0).
#[test]
fn the_dry_run_of_each_s10_session_gives_each_row_its_run() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s10");
    let repo = ScriptRepo::new(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let at = |path: &str| format!("{}/{path}", root.display());
    for (scenario, rows) in [
        ("s10-1a", &S10_1A[..]),
        ("s10-1b", &S10_1B[..]),
        ("s10-1c", &S10_1C[..]),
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
        assert!(
            text.contains("== before s10-check: asks the user to confirm that the monitor's HDR"),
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
                &["--config-dir", &at(&session_dir("s10", "config"))],
                &["--state-dir", &at(&session_dir("s10", "state"))],
                &["--cache-dir", &at(&session_dir("s10", "cache"))],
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
                *run == "s10-lost",
                "{run}: {args:?}"
            );
            let own_end = matches!(run.as_str(), "s10-check" | "s10-hygiene");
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
            if run == "s10-check" {
                for asked in ["kokectl output DP-2 color", "kokectl output status"] {
                    assert!(runs.iter().any(|c| c.contains(asked)), "{asked}: {args:?}");
                }
            }
            let helper = format!(
                "sh {}",
                at(&format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/s10.sh"))
            );
            let played: Vec<&str> = runs
                .iter()
                .filter_map(|c| c.strip_prefix(&format!("{helper} ")))
                .collect();
            let expected_played: &[&str] = match run.as_str() {
                "s10-sdr" => &["play white-ref pause"],
                "s10-path" => &["play pq-steps pause"],
                "s10-switch" => &["play hdr10-motion"],
                "s10-lost" => &["play hdr10-motion", "yuv hdr10-motion"],
                "s10-144" | "s10-144-60" => &["play gray-ramps fs"],
                _ => &[],
            };
            assert_eq!(played, expected_played, "{run}: {args:?}");
        }

        for &(run, _) in rows {
            let shown = section(&text, run);
            let config = shown_file(
                shown,
                &format!("{}/config.toml", session_dir("s10", "config")),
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
            assert_eq!(
                config.lines().any(|l| l == "hdr_max_refresh_hz = 160"),
                run == "s10-144",
                "{run}: {config}"
            );
            assert!(
                shown.contains("artifacts.txt (the build")
                    && shown.contains("the test patterns' manifest's sha256"),
                "{run} records its artifacts: {shown}"
            );
            let outputs = shown_file(
                shown,
                &format!("{}/outputs.toml", session_dir("s10", "config")),
            );
            let (dp2, hdr) = match run {
                "s10-switch" | "s10-hygiene" => (144, false),
                "s10-144" => (144, true),
                _ => (60, true),
            };
            assert!(
                outputs.contains(&format!("mode = \"3840x2160@{dp2}\"")),
                "{run}: {outputs}"
            );
            assert_eq!(
                outputs.lines().any(|l| l == "hdr = true"),
                hdr,
                "{run}: {outputs}"
            );
            assert_eq!(
                shown.contains("holds drm.debug at 0x4 while it runs"),
                run == "s10-144",
                "{run}: {shown}"
            );
            assert_eq!(
                shown.contains("the routing gate"),
                run == "s10-lost",
                "{run}: {shown}"
            );
            let dir = artifacts.path(&format!("check-{scenario}-{run}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("config.toml"), &config).unwrap();
            fs::write(dir.join("outputs.toml"), &outputs).unwrap();
            let (code, said) = kokewm_check_config(&dir);
            assert_eq!(code, 0, "{run}: kokewm refuses the session's files: {said}");
            if !matches!(run, "s10-check" | "s10-hygiene") {
                let path = format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/s10.sh");
                let helper = shown_file(shown, &path);
                assert!(
                    helper.contains(&format!("media={}", at(MEDIA))),
                    "{run}: the patterns of the main checkout: {helper}"
                );
            }
        }
    }
}

/// The pre-checks of S10 (m5b-plan 7.0; m5b-s10 1.2): the staged tree is this build's, the
/// gate's record of this build has the whole e2e, the external apps' e2e and
/// headless_color_budget passed, the packages S10 holds back are as the gate's e2e found
/// them, S9 passed and the way back to its build was taken once on that build, the test
/// patterns are as their manifest says, and s10-wsi's client is this build's; another build's
/// records do not count.
#[test]
fn the_s10_pre_checks_bind_the_records_to_the_build_and_to_s9() {
    let artifacts = Artifacts::new("tty_run_s10_prechecks");
    let repo = ScriptRepo::new(&artifacts);
    let dry = |what: &str| {
        let text = stdout(&repo.run(&["--dry-run", "s10-wsi"]));
        artifacts.write(&format!("{what}.txt"), &text);
        text
    };
    let checked = |what: &str, check: &str| -> (String, String) {
        let text = dry(what);
        let (failed, said) = verdict(&prechecks(&text), check);
        (failed.to_owned(), said.to_owned())
    };
    let text = dry("none");
    let checks = prechecks(&text);
    for check in S10_CHECKS {
        assert_eq!(verdict(&checks, check).0, "FAIL", "{check}: {text}");
    }

    let id = repo.ready_for_s10();
    let text = dry("ready");
    let checks = prechecks(&text);
    for check in S10_CHECKS {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }
    let s10_scanout = stdout(&repo.run(&["--dry-run", "s10-mpv"]));
    assert!(
        !prechecks(&s10_scanout)
            .iter()
            .any(|l| l.contains("the WSI test client")),
        "only s10-wsi needs the client: {s10_scanout}"
    );

    repo.s10_gate(
        &id,
        "e2e passed 2026-10-22T01:00:00Z\nheadless_color_budget passed 2026-10-22T03:00:00Z\n",
    );
    let (failed, said) = checked("no-ext", S10_CHECKS[1]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("no ext"), "{said}");
    repo.s10_gate(
        &id,
        "e2e passed 2026-10-22T01:00:00Z\next passed 2026-10-22T02:00:00Z\n\
         headless_color_budget failed 2026-10-22T03:00:00Z\n",
    );
    let (failed, said) = checked("budget-failed", S10_CHECKS[1]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("headless_color_budget failed"), "{said}");
    repo.s10_gate(
        &id,
        "e2e passed 2026-10-22T01:00:00Z\next passed 2026-10-22T02:00:00Z\n\
         headless_color_budget passed 2026-10-22T03:00:00Z\n",
    );

    repo.write(
        &format!("{RECORDS}/pacman-q-{id}.txt"),
        "kernel 0.0.0-old\n",
        0o644,
    );
    let (failed, said) = checked("moved", S10_CHECKS[2]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("kernel 0.0.0-old"), "{said}");
    let held = stdout(&repo.run(&["--s10-packages"]));
    repo.write(&format!("{RECORDS}/pacman-q-{id}.txt"), &held, 0o644);

    repo.write(
        &format!("{MEDIA}/pq-steps-3840x2160.mkv"),
        "remade\n",
        0o644,
    );
    let (failed, said) = checked("pattern-changed", S10_CHECKS[5]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("pq-steps-3840x2160.mkv"), "{said}");
    repo.s10_patterns();

    repo.write(WSI_CLIENT, "#!/bin/sh\n# wsi_client another-build\n", 0o755);
    assert_eq!(checked("wsi-old", S10_CHECKS[6]).0, "FAIL");
    repo.write(WSI_CLIENT, &format!("#!/bin/sh\n# {id}\n"), 0o755);
    assert!(
        !prechecks(&dry("no-texels"))
            .iter()
            .any(|l| l.contains("texels")),
        "the client draws its pattern itself (J-3187)"
    );

    // S9 passed on another build than the one the way back was taken on.
    let summary = repo
        .root
        .join(S9_TREE)
        .join("target/tty-runs/s9-summary.txt");
    let kept = fs::read_to_string(&summary).unwrap();
    let other = "000000000000-000000000000-000000000000";
    fs::write(&summary, format!("{kept}S9: PASS on build {other}\n")).unwrap();
    let text = dry("s9-other-build");
    let checks = prechecks(&text);
    assert_eq!(verdict(&checks, S10_CHECKS[3]).0, "ok", "{text}");
    let (failed, said) = verdict(&checks, S10_CHECKS[4]);
    assert_eq!(failed, "FAIL", "{text}");
    assert!(said.contains(&format!("S9 passed on {other}")), "{said}");
    fs::write(&summary, "S9: not passed on build x: s9-hdr\n").unwrap();
    let text = dry("s9-not-passed");
    assert_eq!(
        verdict(&prechecks(&text), S10_CHECKS[3]).0,
        "FAIL",
        "{text}"
    );
    fs::write(&summary, kept).unwrap();
    for record in fs::read_dir(repo.root.join(RECORDS)).unwrap() {
        let record = record.unwrap().path();
        if record
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("s9-return-"))
        {
            fs::remove_file(record).unwrap();
        }
    }
    let (failed, said) = checked("no-return", S10_CHECKS[4]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("no record"), "{said}");
}

/// The way back to S9 (m5b-plan 7.0; m5b-s10 1.3 の 4): `--s9-return` finds the S9 tree in the
/// main checkout's target/session-s9 with its subject of its own build and S9 passed on that
/// build, and says how to take it once (its s9-check); `--s9-return record` keeps the newest
/// s9-check of that build that ended with 0 for S10's pre-checks, and refuses to without one.
/// Neither starts anything.
#[test]
fn the_way_back_to_s9_is_checked_and_its_run_recorded() {
    let artifacts = Artifacts::new("tty_run_s9_return");
    let repo = ScriptRepo::new(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let out = repo.run(&["--s9-return"]);
    let text = stdout(&out);
    artifacts.write("no-tree.txt", &text);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert_eq!(verdict(&prechecks(&text), "the S9 tree is there").0, "FAIL");

    let s9 = repo.s9_tree(None, None);
    let out = repo.run(&["--s9-return"]);
    let text = stdout(&out);
    artifacts.write("tree.txt", &text);
    assert_eq!(out.status.code(), Some(0), "{text}");
    let checks = prechecks(&text);
    for check in [
        "the S9 tree is there",
        "its subject is its own build",
        "S9 passed on that build",
    ] {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }
    assert!(
        text.contains(&format!(
            "cd {} && scripts/tty-run.sh s9-check",
            root.join(S9_TREE).display()
        )),
        "{text}"
    );
    let out = repo.run(&["--s9-return", "record"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "no s9-check yet: {}",
        stdout(&out)
    );
    assert!(!repo.root.join(RECORDS).exists(), "nothing recorded");

    repo.s9_tree(None, Some(1));
    let out = repo.run(&["--s9-return", "record"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "an s9-check that failed: {}",
        stdout(&out)
    );

    // An s9-check of that build from before this tree's build (one of S9's own runs) is not
    // the way back taken for S10: it does not count.
    let id = repo.build_id();
    repo.build(&id, &id);
    repo.age(BUILD_FILE, "2026-10-21 00:00:00");
    repo.s9_tree(None, Some(0));
    repo.age(
        &format!("{S9_TREE}/target/tty-runs/20261020-010000-s9-check/start.txt"),
        "2026-10-20 01:00:00",
    );
    let out = repo.run(&["--s9-return", "record"]);
    let text = stdout(&out);
    artifacts.write("record-before-the-build.txt", &text);
    assert_eq!(
        out.status.code(),
        Some(1),
        "an s9-check older than the build: {text}"
    );
    assert!(text.contains(&format!("after {BUILD_FILE}")), "{text}");
    assert!(!repo.root.join(RECORDS).exists(), "nothing recorded");

    let taken = format!("{S9_TREE}/target/tty-runs/20261022-010000-s9-check");
    repo.write(
        &format!("{taken}/start.txt"),
        &format!("tree: {s9}\n"),
        0o644,
    );
    repo.write(&format!("{taken}/exit-code"), "0\n", 0o644);
    let out = repo.run(&["--s9-return", "record"]);
    let text = stdout(&out);
    artifacts.write("record.txt", &text);
    assert_eq!(out.status.code(), Some(0), "{text}");
    let records: Vec<_> = fs::read_dir(repo.root.join(RECORDS))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let [record] = &records[..] else {
        panic!("one record: {records:?}");
    };
    let kept = fs::read_to_string(record).unwrap();
    assert!(kept.contains(&format!("s9 build: {s9}\n")), "{kept}");
    assert!(kept.contains("exit code: 0\n"), "{kept}");
    assert!(kept.contains("20261022-010000-s9-check\n"), "{kept}");

    // S9 passed on another build than the S9 tree's: no way back to it.
    repo.s9_tree(Some("000000000000-000000000000-000000000000"), Some(0));
    let out = repo.run(&["--s9-return"]);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert_eq!(
        verdict(&prechecks(&text), "S9 passed on that build").0,
        "FAIL"
    );
}

/// What an S10 run runs (m5b-plan 7.0; m5b-s10 1.4), recorded before it starts: S9's lines,
/// then the staged policy host's sha256, the held packages' (their copy beside it) and the
/// test patterns' manifest's.
#[test]
fn an_s10_run_records_the_artifacts_it_runs() {
    let artifacts = Artifacts::new("tty_run_s10_artifacts");
    let repo = ScriptRepo::new(&artifacts);
    repo.write("third_party/smithay/kokewm.patch", "the patch\n", 0o644);
    repo.write("target/tty-subject/session/kokectl", "not kokectl\n", 0o755);
    let id = repo.ready_for_s10();
    let config = artifacts.path("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), "[ime]\nenabled = false\n").unwrap();
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let text = sourced(
        &repo.script(),
        "tree_id=$(build_id) && write_artifacts \"$1\" \"$2\" s10 && cat \"$1/artifacts.txt\"",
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
            "smithay",
            "policy sha256",
            "packages sha256",
            "patterns sha256",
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
    assert_eq!(value("policy sha256").len(), 64, "{text}");
    assert_eq!(value("packages sha256"), sha256(&run.join("packages.txt")));
    assert!(
        fs::read_to_string(run.join("packages.txt"))
            .unwrap()
            .starts_with("kernel "),
        "the held packages' copy"
    );
    assert_eq!(
        value("patterns sha256"),
        sha256(&repo.root.join(format!("{MEDIA}/manifest-3840x2160.json")))
    );
}

/// The helper of S10's runs (m5b-s10 2): each step marked with its time; the patterns played
/// from the main checkout's media by gpu-next with the colorspace hint or by dmabuf-wayland
/// through VA-API, each mpv with its own log and kokeWM's surfaces asked 5 s in; a shot with the
/// capture sessions asked before and after it; the switch; the WSI client with its swapchain,
/// drawing its known pattern; the surfaces asked by the step; a loss only once the one before
/// is rebuilt and S10's spacing after it, a switch's loss during the toggle.
#[test]
fn the_s10_helper_marks_each_step_for_the_report() {
    let artifacts = Artifacts::new("tty_run_s10_helper");
    let dir = artifacts.path("run");
    let media = artifacts.path("media");
    fs::create_dir_all(dir.join("bin")).unwrap();
    fs::create_dir_all(&media).unwrap();
    fs::write(media.join("pq-steps-3840x2160.mkv"), "pq\n").unwrap();
    fs::write(media.join("sdr-nv12-motion-3840x2160.mkv"), "nv12\n").unwrap();
    let tree = artifacts.path("tree");
    executable(
        &tree.join(WSI_CLIENT),
        "#!/bin/sh\ncat >/dev/null\necho \"wsi_client $*\" >>\"$CALLS\"\n",
    );
    let script = sourced(
        &workspace().join(SCRIPT),
        "cd \"$3\" && media_dir=$2 s10_helper \"$1\"",
        &[
            dir.to_str().unwrap(),
            media.to_str().unwrap(),
            tree.to_str().unwrap(),
        ],
    );
    fs::write(dir.join("s10.sh"), &script).unwrap();
    fs::write(dir.join("kokewm.log"), "").unwrap();
    for tool in ["kokectl", "grim", "mpv", "vulkaninfo"] {
        executable(
            &dir.join(format!("bin/{tool}")),
            &format!(
                "#!/bin/sh\necho \"{tool} $*\" >>\"$(dirname \"$0\")/../calls\"\n\
                 [ \"{tool}\" != grim ] || echo png >\"$(eval echo \\${{$#}})\"\n"
            ),
        );
    }
    executable(
        &dir.join("bin/sleep"),
        "#!/bin/sh\necho \"sleep $*\" >>\"$(dirname \"$0\")/../calls\"\n",
    );
    let helper = |args: &[&str]| {
        let out = Command::new("sh")
            .arg(dir.join("s10.sh"))
            .args(args)
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    dir.join("bin").display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env("CALLS", dir.join("calls"))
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

    let (code, said) = helper(&["play", "white-ref"]);
    assert_eq!(code, Some(1), "no such pattern: {said}");
    assert!(said.contains("no pattern"), "{said}");
    for args in [
        &["mark", "v-a"][..],
        &["play", "pq-steps", "fs"],
        &["yuv", "sdr-nv12-motion"],
        &["shot", "plain"],
        &["hdr", "on"],
        &["wsi", "hdr10"],
        &["surfaces"],
    ] {
        let (code, said) = helper(args);
        assert_eq!(code, Some(0), "{args:?}: {said}");
    }
    let got = marks();
    let without_values: Vec<&str> = got
        .iter()
        .map(|m| m.split(" sha256=").next().unwrap())
        .collect();
    assert_eq!(
        without_values,
        [
            "v-a",
            "play pq-steps start",
            "play pq-steps end",
            "yuv sdr-nv12-motion start",
            "yuv sdr-nv12-motion end",
            "shot plain start",
            "shot plain end ok",
            "hdr on start",
            "hdr on end exit=0",
            "wsi hdr10 start",
            "wsi hdr10 end exit=0",
            "surfaces",
        ],
        "{got:?}"
    );
    let called = calls();
    let pq = media.join("pq-steps-3840x2160.mkv");
    let nv12 = media.join("sdr-nv12-motion-3840x2160.mkv");
    for call in [
        format!(
            "mpv --no-config --vo=gpu-next --target-colorspace-hint=yes --loop-file=inf \
             --keep-open=yes --fs --log-file={}/mpv-pq-steps.log {}",
            dir.display(),
            pq.display()
        ),
        format!(
            "mpv --no-config --vo=dmabuf-wayland --hwdec=vaapi --loop-file=inf \
             --log-file={}/yuv-sdr-nv12-motion.log {}",
            dir.display(),
            nv12.display()
        ),
        format!("grim -o DP-2 {}/shot-plain.png", dir.display()),
        "kokectl output DP-2 hdr on".to_owned(),
        "vulkaninfo --summary".to_owned(),
        "wsi_client --format A2B10G10R10_UNORM_PACK32 --color-space HDR10_ST2084_EXT \
         --extent 1920x1080 --pattern hdr10 --frames 1800"
            .to_owned(),
        "sleep 30".to_owned(),
    ] {
        assert!(called.contains(&call), "{call} in {called}");
    }
    assert_eq!(
        called.matches("kokectl debug capture").count(),
        2,
        "the capture sessions before and after the shot: {called}"
    );
    assert_eq!(
        called.matches("kokectl debug surfaces").count(),
        3,
        "the surfaces asked 5 s into each pattern and by the step: {called}"
    );
    assert!(called.contains("sleep 5"), "{called}");
    let (code, _) = helper(&["hdr", "sideways"]);
    assert_eq!(code, Some(2));

    // A loss waits for the rebuild of the one before, then for S10's spacing after it.
    fs::remove_file(dir.join("marks.log")).unwrap();
    fs::remove_file(dir.join("calls")).unwrap();
    let (code, said) = helper(&["lost"]);
    assert_eq!(code, Some(1), "kokewm never logged the rebuild: {said}");
    assert_eq!(marks(), ["lost 1 start", "lost 1 not rebuilt"]);
    fs::write(
        dir.join("kokewm.log"),
        "2026-10-22T01:00:00.000000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 \
         epoch=1 timeline_from=1 outcome=idle devices=1\n",
    )
    .unwrap();
    let now = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%S.%6NZ"])
        .output()
        .unwrap();
    let now = String::from_utf8_lossy(&now.stdout).trim().to_owned();
    fs::write(dir.join("marks.log"), format!("{now} lost 1 end\n")).unwrap();
    // A switch's loss waits for kokewm's line of the switch's start (CP-M5b-5 L4-2): none, no
    // loss; then the loss after it.
    fs::remove_file(dir.join("calls")).unwrap();
    let (code, said) = helper(&["lost", "switch"]);
    assert_eq!(code, Some(1), "the switch never started: {said}");
    assert!(said.contains("loss 2 in "), "the spacing: {said}");
    assert!(said.contains("the HDR switch did not start"), "{said}");
    assert!(
        calls().contains("kokectl output DP-2 hdr toggle")
            && !calls().contains("kokectl debug gpu-lost"),
        "no loss without the switch: {}",
        calls()
    );
    assert_eq!(marks(), ["lost 1 end", "lost 2 failed"]);
    fs::remove_file(dir.join("calls")).unwrap();
    executable(
        &dir.join("bin/kokectl"),
        "#!/bin/sh\necho \"kokectl $*\" >>\"$(dirname \"$0\")/../calls\"\n\
         [ \"$*\" != 'output DP-2 hdr toggle' ] || echo '2026-10-22T01:00:01.000000Z  INFO \
         kokewm_core::app::tty::hdr: color switch n=1 from=\"hdr\" to=\"sdr\"' \
         >>\"$(dirname \"$0\")/../kokewm.log\"\n",
    );
    let (code, said) = helper(&["lost", "switch"]);
    assert_eq!(code, Some(1), "the second is not rebuilt: {said}");
    let called = calls();
    let toggle = called.find("kokectl output DP-2 hdr toggle");
    let lost = called.find("kokectl debug gpu-lost");
    assert!(
        toggle.is_some() && lost.is_some() && toggle < lost,
        "the loss after the switch started: {called}"
    );
    assert_eq!(
        marks(),
        [
            "lost 1 end",
            "lost 2 failed",
            "lost 2 start switch",
            "lost 2 not rebuilt"
        ]
    );
}

/// S10-2 (m5b-plan 7.4; J-3190) runs in S8-2's form: with Wayfire logged out, on the login's
/// own session bus and runtime directory, on a copy of the user's configuration the dry run
/// does not read with DP-2 in HDR at 60 Hz over it, the portals stopped before and after, each
/// run ended by the exit binding with a foot for the helper and stopped by its PID; it needs
/// S10's pre-checks and S10-1 to have run on the same build, and never runs in one invocation
/// with S10-1's runs, which keep Wayfire on its VT.
#[test]
fn s10_2_runs_the_real_session_with_wayfire_logged_out() {
    let artifacts = Artifacts::new("tty_run_s10_2");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--dry-run", "s10-2"]);
    let text = stdout(&out);
    artifacts.write("s10-2.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    assert_eq!(
        headings(&text),
        S10_2.iter().map(|(run, _)| *run).collect::<Vec<_>>(),
        "{text}"
    );
    let root = repo.root.canonicalize().unwrap();
    for said in [
        "  (run) Wayfire is logged out: no Wayland session of yours is live".to_owned(),
        "systemctl --user stop 'xdg-desktop-portal*'".to_owned(),
        "copies ~/.config/kokewm".to_owned(),
        "outputs.toml (over the copy's, before each run):".to_owned(),
        "back to SDR at once with kokectl output DP-2 hdr off".to_owned(),
        format!(
            "kill -TERM $(cat {}/target/tty-runs/YYYYmmdd-HHMMSS-s10-game/kokewm.pid)",
            root.display()
        ),
    ] {
        assert!(text.contains(&said), "{said} in {text}");
    }
    assert!(
        !text.contains("with rt/"),
        "no runtime directory of its own: {text}"
    );
    assert!(!text.contains("pkill"), "nothing by name: {text}");
    let checks = prechecks(&text);
    for check in S10_CHECKS.iter().take(6) {
        assert_eq!(verdict(&checks, check).0, "FAIL", "{check}: {text}");
    }
    assert_eq!(
        verdict(&checks, "S10-1 ran on this build").0,
        "FAIL",
        "{text}"
    );
    let (_, programs) = verdict(&checks, "the programs of the runs are installed");
    assert!(
        programs.split([' ', '(', ')']).any(|p| p == "foot"),
        "the runs' foot: {programs}"
    );
    let commands = commands(&text);
    assert_eq!(commands.len(), S10_2.len(), "{text}");
    for ((run, argv), (expected, limit)) in commands.iter().zip(S10_2) {
        assert_eq!(run, expected);
        let args = kokewm_args(argv).expect("the subject");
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
                    &format!("{}/{}", root.display(), session_dir("s10-2", "config"))
                ]
            ),
            "{run}: {args:?}"
        );
        assert!(
            holds(
                args,
                &["--data-dir", &format!("{}/{STAGE_DATA}", root.display())]
            ),
            "{run}: the staged tree: {args:?}"
        );
        let env = &argv[..argv.len() - args.len()];
        assert!(
            !env.iter()
                .any(|a| a.starts_with("XDG_RUNTIME_DIR=") || a.contains("/rt/bus")),
            "{run}: the login's runtime directory and bus: {env:?}"
        );
        assert!(
            env.iter().any(|a| a == &format!("{limit}s")),
            "{run}: TERM after {limit} s: {env:?}"
        );
        assert!(
            !args.iter().any(|a| a == "--exit-after"),
            "{run} ends by the exit binding: {args:?}"
        );
    }
    let game = section(&text, "s10-game");
    assert!(
        game.contains("PROTON_ENABLE_WAYLAND=1") && game.contains("sh s10.sh surfaces"),
        "{game}"
    );

    // S10-1 on this build: its check's record.
    let id = repo.build_id();
    repo.write(
        "target/tty-runs/20261022-010000-s10-check/start.txt",
        &format!("start: x\ntree: {id}\n"),
        0o644,
    );
    let text = stdout(&repo.run(&["--dry-run", "s10-game"]));
    assert_eq!(
        verdict(&prechecks(&text), "S10-1 ran on this build").0,
        "ok",
        "{text}"
    );

    let mixed = repo.run(&["--dry-run", "s10-check", "s10-game"]);
    assert_eq!(mixed.status.code(), Some(2), "{mixed:?}");
    assert!(
        String::from_utf8_lossy(&mixed.stderr).contains("logged out"),
        "{mixed:?}"
    );
}

/// The list names S10's sessions with their runs; s10-lost's injected losses are allowed in its
/// log, and only there.
#[test]
fn the_list_names_the_s10_sessions_and_s10_lost_allows_its_losses() {
    let artifacts = Artifacts::new("tty_run_s10_list");
    let repo = ScriptRepo::new(&artifacts);
    let text = stdout(&repo.run(&["--list"]));
    for line in [
        "s10-1a: s10-check s10-sdr s10-mpv s10-path s10-wsi s10-hygiene",
        "s10-1b: s10-check s10-yuv s10-capture s10-switch s10-lost s10-hygiene",
        "s10-1c: s10-check s10-144 s10-144-60 s10-hygiene",
        "s10-2: s10-game s10-portal s10-chromium s10-daily",
    ] {
        assert!(text.lines().any(|l| l == line), "{line} in {text}");
    }
    let lost = "2026-10-22T01:00:00.000000Z  WARN kokewm_core::app::recovery: gpu lost \
                epoch=1 reason=injected\n";
    assert!(outside_the_allowlist(&artifacts, "lost.log", lost, "s10-lost").is_empty());
    assert_eq!(
        outside_the_allowlist(&artifacts, "mpv.log", lost, "s10-mpv").len(),
        1
    );
}
