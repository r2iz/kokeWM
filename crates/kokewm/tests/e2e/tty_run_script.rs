// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/tty-run.sh` driven from tests, without a VT, a seat or a device: its dry run in
//! a git repository of its own, and its functions sourced in bash (the script runs nothing
//! when sourced).

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;
use crate::deadline::{self, Deadline};

mod accept;
mod desktop;
mod drm_debug;
mod m1;
mod s10;
mod s11;
mod s6;
mod s7;
mod s8;
mod s9;
mod sessions;

/// The script, from the workspace root.
const SCRIPT: &str = "scripts/tty-run.sh";
/// The script it sources for the C# policy's host (M2 W7).
pub(crate) const POLICY_HOST_SCRIPT: &str = "scripts/policy-host.sh";
/// The root half of drm.debug for the runs that ask for it (m5b-plan 4.9).
const DRM_DEBUG_GUARD: &str = "scripts/drm-debug-guard.sh";
/// The probe's recorded drm_info dump that the HDR runs' pre-checks give its dry run.
const PROBE_FACTS: &str = "docs/research/evidence/hdr-probe/fixtures/drm_info.json";
/// The subject, the BUILD file and the probe, as the script names them.
const SUBJECT: &str = "target/tty-subject/session/kokewm";
const BUILD_FILE: &str = "target/tty-subject/BUILD";
const PROBE: &str = "target/scratch-hdr-probe/target/debug/hdr-probe";
/// The variables a run on the user's VT has unset, and git's own configuration.
const UNSET: [&str; 5] = [
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_CONNECTION",
];

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A command for the script's tests: no graphical session, the desktop on VT 2 (so that the
/// script asks logind nothing), and git without the user's or the system's configuration.
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    for var in UNSET {
        command.env_remove(var);
    }
    command
        .env("TTY_RUN_DESKTOP_VT", "2")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdin(Stdio::null());
    command
}

fn output(command: &mut Command) -> Output {
    command
        .output()
        .unwrap_or_else(|e| panic!("cannot run {command:?}: {e}"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Runs `snippet` in bash after sourcing `script` (which then runs nothing: its path is not
/// bash's `$0`), with `args` as `$1`...: its standard output.
pub(crate) fn sourced(script: &Path, snippet: &str, args: &[&str]) -> String {
    let out = output(
        command("bash")
            .arg("-c")
            .arg(format!("source \"$1\" || exit 99\nshift\n{snippet}"))
            .arg("bash")
            .arg(script)
            .args(args),
    );
    assert!(
        out.status.code() != Some(99),
        "cannot source {}: {}",
        script.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    stdout(&out)
}

/// The WARN and ERROR lines of the kokewm log `log` of the run `run` outside the summary's
/// allowlist, as the workspace's script screens them.
pub(crate) fn outside_the_allowlist(
    artifacts: &Artifacts,
    name: &str,
    log: &str,
    run: &str,
) -> Vec<String> {
    artifacts.write(name, log);
    let path = artifacts.path(name);
    sourced(
        &workspace().join(SCRIPT),
        "outside_the_allowlist \"$1\" \"$2\"",
        &[path.to_str().expect("a UTF-8 path"), run],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

/// The lines the summary of a kokewm run gives of the stats file `stats` (written to the
/// artifacts as `name`), as the workspace's script reads it.
pub(crate) fn stats_summary(artifacts: &Artifacts, name: &str, stats: &str) -> Vec<String> {
    artifacts.write(name, stats);
    let path = artifacts.path(name);
    sourced(
        &workspace().join(SCRIPT),
        "summarize_stats \"$1\"",
        &[path.to_str().expect("a UTF-8 path")],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

/// The script's `name`, a readonly variable, as it sets it.
pub(crate) fn script_value(name: &str) -> String {
    sourced(&workspace().join(SCRIPT), &format!("echo \"${name}\""), &[])
        .trim_end()
        .to_owned()
}

/// A copy of the workspace's script in a git repository of its own, with the probe's
/// recorded facts: its dry run finds only the subject, BUILD file and probe that the test
/// makes, never those of the workspace (G6's subject among them).
struct ScriptRepo {
    root: PathBuf,
}

impl ScriptRepo {
    fn new(artifacts: &Artifacts) -> Self {
        Self::at(artifacts.path("repo"))
    }

    /// The copy at `root`.
    fn at(root: PathBuf) -> Self {
        for (from, to) in [
            (SCRIPT, SCRIPT),
            (POLICY_HOST_SCRIPT, POLICY_HOST_SCRIPT),
            (DRM_DEBUG_GUARD, DRM_DEBUG_GUARD),
            (PROBE_FACTS, PROBE_FACTS),
        ] {
            let to = root.join(to);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(workspace().join(from), &to)
                .unwrap_or_else(|e| panic!("cannot copy {from}: {e}"));
        }
        let repo = Self { root };
        repo.git(&["init", "-q"]);
        // As in the workspace, what the runs and builds write is not part of the tree.
        fs::write(repo.root.join(".git/info/exclude"), "target/\n").unwrap();
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "-m", "the script"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let out = output(
            command("git")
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

    fn script(&self) -> PathBuf {
        self.root.join(SCRIPT)
    }

    /// Runs the script with `args`.
    fn run(&self, args: &[&str]) -> Output {
        output(command(self.script()).args(args))
    }

    /// Runs the script with `args` and the variables `vars`, without the user's XDG base
    /// directories (the S6 sessions read the configuration of the home they are given).
    fn run_with(&self, args: &[&str], vars: &[(&str, &std::ffi::OsStr)]) -> Output {
        let mut command = command(self.script());
        for var in [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
        ] {
            command.env_remove(var);
        }
        output(command.args(args).envs(vars.iter().copied()))
    }

    /// The ID of the repository's tree.
    fn build_id(&self) -> String {
        let out = self.run(&["--build-id"]);
        assert!(out.status.success(), "{out:?}");
        stdout(&out).trim().to_owned()
    }

    /// Writes `contents` to `path` in the repository, executable if `mode` says so.
    fn write(&self, path: &str, contents: &str, mode: u32) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A subject that embeds the build ID `embedded`, and the BUILD file saying `built`.
    fn build(&self, embedded: &str, built: &str) {
        self.write(
            SUBJECT,
            &format!("not kokewm, built as {embedded}\n"),
            0o755,
        );
        self.write(BUILD_FILE, &format!("{built}\n"), 0o644);
    }

    /// A probe that exits with `status` when asked for exactly the restore's dry run on the
    /// recorded facts, and with 2 (its usage error) when asked anything else.
    fn probe(&self, status: u8) {
        let expected = format!("--dry-run --facts {PROBE_FACTS} --connector DP-2 --restore-sdr");
        self.write(
            PROBE,
            &format!("#!/bin/sh\n[ \"$*\" = \"{expected}\" ] || exit 2\nexit {status}\n"),
            0o755,
        );
    }
}

/// The pre-check lines of a dry run's output.
fn prechecks(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("  ok    ") || l.starts_with("  FAIL  "))
        .collect()
}

/// The argv of each `command:` line of a dry run's output, by run: the script prints them
/// with `printf %q`, which bash's `eval` reverses.
fn commands(text: &str) -> Vec<(String, Vec<String>)> {
    let mut run = None;
    let mut commands = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("== ") {
            run = rest.split_once(':').map(|(name, _)| name.to_owned());
        } else if let Some(command) = line.strip_prefix("   command: ") {
            let out = output(
                Command::new("bash")
                    .arg("-c")
                    .arg("eval \"argv=($1)\" && printf '%s\\0' \"${argv[@]}\"")
                    .arg("bash")
                    .arg(command),
            );
            assert!(out.status.success(), "{command}: {out:?}");
            let argv = out
                .stdout
                .split(|&b| b == 0)
                .filter(|a| !a.is_empty())
                .map(|a| String::from_utf8(a.to_vec()).unwrap())
                .collect();
            commands.push((run.clone().expect("a run before its command"), argv));
        }
    }
    commands
}

/// The arguments kokewm gets in `argv`, after the subject.
fn kokewm_args(argv: &[String]) -> Option<&[String]> {
    let subject = argv.iter().position(|a| a == SUBJECT)?;
    Some(&argv[subject + 1..])
}

/// Whether `args` holds `wanted` in a row.
fn holds(args: &[String], wanted: &[&str]) -> bool {
    args.windows(wanted.len()).any(|w| w == wanted)
}

/// What a run's row of plan 7 gives kokewm: the flags (each with its values) its command
/// holds, and the flags it does not.
struct Row {
    run: &'static str,
    flags: &'static [&'static [&'static str]],
    absent: &'static [&'static str],
}

/// The dry run of S4 lists its eight runs in the order of plan 7, asks for the monitor's HDR
/// setting before the first HDR run, and gives each run the flags of its row; the command
/// line of every run of kokewm, M1a's too, is one that kokewm's parser takes.
#[test]
fn the_dry_run_of_s4_gives_each_run_its_row_and_kokewm_takes_every_command_line() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s4");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--dry-run", "s4-sdr", "s4-hdr"]);
    let text = stdout(&out);
    artifacts.write("s4.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    let headings: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("== "))
        .map(|l| l.split_once(':').map_or(l, |(name, _)| name))
        .collect();
    assert_eq!(
        headings,
        [
            "split",
            "delay",
            "before hdr-pattern",
            "hdr-pattern",
            "hdr-toggle",
            "hdr-rollback",
            "hdr-roundtrip",
            "leftover-make",
            "leftover-start",
        ],
        "{text}"
    );
    assert!(
        text.contains(
            "== before hdr-pattern: asks the user to confirm that the monitor's HDR setting is ON"
        ),
        "{text}"
    );

    const VKCUBE: [&str; 2] = [
        "--run",
        "VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland",
    ];
    let rows = [
        Row {
            run: "split",
            flags: &[
                &["--exit-after", "60s"],
                &VKCUBE,
                &["--debug-invert", "300,200,600,400"],
                &["--debug-invert-moving", "256,256"],
                &["--validation", "fatal"],
            ],
            absent: &["--tty-hdr", "--tty-hdr-toggle"],
        },
        Row {
            run: "delay",
            flags: &[
                &["--exit-after", "20s"],
                &VKCUBE,
                &["--debug-gpu-delay", "25"],
            ],
            absent: &["--tty-hdr", "--validation"],
        },
        Row {
            run: "hdr-pattern",
            flags: &[
                &["--exit-after", "180s"],
                &["--tty-hdr", "on"],
                &["--debug-hdr-pattern"],
                &VKCUBE,
            ],
            absent: &["--tty-hdr-toggle", "--debug-cursor"],
        },
        Row {
            run: "hdr-toggle",
            flags: &[
                &["--exit-after", "80s"],
                &["--debug-hdr-pattern"],
                &["--tty-hdr-toggle", "20,40,60"],
            ],
            absent: &["--tty-hdr", "--debug-fail-hdr-first-frame"],
        },
        Row {
            run: "hdr-rollback",
            flags: &[
                &["--exit-after", "40s"],
                &["--tty-hdr-toggle", "10,25"],
                &["--debug-fail-hdr-first-frame", "2"],
            ],
            absent: &["--tty-hdr"],
        },
        Row {
            run: "hdr-roundtrip",
            flags: &[
                &["--exit-after", "300s"],
                &["--tty-hdr", "on"],
                &["--tty-vt-roundtrip", "2:20s"],
            ],
            absent: &["--tty-hdr-toggle"],
        },
        Row {
            run: "leftover-make",
            flags: &[&["--exit-after", "60s"], &["--tty-hdr", "on"]],
            absent: &["--tty-hdr-toggle", "--run"],
        },
        Row {
            run: "leftover-start",
            flags: &[&["--exit-after", "10s"]],
            absent: &["--tty-hdr", "--tty-hdr-toggle", "--run"],
        },
    ];
    let s4 = commands(&text);
    assert_eq!(s4.len(), rows.len(), "{text}");
    for ((run, argv), row) in s4.iter().zip(rows) {
        assert_eq!(run, row.run);
        let args = kokewm_args(argv).unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"));
        for flags in row.flags {
            assert!(holds(args, flags), "{run}: {flags:?} in {args:?}");
        }
        for flag in row.absent {
            assert!(
                !args.iter().any(|a| a == flag),
                "{run}: no {flag} in {args:?}"
            );
        }
        // How timeout stops it: leftover-make by a KILL at 10 s, the others by a TERM.
        let timeout = &argv[..argv.len() - args.len()];
        let (stop, not): (&[&str], &[&str]) = if run == "leftover-make" {
            (&["--signal=KILL", "10s"], &["--kill-after=15s"])
        } else {
            (&["--signal=TERM", "--kill-after=15s"], &["--signal=KILL"])
        };
        assert!(holds(timeout, stop), "{run}: {stop:?} in {timeout:?}");
        assert!(!holds(timeout, not), "{run}: no {not:?} in {timeout:?}");
    }

    let out = repo.run(&["--dry-run", "s3a", "s3final", "s4-sdr", "s4-hdr"]);
    let text = stdout(&out);
    let mut parsed = 0;
    for (run, argv) in commands(&text) {
        let Some(args) = kokewm_args(&argv) else {
            panic!("{run}: no subject in {argv:?}");
        };
        let argv = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
        if let Err(e) = kokewm_core::app::LaunchConfig::parse(argv) {
            panic!("{run}: kokewm refuses {args:?}: {e}");
        }
        parsed += 1;
    }
    assert_eq!(parsed, 6 + 6 + 2 + 6, "{text}");
}

/// The pre-checks follow what each run is, not its name: an HDR run of kokewm checks the
/// subject's build like any run of kokewm (a BUILD of another tree fails its dry run), and
/// also the probe and its restore's dry run; a probe run checks only the probe.
#[test]
fn a_build_of_another_tree_fails_the_dry_run_of_an_hdr_run() {
    let artifacts = Artifacts::new("tty_run_build_mismatch");
    let repo = ScriptRepo::new(&artifacts);
    let id = repo.build_id();
    assert!(id.len() > 20, "{id}");
    repo.build(&id, &id);
    repo.probe(0);
    let subject = [
        format!("  ok    the subject {SUBJECT} is built"),
        format!("  ok    it is the source tree's build ({BUILD_FILE}: {id}, tree: {id})"),
        "  ok    the subject embeds that build ID (a failed rebuild left an older one)".to_owned(),
    ];
    let probe = [
        format!("  ok    the HDR probe {PROBE} is built"),
        format!(
            "  ok    hdr-restore --dry-run passes (the probe's restore of DP-2 on {PROBE_FACTS})"
        ),
    ];
    let dry_run = |run: &str| {
        let out = repo.run(&["--dry-run", run]);
        let text = stdout(&out);
        artifacts.write(&format!("{run}.txt"), &text);
        (out.status.code(), text)
    };

    let (_, text) = dry_run("hdr-toggle");
    let checks = prechecks(&text);
    for line in subject.iter().chain(&probe) {
        assert!(checks.contains(&line.as_str()), "{line:?} in {checks:#?}");
    }
    let (_, text) = dry_run("split");
    let checks = prechecks(&text);
    assert!(checks.contains(&subject[1].as_str()), "{checks:#?}");
    assert!(
        !checks
            .iter()
            .any(|l| l.contains(PROBE) || l.contains("hdr-restore --dry-run")),
        "an SDR run needs no probe: {checks:#?}"
    );
    let (_, text) = dry_run("hdr-restore");
    let checks = prechecks(&text);
    assert!(checks.contains(&probe[0].as_str()), "{checks:#?}");
    assert!(
        !checks
            .iter()
            .any(|l| l.contains("subject") || l.contains("hdr-restore --dry-run")),
        "a probe run needs no subject: {checks:#?}"
    );

    repo.build(&id, "0123456789ab-another-tree");
    let (status, text) = dry_run("hdr-toggle");
    assert_eq!(status, Some(1), "{text}");
    let failed = format!(
        "  FAIL  it is the source tree's build ({BUILD_FILE}: 0123456789ab-another-tree, tree: \
         {id})"
    );
    assert!(prechecks(&text).contains(&failed.as_str()), "{text}");
    assert!(text.ends_with("a real run would not start\n"), "{text}");

    repo.build(&id, &id);
    repo.probe(4);
    let (_, text) = dry_run("hdr-toggle");
    let failed = format!(
        "  FAIL  hdr-restore --dry-run passes (the probe's restore of DP-2 on {PROBE_FACTS})"
    );
    assert!(prechecks(&text).contains(&failed.as_str()), "{text}");
}

/// The subject is what the header's build line makes: Cargo's `session` profile, into
/// `target/tty-subject/session/`, a release whose overflow checks and debug assertions are
/// kept (S5's unoptimized debug subject took twice the time to draw a frame).
#[test]
fn the_subject_is_the_session_profiles_build_with_the_checks_kept() {
    let script = fs::read_to_string(workspace().join(SCRIPT)).unwrap();
    let header: Vec<&str> = script.lines().take_while(|l| l.starts_with('#')).collect();
    let build = "#       --profile session -p kokewm -p kokectl &&";
    assert!(header.contains(&build), "{build:?} in {header:#?}");
    assert!(
        SUBJECT.starts_with("target/tty-subject/session/"),
        "{SUBJECT}"
    );

    let manifest = fs::read_to_string(workspace().join("Cargo.toml")).unwrap();
    let profile: Vec<&str> = manifest
        .lines()
        .skip_while(|l| *l != "[profile.session]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    for setting in [
        "inherits = \"release\"",
        "debug-assertions = true",
        "overflow-checks = true",
    ] {
        assert!(profile.contains(&setting), "{setting:?} in {profile:#?}");
    }
    assert!(
        !profile.iter().any(|l| l.starts_with("opt-level")),
        "the release's opt-level: {profile:#?}"
    );
}

/// kokewm's color lines (M1b T2) as the script reads them: the color properties its start
/// found (max bpc 10 is what leftover-make leaves), what each write read back, and the
/// guard's restore line at its exit.
mod color_log {
    pub(super) const FOUND_SDR: &str = "2026-10-02T01:15:00.250000Z  INFO \
        kokewm_core::backend::tty::kms: color properties colorspace=true bt2020_rgb=true \
        hdr_output_metadata=true max_bpc=8 broadcast_rgb=\"Automatic\"";
    pub(super) const FOUND_LEFTOVER: &str = "2026-10-02T01:15:00.250000Z  INFO \
        kokewm_core::backend::tty::kms: color properties colorspace=true bt2020_rgb=true \
        hdr_output_metadata=true max_bpc=10 broadcast_rgb=\"Automatic\"";
    pub(super) const SDR: &str = "2026-10-02T01:15:00.260000Z  INFO \
        kokewm_core::backend::tty::kms: connector color colorspace=Default max_bpc=8 \
        vrr_enabled=false";
    pub(super) const HDR: &str = "2026-10-02T01:15:10.100000Z  INFO \
        kokewm_core::backend::tty::kms: connector color colorspace=Bt2020Rgb \
        hdr_metadata=\"eotf=ST2084 max_cll=1107 max_fall=972\" max_bpc=10 vrr_enabled=false";
    /// A state that is neither the SDR default nor HDR10.
    pub(super) const OTHER: &str = "2026-10-02T01:15:10.100000Z  INFO \
        kokewm_core::backend::tty::kms: connector color colorspace=Bt2020Rgb max_bpc=10 \
        vrr_enabled=false";
    pub(super) const RESTORED: &str = "2026-10-02T01:15:20.400000Z  INFO \
        kokewm_core::app::tty: color restore ok read_back=ReadBack { .. }";
    pub(super) const SKIPPED: &str = "2026-10-02T01:15:20.400000Z  INFO \
        kokewm_core::app::tty: color restore skipped: session paused";
    pub(super) const FAILED: &str = "2026-10-02T01:15:20.400000Z ERROR \
        kokewm_core::app::tty: color restore failed e=KMS refused the color state: Invalid \
        argument (os error 22)";
    /// A line of no color.
    pub(super) const PAUSED: &str =
        "2026-10-02T01:15:20.400000Z  INFO kokewm_core::app::tty: session paused n=1";
}

/// Writes kokewm's log of `lines` to `kokewm.log` in `artifacts`: its path.
fn kokewm_log(artifacts: &Artifacts, lines: &[&str]) -> PathBuf {
    let mut log = lines.join("\n");
    log.push('\n');
    artifacts.write("kokewm.log", log);
    artifacts.path("kokewm.log")
}

/// What the script tells the user after an HDR run of kokewm, from the guard's restore line
/// (M1b T2), the exit code, and after an exit code 0 without a restore line the last color
/// written (or, with none written, the leftover HDR the start found): whether DP-2 may
/// still be HDR and what to do then.
#[test]
fn the_next_step_after_an_hdr_run_follows_the_restore_line_and_the_exit_code() {
    use color_log::*;
    let artifacts = Artifacts::new("tty_run_next_step");
    let signal =
        "next: kokewm was ended by a signal (exit code 137) before it could put SDR back: ";
    let maybe_hdr = |rc: &str| {
        format!("next: exit code {rc}, no color restore line, and DP-2 may still be in HDR")
    };
    let failed_without_restore = |rc: &str| {
        format!(
            "next: exit code {rc} and no color restore line: DP-2 may still be in HDR (a color \
             write that failed its\n      read-back logs no line, so kokewm's log cannot tell)"
        )
    };
    let sdr = "next: DP-2 is in SDR (the last color kokewm wrote was the SDR default, or it wrote \
               none and found no\n      leftover HDR): nothing to put back; go on";
    // The exit code, the run, kokewm's log, the start of what the script says, and whether
    // it asks for hdr-restore now.
    let rows: [(&str, &str, &[&str], String, bool); 17] = [
        (
            "0",
            "hdr-toggle",
            &[FOUND_SDR, SDR, HDR, SDR, RESTORED],
            "next: kokewm put SDR back and read it back; go on".to_owned(),
            false,
        ),
        (
            "124",
            "hdr-pattern",
            &[FOUND_SDR, HDR, SDR, RESTORED],
            "next: kokewm put SDR back and read it back, but exited with 124; tell the agent"
                .to_owned(),
            false,
        ),
        (
            "0",
            "hdr-roundtrip",
            &[FOUND_SDR, HDR, PAUSED, SKIPPED],
            "next: kokewm ended while its session was paused and could not put SDR back: run\n      \
             scripts/tty-run.sh hdr-restore now, on this VT, or go to the desktop (Ctrl+Alt+F2)"
                .to_owned(),
            true,
        ),
        (
            "4",
            "hdr-toggle",
            &[FOUND_SDR, HDR, FAILED],
            "next: kokewm could NOT put SDR back on DP-2: run scripts/tty-run.sh hdr-restore now"
                .to_owned(),
            true,
        ),
        (
            "137",
            "leftover-make",
            &[FOUND_SDR, HDR],
            "next: DP-2 stays in HDR on purpose (the console too) until the next run, \
             leftover-start,\n      resets it: go on"
                .to_owned(),
            false,
        ),
        ("137", "hdr-pattern", &[FOUND_SDR, HDR], signal.to_owned(), true),
        // A signal may have come in the middle of a write: the last line logged tells no
        // more than that DP-2 may be in HDR.
        ("137", "hdr-toggle", &[FOUND_SDR, HDR, SDR], signal.to_owned(), true),
        (
            "0",
            "leftover-start",
            &[FOUND_LEFTOVER, SDR],
            sdr.to_owned(),
            false,
        ),
        ("0", "hdr-pattern", &[FOUND_SDR], sdr.to_owned(), false),
        // kokewm failed without a restore line: a write whose read-back failed is not
        // logged, so the last line logged may be an SDR that DP-2 no longer shows (the HDR
        // and the rollback to SDR both failed their read-back, and the guard took the SDR
        // as written), or a panic (101) cut the restore short.
        (
            "1",
            "hdr-toggle",
            &[FOUND_SDR, SDR, HDR, SDR],
            failed_without_restore("1"),
            true,
        ),
        ("4", "hdr-toggle", &[FOUND_SDR, SDR], failed_without_restore("4"), true),
        (
            "101",
            "hdr-toggle",
            &[FOUND_SDR, SDR, HDR],
            failed_without_restore("101"),
            true,
        ),
        // leftover-start failed before its first write: the HDR leftover-make left is there.
        (
            "1",
            "leftover-start",
            &[FOUND_LEFTOVER],
            failed_without_restore("1"),
            true,
        ),
        ("1", "leftover-start", &[PAUSED], failed_without_restore("1"), true),
        // Exit code 0 and no restore line, and the last color written was not the SDR
        // default: the guard took it for the SDR default.
        ("0", "hdr-pattern", &[FOUND_SDR, HDR], maybe_hdr("0"), true),
        ("0", "hdr-toggle", &[FOUND_SDR, SDR, OTHER], maybe_hdr("0"), true),
        ("0", "leftover-start", &[FOUND_LEFTOVER], maybe_hdr("0"), true),
    ];
    for (rc, run, lines, expected, asks_restore) in rows {
        let log = kokewm_log(&artifacts, lines);
        let next = sourced(
            &workspace().join(SCRIPT),
            "kokewm_next_step \"$1\" \"$2\" \"$3\"",
            &[rc, run, log.to_str().unwrap()],
        );
        assert!(
            next.starts_with(&expected),
            "{rc} {run} {lines:#?}: {expected:?} in\n{next}"
        );
        assert_eq!(
            next.contains("hdr-restore now"),
            asks_restore,
            "{rc} {run} {lines:#?}: {next}"
        );
    }
}

/// A run ends as planned with exit code 0, except one KILLed on purpose (leftover-make),
/// with 137 alone; and an HDR run of kokewm only where the next step asks for no
/// hdr-restore (the guard put SDR back, DP-2 stayed in SDR, or leftover-make kept HDR on
/// purpose).
#[test]
fn only_a_run_killed_on_purpose_succeeds_with_137() {
    use color_log::*;
    let artifacts = Artifacts::new("tty_run_ended_as_planned");
    let script = workspace().join(SCRIPT);
    let rows: [(&str, &str, &[&str], &str); 14] = [
        ("leftover-make", "137", &[FOUND_SDR, HDR], "yes"),
        ("leftover-make", "0", &[FOUND_SDR, HDR, SDR, RESTORED], "no"),
        ("leftover-make", "1", &[FOUND_SDR, HDR], "no"),
        (
            "hdr-toggle",
            "0",
            &[FOUND_SDR, SDR, HDR, SDR, RESTORED],
            "yes",
        ),
        ("hdr-toggle", "137", &[FOUND_SDR, HDR], "no"),
        // The exit code says nothing of the guard's restore.
        ("hdr-toggle", "0", &[FOUND_SDR, HDR, FAILED], "no"),
        (
            "hdr-roundtrip",
            "0",
            &[FOUND_SDR, HDR, PAUSED, SKIPPED],
            "no",
        ),
        ("hdr-pattern", "0", &[FOUND_SDR, HDR], "no"),
        ("leftover-start", "0", &[FOUND_LEFTOVER, SDR], "yes"),
        ("leftover-start", "0", &[FOUND_LEFTOVER], "no"),
        ("split", "0", &[FOUND_SDR, SDR], "yes"),
        ("split", "1", &[FOUND_SDR, SDR], "no"),
        ("split", "137", &[FOUND_SDR, SDR], "no"),
        ("hdr-restore", "0", &[], "yes"),
    ];
    for (run, rc, lines, expected) in rows {
        let log = kokewm_log(&artifacts, lines);
        let answer = sourced(
            &script,
            "spec \"$1\" '' && if ended_as_planned \"$2\" \"$1\" \"$3\"; then echo yes; else \
             echo no; fi",
            &[run, rc, log.to_str().unwrap()],
        );
        assert_eq!(answer.trim(), expected, "{run} {rc} {lines:#?}");
    }
}

/// When the runs end, or stop, after leftover-make kept DP-2 in HDR on purpose, no
/// leftover-start resets it: the script says so.
#[test]
fn the_last_run_being_leftover_make_asks_for_a_reset() {
    let script = workspace().join(SCRIPT);
    let after = |run: &str, rc: &str| {
        sourced(
            &script,
            "desktop_vt=2; after_the_last_run \"$1\" \"$2\"",
            &[run, rc],
        )
    };
    let kept = after("leftover-make", "137");
    assert!(
        kept.starts_with("DP-2 is still in HDR from leftover-make")
            && kept.contains("scripts/tty-run.sh leftover-start")
            && kept.contains("scripts/tty-run.sh hdr-restore"),
        "{kept}"
    );
    for (run, rc) in [
        ("leftover-make", "0"),
        ("leftover-make", "1"),
        ("leftover-start", "0"),
        ("hdr-toggle", "137"),
    ] {
        assert_eq!(
            after(run, rc),
            "",
            "{run} {rc}: its own next step says what to do"
        );
    }
}

/// The summary of a run of kokewm on the VT names, for an HDR run, what DP-2 showed last,
/// the guard's restore and the next step; a run KILLed on purpose has no exit summary to
/// miss.
#[test]
fn the_summary_of_an_hdr_run_names_the_restore_and_the_next_step() {
    let artifacts = Artifacts::new("tty_run_summary_of_an_hdr_run");
    let start = "\
2026-10-02T01:15:00.000001Z  INFO kokewm: kokewm starting build=0123-4567-89ab
2026-10-02T01:15:00.210000Z  INFO kokewm_core::app::tty: fencing supported=true
2026-10-02T01:15:00.300000Z  INFO kokewm_core::output::drm::kms: scanout buffer fourcc=XR24 \
modifier=0x10000000000000c
";
    let switched = "\
2026-10-02T01:15:20.100000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084\" max_bpc=10 vrr_enabled=false
2026-10-02T01:15:20.300000Z  INFO kokewm_core::output::drm::kms: scanout buffer fourcc=XR30 \
modifier=0x10000000000000c
";
    let restored = "\
2026-10-02T01:16:20.100000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Default max_bpc=8 vrr_enabled=false
2026-10-02T01:16:20.200000Z  INFO kokewm_core::app::tty: color restore ok read_back=ReadBack { .. }
";
    let exit = "2026-10-02T01:16:20.500000Z  INFO kokewm_core::app::stop: exit status=0 \
                gpu=idle census=ok validation_errors=0 clients_terminated=0\n";
    let summary = |run: &str, rc: &str, log: String| {
        let dir = artifacts.path(run);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("kokewm.log"), log).unwrap();
        sourced(
            &workspace().join(SCRIPT),
            "spec \"$1\" '' && rc=$2 ended_by_signal=false tree_id=0123-4567-89ab && \
             summarize_kokewm \"$3\" \"$1\" 2>&1",
            &[run, rc, dir.to_str().unwrap()],
        )
    };

    let text = summary(
        "hdr-toggle",
        "0",
        [start, switched, restored, exit].concat(),
    );
    let last_lines: Vec<&str> = text.lines().filter(|l| l.starts_with("last: ")).collect();
    assert_eq!(
        last_lines,
        [
            format!("last: {}", switched.lines().nth(1).unwrap()),
            format!("last: {}", restored.lines().next().unwrap()),
        ],
        "{text}"
    );
    for expected in [
        "WARN and ERROR lines outside the allowlist: 0\n",
        restored.lines().nth(1).unwrap(),
        "\nnext: kokewm put SDR back and read it back; go on\n",
        " exit status=0 ",
    ] {
        assert!(text.contains(expected), "{expected:?} in\n{text}");
    }
    assert!(
        !text.contains("WARNING") && !text.contains("no line"),
        "{text}"
    );

    let text = summary("leftover-make", "137", [start, switched].concat());
    for expected in [
        "no color restore line (nothing to restore, or kokewm was killed)\n",
        "next: DP-2 stays in HDR on purpose",
    ] {
        assert!(text.contains(expected), "{expected:?} in\n{text}");
    }
    assert!(
        !text.contains("exit status"),
        "KILLed, no summary to miss: {text}"
    );

    let text = summary("split", "0", [start, exit].concat());
    assert!(
        !text.contains("last: ") && !text.contains("next:") && !text.contains("restore"),
        "an SDR run: {text}"
    );
    assert!(text.contains(" exit status=0 "), "{text}");
}

/// The ways out the user is told before a run: an HDR run's name hdr-restore for every way
/// that leaves DP-2 in HDR and warn of the dark at each switch; an SDR run's suggest the
/// pkill from another VT, which an HDR run must not (a TERM while another VT is shown
/// leaves HDR).
#[test]
fn an_hdr_run_tells_the_ways_out_that_leave_hdr() {
    let script = workspace().join(SCRIPT);
    let ways_out = |run: &str| sourced(&script, "spec \"$1\" '' && ways_out", &[run]);
    let pkill = "pkill -TERM -x kokewm (KILL after 10 s)";
    for run in ["hdr-toggle", "leftover-start"] {
        let text = ways_out(run);
        assert!(
            text.contains("scripts/tty-run.sh hdr-restore")
                && text.contains("goes dark for about 3 s")
                && text.contains("Every other way leaves DP-2 in HDR")
                && !text.contains(pkill),
            "{run}: {text}"
        );
    }
    let text = ways_out("split");
    assert!(
        text.contains(pkill) && !text.contains("hdr-restore") && !text.contains("dark for"),
        "{text}"
    );
}

/// Before the first HDR run the user confirms the monitor's HDR setting: only yes goes on.
/// What was typed before the question does not answer it.
#[test]
fn only_yes_confirms_the_monitor_hdr_setting() {
    let script = workspace().join(SCRIPT);
    // The answer comes well after the question, as the user's would: the question first
    // drops what is already waiting.
    let answer = |typed: &str| {
        sourced(
            &script,
            "{ sleep 1; printf %s \"$1\"; } | \
             if confirm_monitor_hdr >/dev/null; then echo confirmed; else echo refused; fi",
            &[typed],
        )
    };
    assert_eq!(answer("yes\n").trim(), "confirmed");
    // No, and the end of the input.
    for typed in ["no\n", ""] {
        assert_eq!(answer(typed).trim(), "refused", "{typed:?}");
    }
    let early = sourced(
        &script,
        "{ printf 'yes\\n'; sleep 1; } | { sleep 0.3; \
         if confirm_monitor_hdr >/dev/null; then echo confirmed; else echo refused; fi; }",
        &[],
    );
    assert_eq!(early.trim(), "refused", "a yes typed before the question");
}

/// main runs the runs in order and stops at the first that did not end as planned; when
/// no run follows, it reminds the user of the HDR that leftover-make kept, from the last
/// run whose command ran (a run stopped before its start ran nothing). Each run is told
/// which run ran before it. The runs themselves are stubs here.
#[test]
fn main_reminds_of_the_hdr_kept_by_the_last_run_that_ran() {
    let script = workspace().join(SCRIPT);
    // Each outcome: started, rc, passed, interrupted.
    let main = |runs: &str, outcomes: &[&str]| {
        let mut args = vec![runs];
        args.extend(outcomes);
        sourced(
            &script,
            r#"read -ra scenarios <<<"$1"; shift
outcomes=("$@")
build_id() { echo tree; }
precheck() { :; }
confirm_monitor_hdr() { :; }
sleep() { :; }
run_one() {
  IFS=, read -r started rc passed interrupted <<<"${outcomes[0]}"
  outcomes=("${outcomes[@]:1}")
  ended_by_signal=false
  echo "ran $1 after '${2-}' ${3-}"
}
main "${scenarios[@]}"
echo "main $?""#,
            &args,
        )
    };
    let kept = "DP-2 is still in HDR from leftover-make";

    // Ctrl+C after Enter, while leftover-start was set up: it did not start.
    let text = main(
        "leftover-make leftover-start",
        &["true,137,true,false", "false,130,false,true"],
    );
    assert!(
        text.contains("ran leftover-make after '' \n")
            && text.contains("ran leftover-start after 'leftover-make' 137\n")
            && text.contains("stopped after leftover-start (exit code 130)")
            && text.contains(kept)
            && text.ends_with("main 1\n"),
        "{text}"
    );
    let text = main(
        "leftover-make leftover-start",
        &["true,137,true,false", "true,0,true,false"],
    );
    assert!(
        text.contains("\ndone.") && !text.contains(kept) && text.ends_with("main 0\n"),
        "{text}"
    );
    let text = main("leftover-make", &["true,137,true,false"]);
    assert!(text.contains("\ndone.") && text.contains(kept), "{text}");
    // leftover-start ran and failed: its own next step says what DP-2 shows.
    let text = main(
        "leftover-make leftover-start",
        &["true,137,true,false", "true,1,false,false"],
    );
    assert!(
        text.contains("stopped after leftover-start (exit code 1)") && !text.contains(kept),
        "{text}"
    );
    let text = main(
        "hdr-toggle leftover-make leftover-start",
        &["true,1,false,false"],
    );
    assert!(
        text.contains("stopped after hdr-toggle (exit code 1)")
            && !text.contains("ran leftover-make")
            && !text.contains(kept),
        "{text}"
    );
}

/// A Ctrl+C at a run's prompt ends the script at once, before anything is set up; after
/// leftover-make it still reminds the user that DP-2 is in HDR.
#[test]
fn a_ctrl_c_at_the_prompt_after_leftover_make_asks_for_a_reset() {
    use std::io::{BufRead as _, BufReader};
    use std::sync::mpsc;
    use std::time::Duration;

    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;

    let artifacts = Artifacts::new("tty_run_ctrl_c_at_the_prompt");
    let repo = ScriptRepo::new(&artifacts);
    let kept = "DP-2 is still in HDR from leftover-make";
    for (last, last_rc, reminds) in [("leftover-make", "137", true), ("", "", false)] {
        let mut child = command("bash")
            .arg("-c")
            .arg(
                "source \"$1\" || exit 99\nrun_one leftover-start \"$2\" \"$3\"\n\
                 echo \"run_one returned $rc\"",
            )
            .arg("bash")
            .arg(repo.script())
            .args([last, last_rc])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("bash runs");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (lines, received) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        let mut text = String::new();
        let shown = Deadline::after(Duration::from_secs(20));
        while !text.contains("Ways out") {
            match received.recv_timeout(shown.remaining()) {
                Ok(line) => text += &(line + "\n"),
                Err(e) => panic!("no ways out before the prompt ({e}): {text}"),
            }
        }
        let pid = Pid::from_raw(i32::try_from(child.id()).expect("a pid fits in i32"));
        // The prompt follows the ways out once what was typed before is dropped; a Ctrl+C
        // that comes earlier only marks the run interrupted.
        let status = deadline::poll(Duration::from_secs(5), Duration::from_millis(50), || {
            let status = child.try_wait().unwrap();
            if status.is_none() {
                kill(pid, Signal::SIGINT).expect("bash is there");
            }
            status
        });
        drop(stdin);
        if status.is_none() {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        reader.join().unwrap();
        text.extend(received.try_iter().map(|line| line + "\n"));
        artifacts.write(&format!("after-{last}.txt"), &text);
        assert_eq!(status.code(), Some(130), "{status:?}: {text}");
        assert!(
            text.contains("stopped before leftover-start.") && !text.contains("run_one returned"),
            "{text}"
        );
        assert_eq!(text.contains(kept), reminds, "after {last:?}: {text}");
        assert!(
            !repo.root.join("target/tty-runs").exists(),
            "nothing is set up: {text}"
        );
    }
}

/// The scripts that run kokewm and end what it leaves.
const CLEANUP_SCRIPTS: [&str; 3] = [SCRIPT, "scripts/nested-run.sh", "scripts/u4-session.sh"];

/// R-03 (M2's Codex review, R): a client number in kokewm's log names no identity: the
/// client may have ended and another process of the run's session taken the number and a
/// group of it (the old cleanup sent that group TERM and KILL). Each script runs kokewm under
/// the subject's reaper (`--reap-leftovers`), which ends by their identity the processes
/// kokewm left (`reap_leftovers`), and none of them signals a group by a number or reads
/// client numbers from the log.
#[test]
fn the_scripts_end_what_kokewm_leaves_through_the_reaper_only() {
    for script in CLEANUP_SCRIPTS {
        let text = fs::read_to_string(workspace().join(script)).unwrap();
        let code: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .collect();
        assert!(
            code.iter()
                .any(|l| l.contains("--reap-leftovers \"$dir/cleanup.txt\" --")),
            "{script} runs kokewm under the reaper"
        );
        for line in &code {
            assert!(
                !(line.contains("kill ") && line.contains("-- \"-$")),
                "{script} signals a group by number: {line}"
            );
            assert!(
                !line.contains("started client pid="),
                "{script} reads client numbers from the log: {line}"
            );
        }
        let defined = sourced(
            &workspace().join(script),
            "type -t end_leftover_clients || echo none",
            &[],
        );
        assert_eq!(defined, "none\n", "{script}");
    }
}
