// SPDX-License-Identifier: GPL-3.0-or-later
//! S11, M6's sessions on the TTY (m6-plan 7.0–7.2; docs/design/m6-s11.md): `scripts/tty-run.sh`'s
//! s11-1a, s11-1b and s11-2 without a VT, a seat or a device. Their dry runs, the pre-checks that
//! bind them to the build the gate passed on and to S10 (the way back to S10's build taken once,
//! S10 passed), S11's test client of this build, the waybar copy of the user's config (here a
//! fixture: the tests never read the user's), the artifacts each run records, the way back to
//! S10 itself (`--s10-return`), and the helper the user runs in them. Nothing here starts
//! kokewm, waybar or the test client: the helper is only shown and asked for its usage.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;

use koke_ipc::{LineCodec, Value};

use super::sessions::{clients, kokewm_check_config, section, session_dir, shown_file};
use super::{
    BUILD_FILE, ScriptRepo, commands, holds, kokewm_args, prechecks, script_value, sourced, stdout,
};
use crate::artifacts::Artifacts;

/// S11-1a's runs in the order of m6-s11 1.1, each with the seconds after which the outer
/// `timeout` sends TERM (the check and the hygiene run end by themselves after 30 s).
const S11_1A: [(&str, u32); 10] = [
    ("s11-check", 60),
    ("s11-taskbar", 1200),
    ("s11-ime", 900),
    ("s11-launcher", 600),
    ("s11-workspaces", 1200),
    ("s11-outputs", 1500),
    ("s11-power", 900),
    ("s11-events", 900),
    ("s11-panel", 600),
    ("s11-hygiene", 60),
];
/// S11-1b's (m6-s11 1.1; the decoration cursor was built, so its row is required: J-4833).
const S11_1B: [(&str, u32); 7] = [
    ("s11-check", 60),
    ("s11-decor", 1500),
    ("s11-glass", 1800),
    ("s11-policy", 1200),
    ("s11-edges", 1800),
    ("s11-cursor", 900),
    ("s11-hygiene", 60),
];
/// S11-2's runs (7.2): the real session, each ended by the exit binding.
const S11_2: [&str; 3] = ["s11-screenshot", "s11-indicator", "s11-daily"];

/// The staged tree's directories (scripts/stage.sh), from the repository.
const STAGE_DATA: &str = "target/stage/usr/share/kokewm";
const STAGE_LIB: &str = "target/stage/usr/lib/kokewm";
/// S11's records (the gate's, the way back to S10), in the main checkout.
const RECORDS: &str = "target/m6/s11";
/// The S10 tree in the main checkout, and S11's test client beside the subject.
const S10_TREE: &str = "target/session-s10";
const SHELL_CLIENT: &str = "target/tty-subject/session/examples/shell_client";
/// The pre-checks S11 adds to a session run's, by the start of their text.
const S11_CHECKS: [&str; 7] = [
    "the staged tree is this build's",
    "the gate passed on this build",
    "the packages S11 holds back are as the gate found them",
    "S10 passed",
    "the way back to S10's build was taken once",
    "S11's test client",
    "the waybar copy can be made of your waybar config",
];

/// A waybar config as the user's is (m6-s11 4): comments, trailing commas, an empty
/// `modules-center`, `wlr/taskbar` without `all-outputs`, and a string that holds `//`.
const WAYBAR_CONFIG: &str = r#"// the user's bar
{
    "layer": "top", /* on top */
    "modules-left": ["custom/os_button", "wlr/taskbar"],
    "modules-center": [],
    "modules-right": ["cpu", "clock",],
    "custom/os_button": {"format": "", "on-click": "wofi --show drun", "tooltip": false},
    "wlr/taskbar": {"format": "{icon} {title:.17}", "on-click": "minimize-raise", "on-click-middle": "close"},
    "clock": {"format": "{:%H:%M}", "tooltip-format": "https://example.invalid//x"},
}
"#;
const WAYBAR_STYLE: &str = "#workspaces button.active { color: #fff; }\n";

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

/// The JSON value of `text` (raw newlines only between its tokens).
fn json(text: &str) -> Value {
    let mut codec = LineCodec::default();
    codec.push(text.replace('\n', " ").as_bytes());
    codec.push(b"\n");
    codec
        .next_value::<Value>()
        .unwrap_or_else(|e| panic!("{text}: {e}"))
        .expect("a value")
}

fn sha256(path: &Path) -> String {
    let out = Command::new("sha256sum").arg(path).output().unwrap();
    String::from_utf8_lossy(&out.stdout)[..64].to_owned()
}

/// The fixture's XDG directories: a waybar config and style in `config/waybar`, and
/// fcitx5's directories, so that no test reads the user's.
fn xdg(artifacts: &Artifacts) -> (OsString, OsString) {
    let config = artifacts.path("xdg-config");
    let data = artifacts.path("xdg-data");
    fs::create_dir_all(config.join("waybar")).unwrap();
    fs::create_dir_all(config.join("fcitx5")).unwrap();
    fs::create_dir_all(data.join("fcitx5")).unwrap();
    fs::write(config.join("waybar/config"), WAYBAR_CONFIG).unwrap();
    fs::write(config.join("waybar/style.css"), WAYBAR_STYLE).unwrap();
    (config.into_os_string(), data.into_os_string())
}

impl ScriptRepo {
    /// The script with `args` on the fixture's XDG directories.
    fn run_s11(&self, args: &[&str], xdg: &(OsString, OsString)) -> std::process::Output {
        self.run_with(
            args,
            &[
                ("XDG_CONFIG_HOME", xdg.0.as_os_str()),
                ("XDG_DATA_HOME", xdg.1.as_os_str()),
            ],
        )
    }

    /// Sets the modification time of `path` in the repository to `when` (touch -d).
    fn age_s11(&self, path: &str, when: &str) {
        let status = Command::new("touch")
            .arg("-d")
            .arg(when)
            .arg(self.root.join(path))
            .status()
            .unwrap();
        assert!(status.success(), "touch -d {when} {path}");
    }

    /// The S10 tree (a checkout of its own in the main checkout's target/session-s10) with its
    /// subject built, its summary saying S10 passed on `passed` (its own build if `None`), and
    /// an s10-check of its build that ended with `check` (none if `None`). Its build ID.
    fn s10_tree(&self, passed: Option<&str>, check: Option<u8>) -> String {
        let root = self.root.join(S10_TREE);
        let s10 = if root.join(".git").exists() {
            ScriptRepo { root }
        } else {
            ScriptRepo::at(root)
        };
        let id = s10.build_id();
        s10.build(&id, &id);
        s10.write(
            "target/tty-runs/s10-summary.txt",
            &format!(
                "S10 rows on build {id} (m5b-plan 7.6):\n  s10-check      PASS\nS10: PASS on build {}\n",
                passed.unwrap_or(&id)
            ),
            0o644,
        );
        if let Some(code) = check {
            let run = "target/tty-runs/20261029-010000-s10-check";
            s10.write(&format!("{run}/start.txt"), &format!("tree: {id}\n"), 0o644);
            s10.write(&format!("{run}/exit-code"), &format!("{code}\n"), 0o644);
        }
        id
    }

    /// The gate's record of S11 for the build `id` (m6-s11 1.2 の 4).
    fn s11_gate(&self, id: &str, stages: &str) {
        self.write(&format!("{RECORDS}/gate-{id}.txt"), stages, 0o644);
    }

    /// Every record S11 needs, of the repository's build: its ID.
    fn ready_for_s11(&self, xdg: &(OsString, OsString)) -> String {
        let id = self.build_id();
        self.build(&id, &id);
        self.age_s11(BUILD_FILE, "2026-10-28 00:00:00");
        self.write(
            &format!("{STAGE_LIB}/policy/BUILD"),
            &format!("{id}\n"),
            0o644,
        );
        self.write(
            &format!("{STAGE_DATA}/skel/skel.toml"),
            "sdk_api = 3\n",
            0o644,
        );
        self.s11_gate(
            &id,
            "e2e passed 2026-10-30T01:00:00Z\nsoak passed 2026-10-30T03:00:00Z\n\
             real_clients passed 2026-10-30T03:10:00Z\npre_s11 passed 2026-10-30T03:20:00Z\n",
        );
        let held = self.run_s11(&["--s11-packages"], xdg);
        assert!(held.status.success(), "{held:?}");
        self.write(
            &format!("{RECORDS}/pacman-q-{id}.txt"),
            &stdout(&held),
            0o644,
        );
        self.s10_tree(None, Some(0));
        let recorded = self.run_s11(&["--s10-return", "record"], xdg);
        assert!(recorded.status.success(), "{}", stdout(&recorded));
        self.write(
            SHELL_CLIENT,
            &format!("#!/bin/sh\n# shell_client {id}\n"),
            0o755,
        );
        id
    }
}

/// The dry run of each S11-1 session lists its runs in the order of m6-s11 1.1: each runs the
/// subject on the session's directories and the staged tree with the test client's watches
/// from its start (`s11.sh watch`), the check and the hygiene run end by themselves after 30 s,
/// every other run by the exit binding with a foot to type in; s11-edges takes the injection
/// flag and goes through the routing gate; s11-outputs, s11-glass and s11-cursor show DP-2 in
/// HDR at 60 Hz, the others DP-2 at 144 Hz in SDR; s11-ime alone has the input method and
/// s11-power alone the built-in DPMS; every configuration is one kokewm takes; kokewm's parser
/// takes every command line; every run records its artifacts with the waybar copy (7.0); the
/// test windows are titled with the test's mark; the dry run writes nothing.
#[test]
fn the_dry_run_of_each_s11_session_gives_each_row_its_run() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s11");
    let repo = ScriptRepo::new(&artifacts);
    let xdg = xdg(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let at = |path: &str| format!("{}/{path}", root.display());
    for (scenario, rows) in [("s11-1a", &S11_1A[..]), ("s11-1b", &S11_1B[..])] {
        let out = repo.run_s11(&["--dry-run", scenario], &xdg);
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
                &["--config-dir", &at(&session_dir("s11", "config"))],
                &["--state-dir", &at(&session_dir("s11", "state"))],
                &["--cache-dir", &at(&session_dir("s11", "cache"))],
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
            assert!(
                argv.iter()
                    .any(|a| a.starts_with("KOKEWM_LOG=") && a.contains("app::shell=debug")),
                "{run}: the shell's binds logged: {argv:?}"
            );
            assert_eq!(
                args.iter().any(|a| a == "--debug-allow-gpu-lost"),
                *run == "s11-edges",
                "{run}: {args:?}"
            );
            let own_end = matches!(run.as_str(), "s11-check" | "s11-hygiene");
            assert_eq!(
                holds(args, &["--exit-after", "30s"]),
                own_end,
                "{run}: {args:?}"
            );
            let runs = clients(args);
            let helper = format!(
                "sh {}",
                at(&format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/s11.sh"))
            );
            assert_eq!(
                runs.iter()
                    .filter(|c| **c == format!("{helper} watch"))
                    .count(),
                1,
                "{run}: the watches from kokeWM's start: {args:?}"
            );
            if own_end {
                assert!(
                    runs.iter().any(|c| c.contains("kokectl debug census")),
                    "{run}: the census: {args:?}"
                );
            } else {
                assert!(
                    runs.iter()
                        .any(|c| c.starts_with("foot --config=/dev/null --working-directory ")),
                    "{run}: a foot to type in: {args:?}"
                );
            }
            if run == "s11-check" {
                for asked in [
                    "kokectl version",
                    "kokectl debug ui",
                    "kokectl output status",
                ] {
                    assert!(runs.iter().any(|c| c.contains(asked)), "{asked}: {args:?}");
                }
            }
            for title in runs.iter().filter_map(|c| c.split_once("--title ")) {
                if !title.1.starts_with("marks ") && !title.1.starts_with("notes ") {
                    assert!(
                        title.1.contains("S11-TITLE-"),
                        "{run}: a test window's title holds the mark: {title:?}"
                    );
                }
            }
            let waybar = runs.contains(&format!("{helper} waybar").as_str());
            assert_eq!(
                waybar,
                matches!(
                    run.as_str(),
                    "s11-taskbar" | "s11-launcher" | "s11-workspaces" | "s11-policy" | "s11-edges"
                ),
                "{run}: {args:?}"
            );
        }

        for &(run, _) in rows {
            let shown = section(&text, run);
            let config = shown_file(
                shown,
                &format!("{}/config.toml", session_dir("s11", "config")),
            );
            let dpms = if run == "s11-power" { 60 } else { 0 };
            for line in [
                "layout = \"jp\"".to_owned(),
                "\"Mod+Shift+E\" = \"exit\"".to_owned(),
                format!("dpms_timeout = {dpms}"),
                format!("enabled = {}", run == "s11-ime"),
            ] {
                assert!(
                    config.lines().any(|l| l == line),
                    "{run}: {line} in {config}"
                );
            }
            assert!(
                shown.contains("the waybar copy's config and style sha256")
                    && shown.contains("ext/workspaces in modules-center"),
                "{run} records its artifacts and the waybar copy: {shown}"
            );
            let outputs = shown_file(
                shown,
                &format!("{}/outputs.toml", session_dir("s11", "config")),
            );
            let (dp2, hdr) = match run {
                "s11-outputs" | "s11-glass" | "s11-cursor" => (60, true),
                _ => (144, false),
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
                shown.contains("the routing gate"),
                run == "s11-edges",
                "{run}: {shown}"
            );
            if run == "s11-edges" {
                // The census before the edges and the last, for tty_report to compare (the
                // audit before S11).
                let census = shown.find("sh s11.sh census");
                assert!(
                    census.is_some_and(|c| shown.find("sh s11.sh lock").is_some_and(|l| c < l))
                        && shown.matches("sh s11.sh census").count() == 2,
                    "{run}: a census first and last: {shown}"
                );
            }
            assert_eq!(
                shown.contains("desktop's fingerprint compared"),
                run == "s11-hygiene",
                "{run}: {shown}"
            );
            let dir = artifacts.path(&format!("check-{scenario}-{run}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("config.toml"), &config).unwrap();
            fs::write(dir.join("outputs.toml"), &outputs).unwrap();
            let (code, said) = kokewm_check_config(&dir);
            assert_eq!(code, 0, "{run}: kokewm refuses the session's files: {said}");
            let helper = shown_file(
                shown,
                &format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/s11.sh"),
            );
            assert!(
                helper.contains(&format!("client={}", at(SHELL_CLIENT))),
                "{run}: the subject's test client: {helper}"
            );
        }
    }
    // S11-2 runs with Wayfire logged out, alone, as S10-2's.
    let out = repo.run_s11(&["--dry-run", "s11-2"], &xdg);
    let text = stdout(&out);
    artifacts.write("s11-2.txt", &text);
    assert_eq!(headings(&text), S11_2, "{text}");
    assert!(
        text.contains("(run) Wayfire is logged out"),
        "S11-2's pre-checks: {text}"
    );
    // The screenshot run names the helper's portal steps as the helper takes them and as the
    // runbook's s11-2.md does (`portal shot|pick NAME`), each call under a name of its own.
    let screenshot = text
        .lines()
        .find(|l| l.starts_with("== s11-screenshot: "))
        .expect("s11-screenshot's heading");
    let steps: Vec<(&str, &str)> = screenshot
        .split("sh s11.sh portal ")
        .skip(1)
        .map(|rest| {
            let mut words = rest.split([' ', ',', '(', ')', ';']);
            (words.next().unwrap_or(""), words.next().unwrap_or(""))
        })
        .collect();
    assert!(steps.len() >= 6, "{screenshot}");
    let mut names: Vec<&str> = steps.iter().map(|(_, name)| *name).collect();
    for (call, name) in &steps {
        assert!(
            matches!(*call, "shot" | "pick") && !name.is_empty(),
            "sh s11.sh portal {call} {name}: {screenshot}"
        );
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), steps.len(), "a name each: {screenshot}");
    for name in ["lock", "cancel", "pick", "hdr"] {
        assert!(names.contains(&name), "{name}: {screenshot}");
    }
    // The pick on DP-2 in HDR (m6-plan 7.2): the session keeps the user's outputs.toml (no
    // run writes one over it), and the helper turns DP-2's HDR on for that pick alone and off
    // after it, unsaved; the run names no HDR it does not make.
    let pick_hdr = screenshot
        .find("sh s11.sh portal pick hdr")
        .expect(screenshot);
    let on = screenshot.find("sh s11.sh hdr on").expect(screenshot);
    let off = screenshot.find("sh s11.sh hdr off").expect(screenshot);
    assert!(on < pick_hdr && pick_hdr < off, "{screenshot}");
    for run in S11_2 {
        assert!(
            !section(&text, run).contains("outputs.toml (over the copy's"),
            "{run}: {text}"
        );
    }
    let helper = shown_file(
        section(&text, "s11-screenshot"),
        "target/tty-runs/YYYYmmdd-HHMMSS-s11-screenshot/s11.sh",
    );
    assert!(
        helper.contains("kokectl output DP-2 hdr \"$2\"") && !helper.contains("hdr on --save"),
        "{helper}"
    );
    let out = repo.run_s11(&["--dry-run", "s11-check", "s11-daily"], &xdg);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
}

/// The pre-checks of S11 (m6-plan 7.0; m6-s11 1.2): the staged tree is this build's, the gate's
/// record of this build has the whole e2e, the soak, the real shell clients and pre_s11 passed,
/// the packages S11 holds back are as the gate's e2e found them, S10 passed and the way back to
/// its build was taken once on that build, the test client is this build's, and the user's
/// waybar config is one the copy can be made of; another build's records do not count.
#[test]
fn the_s11_pre_checks_bind_the_records_to_the_build_and_to_s10() {
    let artifacts = Artifacts::new("tty_run_s11_prechecks");
    let repo = ScriptRepo::new(&artifacts);
    let xdg = xdg(&artifacts);
    let dry = |what: &str| {
        let text = stdout(&repo.run_s11(&["--dry-run", "s11-taskbar"], &xdg));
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
    for check in &S11_CHECKS[..6] {
        assert_eq!(verdict(&checks, check).0, "FAIL", "{check}: {text}");
    }

    let id = repo.ready_for_s11(&xdg);
    let text = dry("ready");
    let checks = prechecks(&text);
    for check in S11_CHECKS {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }

    repo.s11_gate(
        &id,
        "e2e passed 2026-10-30T01:00:00Z\nreal_clients passed 2026-10-30T03:10:00Z\n\
         pre_s11 passed 2026-10-30T03:20:00Z\n",
    );
    let (failed, said) = checked("no-soak", S11_CHECKS[1]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("no soak"), "{said}");
    repo.s11_gate(
        &id,
        "e2e passed 2026-10-30T01:00:00Z\nsoak failed 2026-10-30T03:00:00Z\n\
         real_clients passed 2026-10-30T03:10:00Z\npre_s11 passed 2026-10-30T03:20:00Z\n",
    );
    let (failed, said) = checked("soak-failed", S11_CHECKS[1]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("soak failed"), "{said}");
    repo.s11_gate(
        &id,
        "e2e passed 2026-10-30T01:00:00Z\nsoak passed 2026-10-30T03:00:00Z\n\
         real_clients passed 2026-10-30T03:10:00Z\npre_s11 passed 2026-10-30T03:20:00Z\n",
    );

    repo.write(
        &format!("{RECORDS}/pacman-q-{id}.txt"),
        "kernel 0.0.0-old\n",
        0o644,
    );
    let (failed, said) = checked("moved", S11_CHECKS[2]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("kernel 0.0.0-old"), "{said}");
    let held = stdout(&repo.run_s11(&["--s11-packages"], &xdg));
    repo.write(&format!("{RECORDS}/pacman-q-{id}.txt"), &held, 0o644);

    repo.write(
        SHELL_CLIENT,
        "#!/bin/sh\n# shell_client another-build\n",
        0o755,
    );
    assert_eq!(checked("client-old", S11_CHECKS[5]).0, "FAIL");
    repo.write(SHELL_CLIENT, &format!("#!/bin/sh\n# {id}\n"), 0o755);

    let config = Path::new(&xdg.0).join("waybar/config");
    fs::write(&config, "{ not json").unwrap();
    assert_eq!(checked("waybar-broken", S11_CHECKS[6]).0, "FAIL");
    fs::remove_file(&config).unwrap();
    assert_eq!(checked("waybar-none", S11_CHECKS[6]).0, "FAIL");
    fs::write(&config, WAYBAR_CONFIG).unwrap();

    // S10 passed on another build than the one the way back was taken on.
    let summary = repo
        .root
        .join(S10_TREE)
        .join("target/tty-runs/s10-summary.txt");
    let kept = fs::read_to_string(&summary).unwrap();
    let other = "000000000000-000000000000-000000000000";
    fs::write(&summary, format!("{kept}S10: PASS on build {other}\n")).unwrap();
    let text = dry("s10-other-build");
    let checks = prechecks(&text);
    assert_eq!(verdict(&checks, S11_CHECKS[3]).0, "ok", "{text}");
    let (failed, said) = verdict(&checks, S11_CHECKS[4]);
    assert_eq!(failed, "FAIL", "{text}");
    assert!(said.contains(&format!("S10 passed on {other}")), "{said}");
    fs::write(&summary, "S10: not passed on build x: s10-144\n").unwrap();
    assert_eq!(
        verdict(&prechecks(&dry("s10-not-passed")), S11_CHECKS[3]).0,
        "FAIL"
    );
    fs::write(&summary, kept).unwrap();

    // S11-2 needs S11-1 run on this build.
    let s11_2 = stdout(&repo.run_s11(&["--dry-run", "s11-2"], &xdg));
    assert_eq!(
        verdict(&prechecks(&s11_2), "S11-1 ran on this build").0,
        "FAIL",
        "{s11_2}"
    );
    repo.write(
        "target/tty-runs/20261030-010000-s11-check/start.txt",
        &format!("tree: {id}\n"),
        0o644,
    );
    let s11_2 = stdout(&repo.run_s11(&["--dry-run", "s11-2"], &xdg));
    assert_eq!(
        verdict(&prechecks(&s11_2), "S11-1 ran on this build").0,
        "ok",
        "{s11_2}"
    );
}

/// The way back to S10 (m6-s11 1.2 の 1, 1.3 の 6): `--s10-return` finds the S10 tree in the
/// main checkout's target/session-s10 with its subject of its own build and S10 passed on that
/// build; `--s10-return record` keeps the newest s10-check of that build that ended with 0 after
/// this tree's build, and refuses to without one. Neither starts anything.
#[test]
fn the_way_back_to_s10_is_checked_and_its_run_recorded() {
    let artifacts = Artifacts::new("tty_run_s10_return");
    let repo = ScriptRepo::new(&artifacts);
    let xdg = xdg(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let out = repo.run_s11(&["--s10-return"], &xdg);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));

    let s10 = repo.s10_tree(None, None);
    let out = repo.run_s11(&["--s10-return"], &xdg);
    let text = stdout(&out);
    artifacts.write("tree.txt", &text);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(
        text.contains(&format!(
            "cd {} && scripts/tty-run.sh s10-check",
            root.join(S10_TREE).display()
        )),
        "{text}"
    );
    let out = repo.run_s11(&["--s10-return", "record"], &xdg);
    assert_eq!(out.status.code(), Some(1), "no s10-check yet");
    assert!(!repo.root.join(RECORDS).exists(), "nothing recorded");

    let id = repo.build_id();
    repo.build(&id, &id);
    repo.age_s11(BUILD_FILE, "2026-10-28 00:00:00");
    repo.s10_tree(None, Some(1));
    let out = repo.run_s11(&["--s10-return", "record"], &xdg);
    assert_eq!(out.status.code(), Some(1), "an s10-check that failed");
    repo.s10_tree(None, Some(0));
    let out = repo.run_s11(&["--s10-return", "record"], &xdg);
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
    assert!(kept.contains(&format!("s10 build: {s10}\n")), "{kept}");
    assert!(kept.contains("exit code: 0\n"), "{kept}");
}

/// The waybar copy (m6-plan 12 の 12; m6-s11 4; J-3381): the user's config read as waybar
/// reads it (comments and trailing commas), `ext/workspaces` added to `modules-center` with its
/// section (`sort-by-coordinates`, not by name, one output each), everything else the same
/// value; the style copied as it is; source.sha256 records what the copy was made of, which
/// the session refuses once it has changed; the user's files are never written.
#[test]
fn the_waybar_copy_adds_ext_workspaces_and_keeps_the_rest() {
    let artifacts = Artifacts::new("tty_run_s11_waybar");
    let repo = ScriptRepo::new(&artifacts);
    let xdg = xdg(&artifacts);
    let source = Path::new(&xdg.0).join("waybar");
    let session = artifacts.path("session");
    fs::create_dir_all(&session).unwrap();
    let run = |snippet: &str| {
        let out = Command::new("bash")
            .arg("-c")
            .arg(format!("source \"$1\" || exit 99\nshift\n{snippet}"))
            .arg("bash")
            .arg(repo.script())
            .arg(&session)
            .env("XDG_CONFIG_HOME", &xdg.0)
            .current_dir(&repo.root)
            .output()
            .unwrap();
        (out.status.code(), stdout(&out))
    };
    let (code, said) = run("s11_waybar_copy \"$1\" && s11_waybar_unchanged \"$1\"");
    assert_eq!(code, Some(0), "{said}");
    let copy = json(&fs::read_to_string(session.join("waybar/config")).unwrap());
    let mut expected = json(
        &WAYBAR_CONFIG
            .replace("// the user's bar\n", "")
            .replace(" /* on top */", "")
            .replace("\"clock\",]", "\"clock\"]")
            .replace("x\"},\n}", "x\"}\n}"),
    );
    expected["modules-center"] = json(r#"["ext/workspaces"]"#);
    expected["ext/workspaces"] = json(
        r#"{"format": "{name}", "on-click": "activate", "sort-by-name": false,
            "sort-by-coordinates": true, "all-outputs": false}"#,
    );
    assert_eq!(copy, expected);
    assert_eq!(
        fs::read_to_string(session.join("waybar/style.css")).unwrap(),
        WAYBAR_STYLE
    );
    let recorded = fs::read_to_string(session.join("waybar/source.sha256")).unwrap();
    assert_eq!(
        recorded,
        format!(
            "{}  config\n{}  style.css\n",
            sha256(&source.join("config")),
            sha256(&source.join("style.css"))
        )
    );
    assert_eq!(
        fs::read_to_string(source.join("config")).unwrap(),
        WAYBAR_CONFIG,
        "the user's config is untouched"
    );
    // Made once a session: a second call keeps the copy.
    fs::write(session.join("waybar/config"), "kept").unwrap();
    assert_eq!(run("s11_waybar_copy \"$1\"").0, Some(0));
    assert_eq!(
        fs::read_to_string(session.join("waybar/config")).unwrap(),
        "kept"
    );
    // The user changes the style: the session's runs are refused.
    fs::write(source.join("style.css"), "* { color: red; }\n").unwrap();
    let (code, said) = run("s11_waybar_unchanged \"$1\"");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("style.css"), "{said}");
}

/// What an S11 run runs (m6-plan 7.0; m6-s11 1.4), recorded before it starts: S9's lines, then
/// the staged policy host's sha256, S11's held packages' (their copy beside it) and the waybar
/// copy's config and style.
#[test]
fn an_s11_run_records_the_artifacts_it_runs() {
    let artifacts = Artifacts::new("tty_run_s11_artifacts");
    let repo = ScriptRepo::new(&artifacts);
    let xdg = xdg(&artifacts);
    repo.write("third_party/smithay/kokewm.patch", "the patch\n", 0o644);
    repo.write("target/tty-subject/session/kokectl", "not kokectl\n", 0o755);
    let id = repo.ready_for_s11(&xdg);
    let home = artifacts.path("home");
    let config = home.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), "[ime]\nenabled = false\n").unwrap();
    fs::create_dir_all(home.join("waybar")).unwrap();
    fs::write(home.join("waybar/config"), "{}\n").unwrap();
    fs::write(home.join("waybar/style.css"), WAYBAR_STYLE).unwrap();
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let text = sourced(
        &repo.script(),
        "tree_id=$(build_id) && write_artifacts \"$1\" \"$2\" s11 && cat \"$1/artifacts.txt\"",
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
            "waybar config sha256",
            "waybar style sha256",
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
    assert_eq!(value("packages sha256"), sha256(&run.join("packages.txt")));
    assert_eq!(
        value("waybar config sha256"),
        sha256(&home.join("waybar/config"))
    );
    assert_eq!(
        value("waybar style sha256"),
        sha256(&home.join("waybar/style.css"))
    );
}

/// The helper of S11's runs (m6-s11 2): its usage names every step; `watch` starts the test
/// client's four watches and kokectl events into the records tty_report reads, for the run's
/// limit; the steps that drive the test client name the subject's; a step it does not have
/// is its usage, exit 2.
#[test]
fn the_s11_helper_starts_the_watches_into_their_records() {
    let artifacts = Artifacts::new("tty_run_s11_helper");
    let repo = ScriptRepo::new(&artifacts);
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let helper = sourced(
        &repo.script(),
        "spec s11-taskbar \"$1\" && s11_helper \"$1\" >\"$1/s11.sh\" && cat \"$1/s11.sh\"",
        &[run.to_str().unwrap()],
    );
    artifacts.write("s11.sh", &helper);
    // Each watch into watch-NAME.jsonl, its exit code into watch-NAME.exit
    // (`the_s11_helper_keeps_each_watchs_exit_code` runs it).
    for watch in [
        "toplevels foreign-toplevel watch --for \"$limit\"",
        "workspaces workspace watch --for \"$limit\"",
        "outputs output-management watch --for \"$limit\"",
        "power output-power watch DP-4 --for \"$limit\"",
    ] {
        assert!(
            helper.contains(&format!("\n    watched {watch}\n")),
            "{watch}: {helper}"
        );
    }
    assert!(
        helper
            .contains("\"$client\" \"$@\" >\"$dir/watch-$name.jsonl\" 2>\"$dir/watch-$name.err\"")
            && helper.contains("echo \"$?\" >\"$dir/watch-$name.exit\""),
        "{helper}"
    );
    assert!(helper.contains("\"$kokectl_bin\" events >\"$dir/events.jsonl\""));
    // The portal's calls stay on the bus until their answer (the test client, not gdbus call,
    // which leaves the bus at once and so withdraws its request), each into its record.
    assert!(
        helper.contains(
            "\"$client\" portal \"$call\" --for 120 >\"$dir/portal-$name.jsonl\" 2>\"$dir/portal-$name.err\""
        ),
        "{helper}"
    );
    assert!(!helper.contains("gdbus"), "{helper}");
    assert!(helper.contains("limit=1200\n"), "s11-taskbar's limit");
    // The usage names each step as a word of its own in an entry's step column (before the
    // description), and each step the usage names, or the runbooks use, is an arm of the
    // helper's case (at its top level, two spaces in).
    let named: Vec<&str> = helper
        .lines()
        .take_while(|l| l.starts_with('#'))
        .filter_map(|l| l.strip_prefix("#   "))
        .filter(|entry| !entry.starts_with(' '))
        .filter_map(|entry| entry.split("   ").next())
        .flat_map(|column| column.split('|'))
        .filter_map(|choice| choice.split_whitespace().next())
        .collect();
    let arms: Vec<&str> = helper
        .lines()
        .skip_while(|l| !l.starts_with("case "))
        .filter_map(|l| l.strip_prefix("  "))
        .filter(|l| !l.starts_with(' ') && !l.starts_with('*'))
        .filter_map(|l| l.split_once(')').map(|(arm, _)| arm))
        .filter(|arm| arm.chars().all(|c| c.is_ascii_lowercase() || c == '-'))
        .collect();
    for step in [
        "watch", "mark", "waybar", "activate", "bundle", "policy", "reload", "hang", "giveup",
        "title", "titled", "still", "ui", "effects", "status", "outputs", "randr", "refused",
        "kanshi", "power", "idle", "churn", "panel", "lock", "dpms", "unplug", "lost", "shot",
        "census", "portal", "hdr", "obs-dir", "grim", "frames",
    ] {
        assert!(named.contains(&step), "the usage names {step}: {named:?}");
        assert!(
            arms.contains(&step),
            "the helper's case has {step}: {arms:?}"
        );
    }
    for arm in &arms {
        assert!(
            named.contains(arm),
            "the usage names the arm {arm}: {named:?}"
        );
    }
    let out = Command::new("sh")
        .arg(run.join("s11.sh"))
        .arg("nothing")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout(&out).contains("sh s11.sh STEP"), "{out:?}");
}

/// The helper's `policy` step (s11-glass, s11-decor, s11-cursor): each sample it copies is one of
/// the tree's (`policy/samples/<sample>`, a directory of C# sources), `glass` is the glass
/// sample, and its usage and the help name the same choices.
#[test]
fn the_s11_helpers_policy_step_copies_the_trees_samples() {
    let artifacts = Artifacts::new("tty_run_s11_policy_samples");
    let repo = ScriptRepo::new(&artifacts);
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let helper = sourced(
        &repo.script(),
        "spec s11-taskbar \"$1\" && s11_helper \"$1\"",
        &[run.to_str().unwrap()],
    );
    let samples: Vec<(&str, &str)> = helper
        .lines()
        .filter_map(|l| l.trim().strip_suffix(" ;;"))
        .filter_map(|l| l.split_once(") sample="))
        .collect();
    assert_eq!(
        samples,
        [
            ("glass", "ui-decoration-glass"),
            ("decoration", "ui-decoration"),
            ("cursor", "ui-cursor"),
            ("default", ""),
        ],
        "{helper}"
    );
    for (_, sample) in samples.iter().filter(|(_, sample)| !sample.is_empty()) {
        let dir = super::workspace().join("policy/samples").join(sample);
        let sources = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("the sample {}: {e}", dir.display()))
            .filter(|f| {
                f.as_ref()
                    .is_ok_and(|f| f.path().extension().is_some_and(|x| x == "cs"))
            })
            .count();
        assert!(sources > 0, "the sample {} holds C# sources", dir.display());
    }
    assert!(
        helper.contains("echo \"sh s11.sh policy glass|decoration|cursor|default\"; exit 2"),
        "{helper}"
    );
    assert!(
        helper.contains("#   policy NAME         the policy's source: glass, decoration, cursor (the samples), default\n"),
        "{helper}"
    );
}

/// CP-M6-R R4-1: the helper's `watch` keeps each watch's exit code in `watch-*.exit`, also
/// when kokeWM's exit sends SIGTERM to the helper's group (the shells that wait for the
/// watches outlive it and write the code the client exits with once it ended).
#[test]
fn the_s11_helper_keeps_each_watchs_exit_code() {
    use std::os::unix::process::CommandExt as _;
    use std::time::Duration;

    let artifacts = Artifacts::new("tty_run_s11_watch_exits");
    let repo = ScriptRepo::new(&artifacts);
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let helper = sourced(
        &repo.script(),
        "spec s11-check \"$1\" && s11_helper \"$1\"",
        &[run.to_str().unwrap()],
    );
    // A client that records nothing: the power watch exits 2 at once (its control failed), the
    // others wait until SIGTERM and end as the real client does on it (0). Each says when it
    // takes SIGTERM (`ready-COMMAND`), so that the test sends it only then, however loaded the
    // machine is.
    let ready = artifacts.path("ready");
    fs::create_dir_all(&ready).unwrap();
    let client = artifacts.path("client.sh");
    fs::write(
        &client,
        format!(
            "#!/bin/sh\ncase $1 in output-power) exit 2 ;; esac\ntrap 'exit 0' TERM\n\
             : >'{}'/ready-\"$1\"\nwhile :; do sleep 0.05; done\n",
            ready.display()
        ),
    )
    .unwrap();
    let kokectl = artifacts.path("kokectl.sh");
    fs::write(
        &kokectl,
        "#!/bin/sh\ntrap 'exit 0' TERM\nwhile :; do sleep 0.05; done\n",
    )
    .unwrap();
    for script in [&client, &kokectl] {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let helper: String = helper
        .lines()
        .map(|l| {
            if l.starts_with("client=") {
                format!("client={}\n", client.display())
            } else if l.starts_with("kokectl_bin=") {
                format!("kokectl_bin={}\n", kokectl.display())
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    fs::write(run.join("s11.sh"), &helper).unwrap();
    let mut watch = Command::new("sh")
        .arg(run.join("s11.sh"))
        .arg("watch")
        .process_group(0)
        .spawn()
        .unwrap();
    let group = nix::unistd::Pid::from_raw(i32::try_from(watch.id()).unwrap());
    // Up to 30 s for the power watch's end (its client exits at once) and for the other
    // clients to take SIGTERM (their shells set their traps before they started them).
    let started = [
        run.join("watch-power.exit"),
        ready.join("ready-foreign-toplevel"),
        ready.join("ready-workspace"),
        ready.join("ready-output-management"),
    ];
    for _ in 0..1500 {
        if started.iter().all(|path| path.exists()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let missing: Vec<_> = started.iter().filter(|path| !path.exists()).collect();
    nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGTERM).unwrap();
    let _ = watch.wait();
    assert!(missing.is_empty(), "not started within 30 s: {missing:?}");
    // The shell opens the file before it writes the code: wait for the whole line.
    let exits = |name: &str| {
        let path = run.join(name);
        for _ in 0..500 {
            if fs::read_to_string(&path).is_ok_and(|code| code.ends_with('\n')) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::read_to_string(&path).unwrap_or_else(|e| format!("{}: {e}", path.display()))
    };
    for (name, code) in [
        ("watch-toplevels.exit", "0\n"),
        ("watch-workspaces.exit", "0\n"),
        ("watch-outputs.exit", "0\n"),
        ("watch-power.exit", "2\n"),
    ] {
        assert_eq!(exits(name), code, "{name}: {helper}");
    }
}

/// s11-workspaces' activation commits S11_ACTIVATE_AFTER s after it binds, and its row asks
/// that commit while the session is locked (m6-s11 2): the run's text and the helper tell the
/// user to unlock only well after it, not at the moment it comes.
#[test]
fn the_user_unlocks_well_after_the_activation_commits() {
    let artifacts = Artifacts::new("tty_run_s11_activate_unlock");
    let repo = ScriptRepo::new(&artifacts);
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    let after: u32 = script_value("S11_ACTIVATE_AFTER")
        .parse()
        .expect("tty-run.sh's S11_ACTIVATE_AFTER");
    let text = sourced(
        &repo.script(),
        "spec s11-workspaces \"$1\" && echo \"$what\" && s11_helper \"$1\"",
        &[run.to_str().unwrap()],
    );
    let unlocks: Vec<u32> = text
        .match_indices("unlock after about ")
        .filter_map(|(i, m)| text[i + m.len()..].split(' ').next()?.parse().ok())
        .collect();
    assert!(unlocks.len() >= 2, "the run's text and the helper: {text}");
    assert!(
        unlocks.iter().all(|&unlock| unlock >= 2 * after),
        "the commit comes {after} s after the bind; unlock after {unlocks:?}: {text}"
    );
}
