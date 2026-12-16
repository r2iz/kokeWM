// SPDX-License-Identifier: GPL-3.0-or-later
//! The M6 acceptance (judgment-log 89, J-5120–J-5123; m6-plan 7's note of 2026-11-06):
//! `scripts/tty-run.sh accept` without a VT, a seat or a device. Its dry run (three runs in one
//! session: S11's automatic smoke as accept-check, S9's scheduler A/B as accept-sched, the
//! overlay count as accept-overlay), the pre-checks that keep every safety check of a session
//! and bind the runs to the gate's record of this build but drop the S9 → S10 → S11 chain, the
//! packages it holds back (`--accept-packages`), and its helper. Nothing here starts kokewm,
//! mpv or the test client: the helper is only shown and asked for its usage.

use std::ffi::OsString;
use std::fs;
use std::process::Command;

use super::sessions::{clients, kokewm_check_config, section, session_dir, shown_file};
use super::{ScriptRepo, commands, holds, kokewm_args, prechecks, script_value, stdout};
use crate::artifacts::Artifacts;

/// The acceptance's runs in order, each with the seconds after which the outer `timeout`
/// sends TERM (accept-check ends by itself after 30 s).
const ACCEPT: [(&str, u32); 3] = [
    ("accept-check", 60),
    ("accept-sched", 1500),
    ("accept-overlay", 600),
];

/// The staged tree's directories (scripts/stage.sh), from the repository.
const STAGE_DATA: &str = "target/stage/usr/share/kokewm";
const STAGE_LIB: &str = "target/stage/usr/lib/kokewm";
/// The acceptance's records (the gate's, the packages it found), in the main checkout.
const RECORDS: &str = "target/m6/accept";
/// The subject's kokectl, which each run's own kokectl runs.
const KOKECTL: &str = "target/tty-subject/session/kokectl";
/// S11's test client beside the subject, whose watches accept-check starts.
const SHELL_CLIENT: &str = "target/tty-subject/session/examples/shell_client";
/// The gate's stages the acceptance needs passed, as the freeze step writes them.
const GATE: &str = "e2e passed 2026-11-07T01:00:00Z\n\
                    headless_scheduler_ab passed 2026-11-07T01:30:00Z\n\
                    soak passed 2026-11-07T03:30:00Z\n\
                    real_clients passed 2026-11-07T01:40:00Z\n\
                    pre_accept passed 2026-11-07T03:31:00Z found_in_use=C-30\n";
/// The pre-checks the acceptance adds to a session run's, by the start of their text.
const ACCEPT_CHECKS: [&str; 4] = [
    "the staged tree is this build's",
    "the gate passed on this build",
    "the packages the acceptance holds back are as the gate found them",
    "the test client",
];
/// The safety checks every session run keeps (m6-plan 7.0, m5a-plan 7.0): what the user's VT
/// and session must be, what must not run, the subject of this build.
const SAFETY_CHECKS: [&str; 13] = [
    "on a VT",
    "a TTY login",
    "WAYLAND_DISPLAY is not set",
    "DISPLAY is not set",
    "SSH_CONNECTION is not set",
    "no kokewm is running",
    "no hdr-probe is running",
    "the desktop's VT is known",
    "this VT",
    "the subject target/tty-subject/session/kokewm is built",
    "it is the source tree's build",
    "no firefox, thunderbird, chromium or Electron app runs with the user's real profile",
    "no VR runtime runs",
];
/// What a pacman of this machine lists, more than the acceptance holds back.
const PACMAN: &str = "firefox 140.0-1\nfcitx5 5.1.12-1\nlib32-mesa 1:25.1.0-1\nlinux 6.15.1-1\n\
                      mesa 1:25.1.0-1\nmpv 1:0.40.0-1\npipewire 1:1.4.5-1\n\
                      vulkan-intel 1:25.1.0-1\nwaybar 0.12.0-1\n";

/// The headings of a dry run's runs, in order.
fn headings(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|l| l.strip_prefix("== "))
        .filter(|l| !l.starts_with("before "))
        .map(|l| l.split_once(':').map_or(l, |(name, _)| name))
        .collect()
}

/// The verdict and text of the pre-check `check` (the start of its text) in `checks`.
fn verdict<'a>(checks: &[&'a str], check: &str) -> (&'a str, &'a str) {
    let line = checks
        .iter()
        .find(|l| l[8..].starts_with(check))
        .unwrap_or_else(|| panic!("no pre-check {check} in {checks:#?}"));
    (line[..6].trim(), &line[8..])
}

impl ScriptRepo {
    /// A directory of stand-in programs: `pacman` lists [`PACMAN`] for `-Q`.
    fn accept_bin(&self) -> OsString {
        self.write(
            "target/accept-bin/pacman",
            &format!("#!/bin/sh\n[ \"$*\" = -Q ] || exit 2\nprintf '%s' '{PACMAN}'\n"),
            0o755,
        );
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut with = self.root.join("target/accept-bin").into_os_string();
        with.push(":");
        with.push(path);
        with
    }

    /// The script with `args`, its pacman the stand-in.
    fn run_accept(&self, args: &[&str]) -> std::process::Output {
        let path = self.accept_bin();
        self.run_with(args, &[("PATH", path.as_os_str())])
    }

    /// Every record the acceptance needs, of the repository's build: its ID.
    fn ready_for_accept(&self) -> String {
        let id = self.build_id();
        self.build(&id, &id);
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
        self.write(&format!("{RECORDS}/gate-{id}.txt"), GATE, 0o644);
        let held = self.run_accept(&["--accept-packages"]);
        assert!(held.status.success(), "{held:?}");
        self.write(
            &format!("{RECORDS}/pacman-q-{id}.txt"),
            &stdout(&held),
            0o644,
        );
        self.write(
            SHELL_CLIENT,
            &format!("#!/bin/sh\n# shell_client {id}\n"),
            0o755,
        );
        self.write(KOKECTL, "#!/bin/sh\n", 0o755);
        id
    }
}

/// The dry run of the acceptance lists its three runs in one session on the staged tree, DP-2
/// at 144 Hz in SDR and scale 1.5, without the input method or DPMS (every configuration one
/// kokewm takes, every command line one its parser takes): accept-check is s11-check (30 s on
/// its own, the test client's watches, kokectl's version, debug ui, output status and census),
/// accept-sched is s9-sched (the helper's A/B, a moving window for each head), accept-overlay
/// mpv's test pattern in a window with the helper's count. Each records its artifacts with the
/// acceptance's held packages and no waybar copy, none compares the desktop's fingerprint, and
/// the three together stay within an hour of limits; the dry run writes nothing.
#[test]
fn the_dry_run_of_the_acceptance_gives_its_three_runs() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_accept");
    let repo = ScriptRepo::new(&artifacts);
    let root = repo.root.canonicalize().unwrap();
    let at = |path: &str| format!("{}/{path}", root.display());
    let out = repo.run_accept(&["--dry-run", "accept"]);
    let text = stdout(&out);
    artifacts.write("accept.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    assert!(
        !repo.root.join("target/tty-sessions").exists()
            && !repo.root.join("target/tty-runs").exists(),
        "the dry run wrote nothing: {text}"
    );
    let expected: Vec<&str> = ACCEPT.iter().map(|(run, _)| *run).collect();
    assert_eq!(headings(&text), expected, "{text}");
    let runs = commands(&text);
    assert_eq!(runs.len(), ACCEPT.len(), "{text}");
    let mut limits = 0;
    for ((run, argv), &(expected, limit)) in runs.iter().zip(&ACCEPT) {
        assert_eq!(run, expected);
        limits += limit;
        let args = kokewm_args(argv).unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"));
        let parsed =
            std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
        if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
            panic!("{run}: kokewm refuses {args:?}: {e}");
        }
        for flags in [
            &["--backend", "tty"][..],
            &["--config-dir", &at(&session_dir("accept", "config"))],
            &["--state-dir", &at(&session_dir("accept", "state"))],
            &["--cache-dir", &at(&session_dir("accept", "cache"))],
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
        assert!(!args.iter().any(|a| a == "--debug-allow-gpu-lost"), "{run}");
        assert_eq!(
            holds(args, &["--exit-after", "30s"]),
            run == "accept-check",
            "{run}: {args:?}"
        );
        let runs = clients(args);
        let helper = |name: &str| {
            format!(
                "sh {}",
                at(&format!("target/tty-runs/YYYYmmdd-HHMMSS-{run}/{name}"))
            )
        };
        match run.as_str() {
            "accept-check" => {
                assert!(
                    runs.contains(&format!("{} watch", helper("s11.sh")).as_str()),
                    "{run}: the test client's watches from kokeWM's start: {args:?}"
                );
                for asked in [
                    "kokectl version",
                    "kokectl debug ui",
                    "kokectl output status",
                    "kokectl debug census",
                ] {
                    assert!(runs.iter().any(|c| c.contains(asked)), "{asked}: {args:?}");
                }
            }
            "accept-sched" => {
                assert!(
                    runs.contains(&format!("{} sched", helper("s9.sh")).as_str()),
                    "{run}: the helper's A/B: {args:?}"
                );
                assert!(runs.iter().any(|c| c.contains("vkcube")), "{args:?}");
                assert_eq!(
                    runs.iter().filter(|c| c.contains("testsrc2")).count(),
                    2,
                    "{run}: a pattern for each 60 Hz head: {args:?}"
                );
            }
            _ => {
                assert!(
                    runs.contains(&format!("{} overlay", helper("accept.sh")).as_str()),
                    "{run}: the helper's count: {args:?}"
                );
                assert_eq!(
                    runs.iter()
                        .filter(|c| c.starts_with("mpv ") && c.contains("testsrc2"))
                        .count(),
                    1,
                    "{run}: one test pattern in a window: {args:?}"
                );
                assert!(
                    !runs.iter().any(|c| c.contains("--fs")),
                    "{run}: a window, not fullscreen: {args:?}"
                );
            }
        }
    }
    // About 40–60 minutes with the user's reading and placing (J-5121): the runs' own limits
    // stay within the hour.
    assert!(limits <= 3600, "{limits} s");

    for &(run, _) in &ACCEPT {
        let shown = section(&text, run);
        let config = shown_file(
            shown,
            &format!("{}/config.toml", session_dir("accept", "config")),
        );
        for line in [
            "layout = \"jp\"",
            "\"Mod+Shift+E\" = \"exit\"",
            "dpms_timeout = 0",
            "enabled = false",
        ] {
            assert!(
                config.lines().any(|l| l == line),
                "{run}: {line} in {config}"
            );
        }
        let outputs = shown_file(
            shown,
            &format!("{}/outputs.toml", session_dir("accept", "config")),
        );
        assert!(
            outputs.contains("mode = \"3840x2160@144\"") && !outputs.contains("hdr = true"),
            "{run}: {outputs}"
        );
        assert!(
            shown.contains("the acceptance's held packages' sha256"),
            "{run} records its artifacts: {shown}"
        );
        for absent in ["waybar copy", "fingerprint", "the routing gate"] {
            assert!(!shown.contains(absent), "{run}: no {absent}: {shown}");
        }
        let dir = artifacts.path(&format!("check-{run}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), &config).unwrap();
        fs::write(dir.join("outputs.toml"), &outputs).unwrap();
        let (code, said) = kokewm_check_config(&dir);
        assert_eq!(code, 0, "{run}: kokewm refuses the session's files: {said}");
    }
    let helper = shown_file(
        section(&text, "accept-check"),
        "target/tty-runs/YYYYmmdd-HHMMSS-accept-check/s11.sh",
    );
    assert!(
        helper.contains(&format!("client={}", at(SHELL_CLIENT))),
        "accept-check: the subject's test client: {helper}"
    );
    // The helper's session is the run's (its waybar copy and policy source are there; it was
    // empty before the acceptance: `session=''`).
    assert!(
        helper.lines().any(|l| l
            == format!(
                "session={}",
                at("target/tty-sessions/YYYYmmdd-HHMMSS-accept")
            )),
        "accept-check: the helper's session: {helper}"
    );
}

/// The helper of accept-overlay (`sh accept.sh`): its count marks a warm-up, the counted
/// section's start and end, and asks kokeWM's frames at its end; without a step it says its
/// steps and exits with 2. The warm-up and the section are the script's constants.
#[test]
fn the_acceptance_helper_marks_the_overlay_count() {
    let artifacts = Artifacts::new("tty_run_accept_helper");
    let repo = ScriptRepo::new(&artifacts);
    let text = stdout(&repo.run_accept(&["--dry-run", "accept-overlay"]));
    artifacts.write("accept-overlay.txt", &text);
    let helper = shown_file(
        section(&text, "accept-overlay"),
        "target/tty-runs/YYYYmmdd-HHMMSS-accept-overlay/accept.sh",
    );
    let warmup = script_value("OVERLAY_WARMUP");
    let seconds = script_value("OVERLAY_SECS");
    for line in [
        "mark \"overlay warm-up\"".to_owned(),
        "mark \"overlay start\"".to_owned(),
        "mark \"overlay end\"".to_owned(),
        format!("sleep \"${{2:-{warmup}}}\""),
        format!("sleep \"${{3:-{seconds}}}\""),
        "kokectl debug frames >/dev/null".to_owned(),
    ] {
        assert!(helper.contains(&line), "{line} in {helper}");
    }
    let path = artifacts.path("accept.sh");
    fs::write(&path, &helper).unwrap();
    let out = Command::new("sh").arg(&path).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("overlay"),
        "{out:?}"
    );
}

/// The acceptance's pre-checks (judgment-log 89, J-5120): every safety check of a session run
/// stays; the staged tree is this build's, the gate's record of this build in the main
/// checkout's target/m6/accept/ has each of its stages passed, the packages the acceptance
/// holds back are as the gate found them, and accept-check's test client is this build's;
/// nothing asks for S9, S10 or the way back to either. Another build's records do not count.
#[test]
fn the_acceptance_pre_checks_keep_the_safety_checks_and_drop_the_chain() {
    let artifacts = Artifacts::new("tty_run_accept_prechecks");
    let repo = ScriptRepo::new(&artifacts);
    let dry = |what: &str| {
        let text = stdout(&repo.run_accept(&["--dry-run", "accept"]));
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
    for check in ACCEPT_CHECKS {
        assert_eq!(verdict(&checks, check).0, "FAIL", "{check}: {text}");
    }
    for check in SAFETY_CHECKS {
        verdict(&checks, check);
    }
    assert!(
        text.contains("(run) the desktop's VT 2 holds your live Wayland session"),
        "{text}"
    );

    let id = repo.ready_for_accept();
    let text = dry("ready");
    let checks = prechecks(&text);
    for check in ACCEPT_CHECKS {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }
    for check in [
        "the subject target/tty-subject/session/kokewm is built",
        "it is the source tree's build",
        "the subject embeds that build ID",
        "the subject's kokectl",
    ] {
        assert_eq!(verdict(&checks, check).0, "ok", "{check}: {text}");
    }
    for chain in ["S9 passed", "S10 passed", "the way back to", "waybar"] {
        assert!(
            !checks.iter().any(|l| l.contains(chain)),
            "no {chain}: {checks:#?}"
        );
    }
    let (_, said) = verdict(&checks, ACCEPT_CHECKS[1]);
    assert!(
        said.contains(&format!("m6/accept/gate-{id}.txt"))
            && said.contains("headless_scheduler_ab passed")
            && said.contains("pre_accept passed"),
        "{said}"
    );

    // Each stage the record needs; one missing or failed fails the check.
    let stages: Vec<String> = script_value("ACCEPT_GATE_STAGES")
        .split(' ')
        .map(str::to_owned)
        .collect();
    assert_eq!(
        stages,
        [
            "e2e",
            "headless_scheduler_ab",
            "soak",
            "real_clients",
            "pre_accept"
        ]
    );
    let gate = format!("{RECORDS}/gate-{id}.txt");
    for stage in &stages {
        let without: String = GATE
            .lines()
            .filter(|l| !l.starts_with(&format!("{stage} ")))
            .map(|l| format!("{l}\n"))
            .collect();
        repo.write(&gate, &without, 0o644);
        let (failed, said) = checked(&format!("no-{stage}"), ACCEPT_CHECKS[1]);
        assert_eq!(failed, "FAIL", "{stage}");
        assert!(said.contains(&format!("no {stage}")), "{said}");
    }
    repo.write(&gate, &GATE.replace("soak passed", "soak failed"), 0o644);
    let (failed, said) = checked("soak-failed", ACCEPT_CHECKS[1]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("soak failed"), "{said}");
    // CP-M6-R B2-4: a stage of one line (J-5215): two lines of it fail, whatever their order
    // or results (a run again replaces its line).
    let soak = GATE
        .lines()
        .find(|l| l.starts_with("soak "))
        .expect("the soak's line")
        .to_owned();
    for (key, first, second) in [
        (
            "failed-passed",
            soak.replace("soak passed", "soak failed"),
            soak.clone(),
        ),
        (
            "passed-failed",
            soak.clone(),
            soak.replace("soak passed", "soak failed"),
        ),
        ("passed-passed", soak.clone(), soak.clone()),
    ] {
        let twice: String = GATE
            .lines()
            .flat_map(|l| {
                if l.starts_with("soak ") {
                    vec![first.clone(), second.clone()]
                } else {
                    vec![l.to_owned()]
                }
            })
            .map(|l| format!("{l}\n"))
            .collect();
        repo.write(&gate, &twice, 0o644);
        let (failed, said) = checked(&format!("soak-{key}"), ACCEPT_CHECKS[1]);
        assert_eq!(failed, "FAIL", "{key}: {said}");
        assert!(said.contains("soak duplicate"), "{key}: {said}");
    }
    repo.write(&gate, GATE, 0o644);
    // S11's gate record of this build is not the acceptance's.
    fs::remove_file(repo.root.join(&gate)).unwrap();
    repo.write(&format!("target/m6/s11/gate-{id}.txt"), GATE, 0o644);
    assert_eq!(checked("s11-gate", ACCEPT_CHECKS[1]).0, "FAIL");
    repo.write(&gate, GATE, 0o644);

    let packages = format!("{RECORDS}/pacman-q-{id}.txt");
    let held = fs::read_to_string(repo.root.join(&packages)).unwrap();
    repo.write(
        &packages,
        &held.replace("mesa 1:25.1.0-1", "mesa 1:25.0.0-1"),
        0o644,
    );
    let (failed, said) = checked("moved", ACCEPT_CHECKS[2]);
    assert_eq!(failed, "FAIL");
    assert!(said.contains("was: mesa 1:25.0.0-1"), "{said}");
    fs::remove_file(repo.root.join(&packages)).unwrap();
    assert_eq!(checked("no-packages", ACCEPT_CHECKS[2]).0, "FAIL");
    repo.write(&packages, &held, 0o644);

    repo.write(
        SHELL_CLIENT,
        "#!/bin/sh\n# shell_client another-build\n",
        0o755,
    );
    assert_eq!(checked("client-old", ACCEPT_CHECKS[3]).0, "FAIL");
    repo.write(SHELL_CLIENT, &format!("#!/bin/sh\n# {id}\n"), 0o755);

    repo.write(
        &format!("{STAGE_LIB}/policy/BUILD"),
        "000000000000-000000000000-000000000000\n",
        0o644,
    );
    assert_eq!(checked("stage-old", ACCEPT_CHECKS[0]).0, "FAIL");
    repo.write(
        &format!("{STAGE_LIB}/policy/BUILD"),
        &format!("{id}\n"),
        0o644,
    );
    let text = dry("ready-again");
    for check in ACCEPT_CHECKS {
        assert_eq!(verdict(&prechecks(&text), check).0, "ok", "{check}: {text}");
    }
}

/// The old parts keep their chain (J-5120 drops it from the acceptance alone): S10's runs
/// still ask for S9 passed and the way back to it, S11's for S10's.
#[test]
fn the_old_parts_keep_their_chain() {
    let artifacts = Artifacts::new("tty_run_accept_old_chain");
    let repo = ScriptRepo::new(&artifacts);
    for (scenario, chain) in [
        ("s10-sdr", ["S9 passed", "the way back to S9's build"]),
        ("s11-taskbar", ["S10 passed", "the way back to S10's build"]),
    ] {
        let text = stdout(&repo.run_accept(&["--dry-run", scenario]));
        artifacts.write(&format!("{scenario}.txt"), &text);
        let checks = prechecks(&text);
        for check in chain {
            assert_eq!(verdict(&checks, check).0, "FAIL", "{scenario}: {text}");
        }
        assert!(
            !checks.iter().any(|l| l.contains("the acceptance")),
            "{scenario}: {text}"
        );
    }
}

/// `--accept-packages` (the freeze step's record-only mode): the running kernel, then the
/// packages the three runs reach of S9's and S11's held lists (the kernel's package and the
/// GPU's userspace driver), sorted; nothing else of pacman's list. `--list` names the part.
#[test]
fn the_acceptance_holds_back_the_packages_its_runs_reach() {
    let artifacts = Artifacts::new("tty_run_accept_packages");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run_accept(&["--accept-packages"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    let kernel = Command::new("uname").arg("-r").output().unwrap();
    let kernel = String::from_utf8_lossy(&kernel.stdout).trim().to_owned();
    assert_eq!(
        text,
        format!("kernel {kernel}\nlinux 6.15.1-1\nmesa 1:25.1.0-1\nvulkan-intel 1:25.1.0-1\n")
    );
    let listed = stdout(&repo.run(&["--list"]));
    assert!(
        listed
            .lines()
            .any(|l| l == "accept: accept-check accept-sched accept-overlay"),
        "{listed}"
    );
}
