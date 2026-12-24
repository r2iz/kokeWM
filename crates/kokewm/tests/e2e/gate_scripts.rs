// SPDX-License-Identifier: GPL-3.0-or-later
//! The quality gates' own rules (m3-plan Z12): the gate environment that `check.sh`,
//! `check-cs.sh` and `check-gpu.sh` set right after their memory cap (B10-06: a runtime
//! directory and a session bus of their own), `check-gpu.sh`'s refusal while
//! `target/locks/no-gpu` is there (3 の 42), and its e2e tiers (3 の 43): the smoke at each
//! checkpoint, the full tier before the user's sessions (with the compositors of the
//! contract's second, third and fourth stages it builds for its heavy e2e).
//!
//! `check-gpu.sh` runs in a git repository of its own, its memory cap already held
//! (`KOKEWM_CAPPED`), with a stand-in `cargo` that notes each call: nothing is built and
//! no GPU is reached.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;

mod conditions;
mod restore_feeds;
mod uncapped;

/// The gate environment, sourced by the gates.
const GATE_ENV: &str = "scripts/gate-env.sh";
/// The e2e tiers, sourced by `check-gpu.sh`.
const TIERS: &str = "scripts/e2e-tiers.sh";
/// The gates that set the gate environment.
const GATES: [&str; 3] = [
    "scripts/check.sh",
    "scripts/check-cs.sh",
    "scripts/check-gpu.sh",
];
/// The script that builds the compositor of the contract's second stage (M5b's) for the full
/// tier's e2e.
const TIER2_SUBJECT: &str = "scripts/tier2-subject.sh";
/// The script that builds the compositor of the contract's third stage (M6's, the user's m3)
/// for the full tier's e2e of the user's move between M6 and M7.
const TIER3_SUBJECT: &str = "scripts/tier3-subject.sh";
/// The script that builds the compositor of the contract's fourth stage (M7's, the user's
/// installed m7) for the full tier's e2e of the stages' matrix between M7 and M8.
const TIER4_SUBJECT: &str = "scripts/tier4-subject.sh";
/// What `check-gpu.sh` sources or runs, copied into the test's repository.
const CHECK_GPU_FILES: [&str; 10] = [
    "scripts/check-gpu.sh",
    "scripts/capped.sh",
    GATE_ENV,
    TIERS,
    "scripts/test-features.sh",
    "scripts/tty-run.sh",
    "scripts/policy-host.sh",
    TIER2_SUBJECT,
    TIER3_SUBJECT,
    TIER4_SUBJECT,
];

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write_executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn output(command: &mut Command) -> Output {
    command
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {command:?}: {e}"))
}

/// A git repository of its own holding copies of `files` of the workspace, and a stand-in
/// `cargo` that notes each call in `cargo-calls`, the e2e subject it was given
/// (`KOKEWM_E2E_BIN` below `target/`, empty without one) in `cargo-subjects`, and the third
/// stage's compositor and C# build it was given (`KOKEWM_E2E_TIER3_BIN` and
/// `KOKEWM_E2E_TIER3_CS`, each empty without one, after a space) in `cargo-tier3`, the
/// fourth stage's likewise (`KOKEWM_E2E_TIER4_BIN` and `KOKEWM_E2E_TIER4_CS`) in
/// `cargo-tier4`, and the goldens' writers it was given (`KOKE_REGEN` and `KOKE_UI_BLESS`,
/// likewise) in `cargo-writers`.
struct GateRepo {
    artifacts: Artifacts,
    root: PathBuf,
    bin: PathBuf,
}

impl GateRepo {
    fn new(test: &str, files: &[&str]) -> Self {
        let artifacts = Artifacts::new(test);
        let root = artifacts.path("repo");
        for file in files {
            let to = root.join(file);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(workspace().join(file), &to)
                .unwrap_or_else(|e| panic!("cannot copy {file}: {e}"));
        }
        let repo = Self {
            bin: artifacts.path("bin"),
            artifacts,
            root,
        };
        write_executable(
            &repo.bin.join("cargo"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{}'\n\
                 printf '%s\\n' \"${{KOKEWM_E2E_BIN##*/target/}}\" >>'{}'\n\
                 printf '%s %s\\n' \"$KOKEWM_E2E_TIER3_BIN\" \"$KOKEWM_E2E_TIER3_CS\" >>'{}'\n\
                 printf '%s %s\\n' \"$KOKEWM_E2E_TIER4_BIN\" \"$KOKEWM_E2E_TIER4_CS\" >>'{}'\n\
                 printf '%s %s\\n' \"$KOKE_REGEN\" \"$KOKE_UI_BLESS\" >>'{}'\n",
                repo.artifacts.path("cargo-calls").display(),
                repo.artifacts.path("cargo-subjects").display(),
                repo.artifacts.path("cargo-tier3").display(),
                repo.artifacts.path("cargo-tier4").display(),
                repo.artifacts.path("cargo-writers").display()
            ),
        );
        repo.git(&["init", "-q"]);
        fs::write(repo.root.join(".git/info/exclude"), "target/\n").unwrap();
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "-m", "the scripts"]);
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
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    /// Runs `check-gpu.sh` with `args`, its memory cap taken as held, the stand-in `cargo`
    /// first in `PATH`, and no lock directory of the caller's.
    fn check_gpu(&self, args: &[&str]) -> Output {
        self.gate("scripts/check-gpu.sh", args, &[])
    }

    /// Runs the gate `script` with `args` and `env` as [`Self::check_gpu`] runs `check-gpu.sh`.
    fn gate(&self, script: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&path));
        output(
            Command::new(self.root.join(script))
                .args(args)
                .envs(env.iter().copied())
                .env("KOKEWM_CAPPED", "test")
                .env("PATH", std::env::join_paths(paths).unwrap())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .env_remove("KOKEWM_LOCK_DIR")
                .current_dir(&self.root),
        )
    }

    /// Forgets the calls of the stand-in `cargo` so far, and their subjects.
    fn forget_calls(&self) {
        for notes in [
            "cargo-calls",
            "cargo-subjects",
            "cargo-tier3",
            "cargo-tier4",
            "cargo-writers",
        ] {
            let _ = fs::remove_file(self.artifacts.path(notes));
        }
    }

    /// The e2e subject of each call of the stand-in `cargo` (`KOKEWM_E2E_BIN` below
    /// `target/`), one per line.
    fn cargo_subjects(&self) -> Vec<String> {
        fs::read_to_string(self.artifacts.path("cargo-subjects"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The e2e runs (nextest of the kokewm package) of the stand-in `cargo`, each with its
    /// subject.
    fn e2e_runs(&self) -> Vec<(String, String)> {
        self.cargo_calls()
            .into_iter()
            .zip(self.cargo_subjects())
            .filter(|(call, _)| call.starts_with("nextest run --offline -p kokewm --features e2e"))
            .collect()
    }

    /// The third stage's compositor and C# build each e2e run (nextest of the kokewm package)
    /// of the stand-in `cargo` was given, after a space.
    fn e2e_tier3_bins(&self) -> Vec<String> {
        self.e2e_older_bins("cargo-tier3")
    }

    /// The fourth stage's compositor and C# build each e2e run of the stand-in `cargo` was
    /// given, after a space.
    fn e2e_tier4_bins(&self) -> Vec<String> {
        self.e2e_older_bins("cargo-tier4")
    }

    /// An older stage's compositor and C# build each e2e run of the stand-in `cargo` was given,
    /// as its notes `notes` hold them.
    fn e2e_older_bins(&self, notes: &str) -> Vec<String> {
        let bins = fs::read_to_string(self.artifacts.path(notes)).unwrap_or_default();
        self.cargo_calls()
            .into_iter()
            .zip(bins.lines().map(str::to_owned))
            .filter(|(call, _)| call.starts_with("nextest run --offline -p kokewm --features e2e"))
            .map(|(_, bin)| bin)
            .collect()
    }

    /// Puts stand-ins for the subjects' build scripts (`scripts/tier2-subject.sh`,
    /// `scripts/tier3-subject.sh` and `scripts/tier4-subject.sh`) in the repository, each
    /// noting its builds in `tier2-calls`, `tier3-calls` and `tier4-calls` (the real ones build
    /// old trees). The third and fourth stages' answer `--out` (building nothing) with
    /// [`Self::older_subject`], as the real ones name their commit's build.
    fn stand_in_subjects(&self) {
        for (stage, script) in [(2, TIER2_SUBJECT), (3, TIER3_SUBJECT), (4, TIER4_SUBJECT)] {
            let out = match stage {
                2 => String::new(),
                _ => format!(
                    "[ \"$1\" = --out ] && {{ echo '{}'; exit 0; }}\n",
                    self.older_subject(stage).display()
                ),
            };
            write_executable(
                &self.root.join(script),
                &format!(
                    "#!/bin/sh\n{out}printf '%s\\n' \"$*\" >>'{}'\n",
                    self.artifacts.path(&format!("tier{stage}-calls")).display()
                ),
            );
        }
    }

    /// The directory of the build of `stage`'s subject (3 or 4) the stand-in names
    /// (`--out`).
    fn older_subject(&self, stage: u8) -> PathBuf {
        self.root
            .join(format!("target/e2e-tier{stage}-subject/stand-in-commit"))
    }

    /// The calls of the stand-in build script of `stage`'s subject (2, 3 or 4), one per line.
    fn subject_built(&self, stage: u8) -> String {
        fs::read_to_string(self.artifacts.path(&format!("tier{stage}-calls"))).unwrap_or_default()
    }

    /// The calls of the stand-in `cargo`, one per line.
    fn cargo_calls(&self) -> Vec<String> {
        fs::read_to_string(self.artifacts.path("cargo-calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// Bash's view of `snippet` run after sourcing `script` in `dir`: standard output.
fn sourced_in(dir: &Path, script: &str, snippet: &str, env: &[(&str, &str)]) -> Output {
    output(
        Command::new("bash")
            .arg("-c")
            .arg(format!("source {script} || exit 99\n{snippet}"))
            .envs(env.iter().copied())
            .current_dir(dir),
    )
}

/// B10-06: the gates run with a runtime directory of their own, `target/gate-run` (0700,
/// neither `target/` itself nor a parent of the e2e's `target/e2e-rt`), and a session and a
/// system bus address in it on which nobody listens; no display reaches them. HOME stays (the
/// offline gates read rustup's proxy, `~/.cargo` and `~/.nuget/packages`; B10-UD3).
#[test]
fn the_gates_run_with_a_runtime_dir_and_buses_of_their_own() {
    let artifacts = Artifacts::new("gate_env");
    let root = artifacts.path("repo");
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::copy(workspace().join(GATE_ENV), root.join(GATE_ENV)).unwrap();
    let root = root.canonicalize().unwrap();
    // A run before left the directory open to others and a socket where the bus would be.
    let run = root.join("target/gate-run");
    fs::create_dir_all(&run).unwrap();
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    let stale = ["bus", "system-bus"].map(|bus| {
        // Bound where its path is short: a worktree's may leave no room for the gates' own.
        let short = artifacts.path("s");
        let listener = std::os::unix::net::UnixListener::bind(&short).unwrap();
        fs::rename(&short, run.join(bus)).unwrap();
        listener
    });

    let out = sourced_in(
        &root,
        GATE_ENV,
        "env",
        &[
            ("WAYLAND_DISPLAY", "wayland-1"),
            ("WAYLAND_SOCKET", "3"),
            ("DISPLAY", ":0"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            (
                "DBUS_SYSTEM_BUS_ADDRESS",
                "unix:path=/run/dbus/system_bus_socket",
            ),
            ("HOME", "/home/someone"),
        ],
    );
    drop(stale);

    assert!(out.status.success(), "{out:?}");
    let env = String::from_utf8(out.stdout).unwrap();
    let var = |name: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")))
            .map(str::to_owned)
    };
    assert_eq!(var("XDG_RUNTIME_DIR"), Some(run.display().to_string()));
    assert_eq!(
        var("DBUS_SESSION_BUS_ADDRESS"),
        Some(format!("unix:path={}/bus", run.display()))
    );
    assert_eq!(
        var("DBUS_SYSTEM_BUS_ADDRESS"),
        Some(format!("unix:path={}/system-bus", run.display()))
    );
    for gone in ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"] {
        assert_eq!(var(gone), None, "{gone}");
    }
    assert_eq!(var("HOME").as_deref(), Some("/home/someone"));
    let mode = fs::metadata(&run).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    for bus in ["bus", "system-bus"] {
        assert!(
            !run.join(bus).exists(),
            "nobody listens where the gates' {bus} would be"
        );
    }
    assert!(!root.join("target/e2e-rt").starts_with(&run));
}

/// Codex's C4-01: the gate environment takes `target/gate-run` only as a directory of its
/// own, and its `bus` only as a socket. A symlink at either, or another kind of file there,
/// is refused before anything is created, changed or removed, saying why: nothing it points
/// at is made, opened to others or removed.
#[test]
fn the_gate_env_refuses_a_symlinked_runtime_dir_or_bus() {
    let artifacts = Artifacts::new("gate_env_symlinks");
    let elsewhere = artifacts.path("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o755)).unwrap();
    let kept = elsewhere.join("bus");
    fs::write(&kept, "the user's").unwrap();
    // The gate's runtime directory (its parent made by the case), and how to place what is
    // refused there.
    type Case = (&'static str, fn(&Path, &Path));
    let cases: [Case; 5] = [
        ("gate-run a symlink", |run, elsewhere| {
            std::os::unix::fs::symlink(elsewhere, run).unwrap();
        }),
        ("gate-run a file", |run, _| fs::write(run, "").unwrap()),
        ("bus a symlink", |run, elsewhere| {
            fs::create_dir_all(run).unwrap();
            std::os::unix::fs::symlink(elsewhere.join("bus"), run.join("bus")).unwrap();
        }),
        ("bus a directory", |run, _| {
            fs::create_dir_all(run.join("bus")).unwrap();
        }),
        ("system-bus a symlink", |run, elsewhere| {
            fs::create_dir_all(run).unwrap();
            std::os::unix::fs::symlink(elsewhere.join("bus"), run.join("system-bus")).unwrap();
        }),
    ];
    for (i, (name, place)) in cases.into_iter().enumerate() {
        let root = artifacts.path(&format!("repo-{i}"));
        fs::create_dir_all(root.join("scripts")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::copy(workspace().join(GATE_ENV), root.join(GATE_ENV)).unwrap();
        let run = root.join("target/gate-run");
        place(&run, &elsewhere);

        let out = sourced_in(&root, GATE_ENV, "echo sourced", &[]);

        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(99), "{name}: {out:?}");
        assert!(
            said.contains("gate-env: refuses") && said.contains("target/gate-run"),
            "{name}: {said}"
        );
        let mode = fs::metadata(&elsewhere).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "{name}");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "the user's", "{name}");
    }
}

/// B10-06: each gate sources the gate environment on the line right after its memory cap,
/// before it builds or runs anything (check-gpu.sh: before the e2e subject's build and
/// `tty-run.sh --build-id`).
#[test]
fn each_gate_sets_the_gate_env_right_after_its_memory_cap() {
    for gate in GATES {
        let text = fs::read_to_string(workspace().join(gate)).unwrap();
        let mut code = text
            .lines()
            .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty());
        let cap = code
            .position(|l| l.contains("KOKEWM_CAPPED") && l.contains("exec scripts/capped.sh"))
            .unwrap_or_else(|| panic!("{gate} has no memory cap"));
        assert!(cap > 0, "{gate}");
        assert_eq!(
            code.next(),
            Some("source scripts/gate-env.sh"),
            "{gate}: the line after the memory cap"
        );
    }
}

/// 3 の 42: while `target/locks/no-gpu` is there (the user's VR, a stream or a call), the
/// GPU tests and the e2e do not start: check-gpu.sh says why and exits with 75 (EX_TEMPFAIL)
/// before it builds anything.
#[test]
fn check_gpu_does_not_start_while_no_gpu_is_there() {
    let repo = GateRepo::new("gate_no_gpu", &CHECK_GPU_FILES);
    fs::create_dir_all(repo.root.join("target/locks")).unwrap();
    fs::write(repo.root.join("target/locks/no-gpu"), "").unwrap();

    let refused = repo.check_gpu(&["-p", "koke-gpu"]);

    let said = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(75), "{refused:?}");
    assert!(said.contains("target/locks/no-gpu"), "{said}");
    assert_eq!(repo.cargo_calls(), Vec::<String>::new());

    fs::remove_file(repo.root.join("target/locks/no-gpu")).unwrap();
    let ran = repo.check_gpu(&["-p", "koke-gpu"]);
    assert!(ran.status.success(), "{ran:?}");
    let calls = repo.cargo_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].starts_with("nextest run --offline -p koke-gpu --features koke-gpu/gpu-tests"),
        "{calls:?}"
    );
}

/// AU-T-5: no test a gate of Rust runs writes its golden in place of comparing it.
/// `KOKE_REGEN=1` and `KOKE_UI_BLESS=1`, the goldens' writers for one test run by hand, left in
/// the caller's environment reach no cargo run of `check.sh` or `check-gpu.sh`. (`check-cs.sh`
/// reads `KOKE_REGEN=1` itself: protoc's C# code and the C# fixtures, written by hand.)
#[test]
fn the_gates_run_no_golden_writer() {
    let mut files = CHECK_GPU_FILES.to_vec();
    files.push("scripts/check.sh");
    let repo = GateRepo::new("gate_golden_writers", &files);
    let writers = [("KOKE_REGEN", "1"), ("KOKE_UI_BLESS", "1")];
    for (gate, args) in [
        ("scripts/check.sh", &[][..]),
        ("scripts/check-gpu.sh", &["-p", "koke-gpu"][..]),
    ] {
        repo.forget_calls();
        // check.sh stops at its first script past cargo's runs (test-smithay.sh is not
        // copied): the runs before it are what this test reads.
        let _ = repo.gate(gate, args, &writers);
        let given = fs::read_to_string(repo.artifacts.path("cargo-writers")).unwrap_or_default();
        assert!(!repo.cargo_calls().is_empty(), "{gate} ran cargo");
        assert!(
            given.lines().all(|l| l == " "),
            "{gate} gave cargo the goldens' writers: {given:?}"
        );
    }
}

/// The names of a tier of `scripts/e2e-tiers.sh` (`E2E_SMOKE`, `E2E_FULL`,
/// `E2E_FULL_IGNORED`, `E2E_S9_GATE` or `GPU_FULL_IGNORED`).
pub(crate) fn tier(name: &str) -> Vec<String> {
    let out = sourced_in(
        &workspace(),
        TIERS,
        &format!("printf '%s\\n' \"${{{name}[@]}}\""),
        &[],
    );
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The nextest filterset of the tests `names`.
fn filterset(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("test(={n})"))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// 3 の 43: `--tier smoke` runs only the smoke tier's e2e; `--tier full` builds the second,
/// third and fourth stages' compositors (`scripts/tier2-subject.sh`,
/// `scripts/tier3-subject.sh` and `scripts/tier4-subject.sh`, here stand-ins that note their
/// calls) and runs every e2e test that is not ignored, then the ignored heavy ones of the full
/// tier; without a tier, every e2e test that is not ignored, as before. Every e2e run is told
/// where the third stage's compositor and its C# build (the launcher of the user's own policy)
/// are (`KOKEWM_E2E_TIER3_BIN` and `KOKEWM_E2E_TIER3_CS`: in the directory that
/// `scripts/tier3-subject.sh --out` names, its commit's in the main checkout's
/// `target/e2e-tier3-subject`, which every worktree shares; M8 R's C9-6), and the fourth
/// stage's (`KOKEWM_E2E_TIER4_BIN` and `KOKEWM_E2E_TIER4_CS`: `scripts/tier4-subject.sh
/// --out`'s; m8-plan chapter 5's F, J-8453). The GPU tests run whole either way.
#[test]
fn check_gpu_runs_the_e2e_by_tier() {
    let repo = GateRepo::new("gate_e2e_tiers", &CHECK_GPU_FILES);
    repo.stand_in_subjects();
    let tier2_built = || repo.subject_built(2);
    let tier3_built = || repo.subject_built(3);
    let tier4_built = || repo.subject_built(4);
    let older_bin = |stage: u8| {
        let subject = repo.older_subject(stage);
        format!(
            "{} {}",
            subject.join("debug/kokewm").display(),
            subject.join("cs").display()
        )
    };
    let tier3_bin = older_bin(3);
    let tier4_bin = older_bin(4);
    let e2e = |calls: &[String]| -> Vec<String> {
        calls
            .iter()
            .filter(|c| c.starts_with("nextest run --offline -p kokewm --features e2e"))
            .cloned()
            .collect()
    };
    let smoke = filterset(&tier("E2E_SMOKE"));
    let heavy = filterset(&tier("E2E_FULL_IGNORED"));
    let s9_gate = filterset(&tier("E2E_S9_GATE"));

    let out = repo.check_gpu(&["--tier", "smoke", "-p", "kokewm"]);
    assert!(out.status.success(), "{out:?}");
    let calls = repo.cargo_calls();
    assert_eq!(
        e2e(&calls),
        [format!(
            "nextest run --offline -p kokewm --features e2e -E {smoke}"
        )],
        "{calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("build --offline --locked -p kokewm")),
        "{calls:#?}"
    );
    assert_eq!(
        tier2_built(),
        "",
        "the smoke needs no compositor of the second stage"
    );
    assert_eq!(tier3_built(), "", "nor of the third");
    assert_eq!(tier4_built(), "", "nor of the fourth");
    assert_eq!(repo.e2e_tier3_bins(), std::slice::from_ref(&tier3_bin));
    assert_eq!(repo.e2e_tier4_bins(), std::slice::from_ref(&tier4_bin));

    repo.forget_calls();
    let out = repo.check_gpu(&["--tier", "full", "-p", "kokewm"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        e2e(&repo.cargo_calls()),
        [
            "nextest run --offline -p kokewm --features e2e".to_owned(),
            format!("nextest run --offline -p kokewm --features e2e --run-ignored only -E {heavy}"),
        ]
    );
    assert_eq!(tier2_built(), "\n", "the full tier builds it once");
    assert_eq!(tier3_built(), "\n", "and the third stage's once");
    assert_eq!(tier4_built(), "\n", "and the fourth stage's once");
    assert_eq!(
        repo.e2e_tier3_bins(),
        [tier3_bin.clone(), tier3_bin.clone()]
    );
    assert_eq!(
        repo.e2e_tier4_bins(),
        [tier4_bin.clone(), tier4_bin.clone()]
    );

    // S9's gate (m5a-plan 7.0): the full tier, then the scheduler's headless A/B.
    repo.forget_calls();
    let out = repo.check_gpu(&["--tier", "s9", "-p", "kokewm"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        e2e(&repo.cargo_calls()),
        [
            "nextest run --offline -p kokewm --features e2e".to_owned(),
            format!("nextest run --offline -p kokewm --features e2e --run-ignored only -E {heavy}"),
            format!(
                "nextest run --offline -p kokewm --features e2e --run-ignored only -E {s9_gate}"
            ),
        ]
    );
    assert_eq!(
        tier2_built(),
        "\n\n",
        "the S9 gate builds it as the full tier"
    );
    assert_eq!(tier3_built(), "\n\n", "and the third stage's");
    assert_eq!(tier4_built(), "\n\n", "and the fourth stage's");
    // The A/B judges the session build (m5a-plan 6.3, J-2199): its own subject, built with
    // the session profile; the rest run the debug subject.
    let calls = repo.cargo_calls();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("build --offline --locked --profile session -p kokewm")),
        "{calls:#?}"
    );
    let subjects: Vec<String> = repo.e2e_runs().into_iter().map(|(_, s)| s).collect();
    assert_eq!(
        subjects,
        [
            "e2e-subject/debug/kokewm",
            "e2e-subject/debug/kokewm",
            "e2e-subject/session/kokewm"
        ],
        "{calls:#?}"
    );

    repo.forget_calls();
    let out = repo.check_gpu(&["-p", "kokewm"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        e2e(&repo.cargo_calls()),
        ["nextest run --offline -p kokewm --features e2e".to_owned()]
    );
    assert_eq!(tier2_built(), "\n\n", "nor a run without a tier");
    assert_eq!(tier3_built(), "\n\n", "nor the third stage's");
    assert_eq!(tier4_built(), "\n\n", "nor the fourth stage's");
    assert_eq!(repo.e2e_tier3_bins(), [tier3_bin]);
    assert_eq!(repo.e2e_tier4_bins(), [tier4_bin]);

    let wrong = repo.check_gpu(&["--tier", "everything", "-p", "kokewm"]);
    assert_eq!(wrong.status.code(), Some(2), "{wrong:?}");
}

/// m5b-plan E3: the full tier (and S9's gate) runs kokewm-core's heavy GPU measurements
/// (`GPU_FULL_IGNORED`) alone after the GPU tests, when kokewm-core's GPU tests are
/// selected; the smoke and a run without a tier do not, nor a full tier of the e2e alone.
#[test]
fn check_gpu_runs_the_heavy_gpu_measurements_in_the_full_tier() {
    let repo = GateRepo::new("gate_gpu_full_ignored", &CHECK_GPU_FILES);
    repo.stand_in_subjects();
    let heavy = filterset(&tier("GPU_FULL_IGNORED"));
    let measurement = format!(
        "nextest run --offline -p kokewm-core --features kokewm-core/gpu-tests --run-ignored \
         only -E {heavy}"
    );
    let gpu = |calls: &[String]| -> Vec<String> {
        calls
            .iter()
            .filter(|c| c.starts_with("nextest run --offline -p ") && !c.contains("-p kokewm "))
            .cloned()
            .collect()
    };
    for (tier_args, measured) in [
        (&["--tier", "full"][..], true),
        (&["--tier", "s9"][..], true),
        (&["--tier", "smoke"][..], false),
        (&[][..], false),
    ] {
        repo.forget_calls();
        let mut args = tier_args.to_vec();
        args.extend(["-p", "koke-render", "-p", "kokewm-core"]);
        let out = repo.check_gpu(&args);
        assert!(out.status.success(), "{out:?}");
        let mut expected = vec![
            "nextest run --offline -p koke-render -p kokewm-core --features \
             koke-render/gpu-tests,kokewm-core/gpu-tests"
                .to_owned(),
        ];
        if measured {
            expected.push(measurement.clone());
        }
        assert_eq!(gpu(&repo.cargo_calls()), expected, "{tier_args:?}");
    }
    repo.forget_calls();
    let out = repo.check_gpu(&["--tier", "full", "-p", "koke-render"]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        !repo
            .cargo_calls()
            .iter()
            .any(|c| c.contains("--run-ignored")),
        "{:#?}",
        repo.cargo_calls()
    );
}

/// The full tier's heavy GPU measurements name tests of kokewm-core's library that exist
/// and are #[ignore]d.
#[test]
fn the_heavy_gpu_measurements_are_ignored_tests_that_exist() {
    let names = tier("GPU_FULL_IGNORED");
    assert!(!names.is_empty());
    for name in names {
        let (module, function) = name
            .rsplit_once("::")
            .unwrap_or_else(|| panic!("{name} is not a path"));
        let base = workspace()
            .join("crates/kokewm-core/src")
            .join(module.replace("::", "/"));
        let path = [base.with_extension("rs"), base.join("mod.rs")]
            .into_iter()
            .find(|p| p.exists())
            .unwrap_or_else(|| panic!("{name}: no module file at {}", base.display()));
        let text = fs::read_to_string(&path).unwrap();
        let at = text
            .find(&format!("\nfn {function}()"))
            .unwrap_or_else(|| panic!("{name}: no such test in {}", path.display()));
        let attributes: Vec<&str> = text[..at]
            .lines()
            .rev()
            .take_while(|l| l.starts_with("#[") || l.starts_with(' ') || l.starts_with("//"))
            .collect();
        assert!(
            attributes.iter().any(|l| l.starts_with("#[test]")),
            "{name} is no test"
        );
        assert!(
            attributes.iter().any(|l| l.starts_with("#[ignore")),
            "{name} is not ignored"
        );
    }
}

/// m5b-plan E1: the WSI test client, kokewm-core's example on libwayland, is built (in a
/// target directory of its own) for the runs of ext_wsi's e2e: the full tier's and S9's, and
/// a run that names them; not for the smoke, nor for a run of the other e2e.
#[test]
fn check_gpu_builds_the_wsi_client_for_the_runs_of_its_e2e() {
    let repo = GateRepo::new("gate_wsi_client", &CHECK_GPU_FILES);
    repo.stand_in_subjects();
    let build =
        "build --offline --locked -p kokewm-core --example wsi_client --features wsi-client";
    let named = "test(=ext_wsi::ext_wsi_hdr10_pattern)";
    for (args, built) in [
        (vec!["--tier", "smoke", "-p", "kokewm"], false),
        (vec!["-p", "kokewm"], false),
        (vec!["--tier", "full", "-p", "kokewm"], true),
        (vec!["--tier", "s9", "-p", "kokewm"], true),
        (
            vec!["-p", "kokewm", "--run-ignored", "only", "-E", named],
            true,
        ),
        (vec!["-p", "koke-gpu"], false),
    ] {
        repo.forget_calls();
        let out = repo.check_gpu(&args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let calls = repo.cargo_calls();
        let builds = calls.iter().filter(|c| *c == build).count();
        assert_eq!(builds, usize::from(built), "{args:?}: {calls:#?}");
    }
}

/// CP-M6-R's audit (J-5347): S11's test client, kokewm-core's example `shell_client`, is built
/// (in a target directory of its own) for every run of the e2e that runs the tests not
/// ignored, among them its SIGTERM e2e; not for the smoke, nor for a run of the ignored tests
/// alone (the session subject's A/B), nor for the GPU tests.
#[test]
fn check_gpu_builds_the_shell_client_for_the_runs_of_its_e2e() {
    let repo = GateRepo::new("gate_shell_client", &CHECK_GPU_FILES);
    repo.stand_in_subjects();
    let build =
        "build --offline --locked -p kokewm-core --example shell_client --features shell-client";
    let ab = "test(=headless_scheduler::headless_scheduler_ab)";
    for (args, built) in [
        (vec!["--tier", "smoke", "-p", "kokewm"], false),
        (vec!["-p", "kokewm"], true),
        (vec!["--tier", "full", "-p", "kokewm"], true),
        (vec!["--tier", "s9", "-p", "kokewm"], true),
        (
            vec!["-p", "kokewm", "--run-ignored", "only", "-E", ab],
            false,
        ),
        (vec!["-p", "kokewm", "--run-ignored=only", "-E", ab], false),
        (vec!["-p", "koke-gpu"], false),
    ] {
        repo.forget_calls();
        let out = repo.check_gpu(&args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let calls = repo.cargo_calls();
        let builds = calls.iter().filter(|c| *c == build).count();
        assert_eq!(builds, usize::from(built), "{args:?}: {calls:#?}");
    }
}

/// `--session-subject` runs the e2e on a subject built with the session profile alone (the
/// scheduler's A/B run by itself, m5a-plan 6.3: J-2199), with the kokectl its e2e of
/// `kokectl events` runs (m6-plan I3; judgment-log J-4396); without it no session build is
/// made.
#[test]
fn check_gpu_runs_the_e2e_on_a_session_subject_when_asked() {
    let repo = GateRepo::new("gate_e2e_session_subject", &CHECK_GPU_FILES);
    repo.stand_in_subjects();
    let ab = "test(=headless_scheduler::headless_scheduler_ab)";
    let out = repo.check_gpu(&[
        "--session-subject",
        "-p",
        "kokewm",
        "--run-ignored",
        "only",
        "-E",
        ab,
    ]);
    assert!(out.status.success(), "{out:?}");
    let calls = repo.cargo_calls();
    let builds: Vec<&String> = calls.iter().filter(|c| c.starts_with("build ")).collect();
    assert_eq!(
        builds,
        [
            "build --offline --locked -p kokectl",
            "build --offline --locked --profile session -p kokewm"
        ],
        "{calls:#?}"
    );
    assert_eq!(
        repo.e2e_runs(),
        [(
            format!("nextest run --offline -p kokewm --features e2e --run-ignored only -E {ab}"),
            "e2e-subject/session/kokewm".to_owned()
        )]
    );

    repo.forget_calls();
    let out = repo.check_gpu(&["-p", "kokewm"]);
    assert!(out.status.success(), "{out:?}");
    let calls = repo.cargo_calls();
    assert!(
        !calls.iter().any(|c| c.contains("--profile session")),
        "{calls:#?}"
    );
    assert_eq!(
        repo.e2e_runs(),
        [(
            "nextest run --offline -p kokewm --features e2e".to_owned(),
            "e2e-subject/debug/kokewm".to_owned()
        )]
    );
}

/// A flag given without its value is a usage error that names the flag (not bash's error
/// for an unset `$2`), and nothing runs.
#[test]
fn check_gpu_refuses_a_flag_without_its_value() {
    let repo = GateRepo::new("gate_flag_without_value", &CHECK_GPU_FILES);
    for flag in ["--tier", "-p", "--package"] {
        let out = repo.check_gpu(&[flag]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{flag}: {out:?}");
        assert!(
            stderr.contains(&format!("check-gpu: {flag} needs a value")),
            "{flag}: {stderr}"
        );
    }
    assert_eq!(repo.cargo_calls(), Vec::<String>::new());
}

/// `--all-features` would build the GPU hang tool's example (its required feature among
/// them) without naming it: check-gpu.sh refuses it before anything is built.
#[test]
fn check_gpu_refuses_all_features() {
    let repo = GateRepo::new("gate_all_features", &CHECK_GPU_FILES);
    for args in [
        vec!["--all-features"],
        vec!["-p", "koke-render", "--all-features"],
    ] {
        let out = repo.check_gpu(&args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(said.contains("--all-features"), "{args:?}: {said}");
    }
    assert_eq!(repo.cargo_calls(), Vec::<String>::new());
}

/// The tiers name e2e tests that exist: each smoke test runs by default (not ignored), as
/// does each test the plans name for the full tier, and each heavy test the full tier adds
/// is ignored (the default run leaves it out for its length), as is each test S9's gate adds
/// (the scheduler's headless A/B). No test is in two tiers.
#[test]
fn the_tiers_name_e2e_tests_that_exist() {
    let smoke = tier("E2E_SMOKE");
    let full = tier("E2E_FULL");
    let heavy = tier("E2E_FULL_IGNORED");
    let s9_gate = tier("E2E_S9_GATE");
    assert!(!smoke.is_empty() && !full.is_empty() && !heavy.is_empty());
    assert_eq!(s9_gate, ["headless_scheduler::headless_scheduler_ab"]);
    let mut all: Vec<&String> = smoke
        .iter()
        .chain(&full)
        .chain(&heavy)
        .chain(&s9_gate)
        .collect();
    all.sort();
    let named = all.len();
    all.dedup();
    assert_eq!(all.len(), named, "a test in two tiers");
    for (names, ignored) in [
        (&smoke, false),
        (&full, false),
        (&heavy, true),
        (&s9_gate, true),
    ] {
        for name in names {
            let (module, function) = name
                .split_once("::")
                .unwrap_or_else(|| panic!("{name} is not module::test"));
            let path = workspace().join(format!("crates/kokewm/tests/e2e/{module}.rs"));
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{name}: {}: {e}", path.display()));
            let at = text
                .find(&format!("\nfn {function}()"))
                .unwrap_or_else(|| panic!("{name}: no such test in {}", path.display()));
            let attributes: Vec<&str> = text[..at]
                .lines()
                .rev()
                .take_while(|l| l.starts_with("#[") || l.starts_with(' ') || l.starts_with("//"))
                .collect();
            assert!(
                attributes.iter().any(|l| l.starts_with("#[test]")),
                "{name} is no test"
            );
            assert_eq!(
                attributes.iter().any(|l| l.starts_with("#[ignore")),
                ignored,
                "{name}"
            );
        }
    }
}

/// What the gates take for the name of the S7 acceptance run's GPU hang tool (m3-plan 7.2):
/// the tool itself and its feature, in any case.
const HANG_TOOL_NAMES: [&str; 4] = ["s7-hang", "s7_hang", "S7-HANG", "koke-render/s7-hang"];

/// Whether `name` is named like the GPU hang tool, as the gates match it (`s7[-_]hang`, in any
/// case).
fn named_like_the_hang_tool(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["s7-hang", "s7_hang"].iter().any(|n| name.contains(n))
}

/// m3-plan 7.2 and 6.4: no gate runs the S7 GPU hang tool. Any argument that names it, the
/// tool or its feature, in any case, makes `check-gpu.sh` and `check.sh` exit with 2 before
/// cargo runs, saying why.
#[test]
fn check_gpu_refuses_the_hang_tool_by_name() {
    let repo = GateRepo::new("gate_hang_tool_by_name", &CHECK_GPU_FILES);
    let refused = |out: &Output, what: &str| {
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{what}: {out:?}");
        assert!(
            said.contains("s7-hang") && said.contains("refuse"),
            "{what}: {said}"
        );
    };
    for name in HANG_TOOL_NAMES {
        for args in [
            vec!["-p", "koke-render", "--features", name],
            vec!["-p", "koke-render", "--example", name],
            vec![
                "--tier",
                "smoke",
                "-p",
                "kokewm",
                "-E",
                &format!("test(/{name}/)"),
            ],
            vec![name],
        ] {
            refused(&repo.check_gpu(&args), &format!("check-gpu.sh {args:?}"));
        }
    }
    assert_eq!(repo.cargo_calls(), Vec::<String>::new());

    let check = GateRepo::new("gate_hang_tool_by_name_check", &["scripts/check.sh"]);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![check.bin.clone()];
    paths.extend(std::env::split_paths(&path));
    for name in HANG_TOOL_NAMES {
        let out = output(
            Command::new(check.root.join("scripts/check.sh"))
                .arg(name)
                .env("KOKEWM_CAPPED", "test")
                .env("PATH", std::env::join_paths(&paths).unwrap())
                .current_dir(&check.root),
        );
        refused(&out, &format!("check.sh {name}"));
    }
    assert_eq!(check.cargo_calls(), Vec::<String>::new());
}

/// Codex's C4-09: `check.sh` takes no arguments. Any argument (`--all-features`, which would
/// build the GPU hang tool's example without naming it, a package, a test filter) is a usage
/// error: it exits with 2 before cargo runs, naming the argument, instead of running the
/// whole gate as if it had not been given.
#[test]
fn check_refuses_any_argument() {
    let check = GateRepo::new("gate_check_arguments", &["scripts/check.sh"]);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![check.bin.clone()];
    paths.extend(std::env::split_paths(&path));
    for args in [
        vec!["--all-features"],
        vec!["-p", "koke-render"],
        vec!["nested_"],
        vec![""],
    ] {
        let out = output(
            Command::new(check.root.join("scripts/check.sh"))
                .args(&args)
                .env("KOKEWM_CAPPED", "test")
                .env("PATH", std::env::join_paths(&paths).unwrap())
                .current_dir(&check.root),
        );
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(
            said.contains("usage: scripts/check.sh") && said.contains(&format!("'{}'", args[0])),
            "{args:?}: {said}"
        );
    }
    assert_eq!(check.cargo_calls(), Vec::<String>::new());
}

/// The scripts that build the older stages' compositors take no arguments (but `--out` for
/// the third and fourth stages', which builds nothing): another is a usage error that names
/// it, before anything is exported or built.
#[test]
fn the_subject_scripts_refuse_any_argument() {
    let subjects = [TIER2_SUBJECT, TIER3_SUBJECT, TIER4_SUBJECT];
    let repo = GateRepo::new("gate_subject_arguments", &subjects);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![repo.bin.clone()];
    paths.extend(std::env::split_paths(&path));
    for script in subjects {
        let out = output(
            Command::new(repo.root.join(script))
                .arg("--release")
                .env("PATH", std::env::join_paths(&paths).unwrap())
                .current_dir(&repo.root),
        );
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{script}: {out:?}");
        assert!(
            said.contains(&format!("usage: {script}")) && said.contains("'--release'"),
            "{script}: {said}"
        );
    }
    assert_eq!(repo.cargo_calls(), Vec::<String>::new());
    assert!(!repo.root.join("target").exists(), "nothing exported");
}

/// No test is named like the GPU hang tool, so that no filter that selects tests by that name
/// can reach it and a test named so could not be run through the gates: neither the e2e
/// tiers' names nor any `#[test]` function under `crates/`, nor a file that holds tests.
#[test]
fn no_test_is_named_like_the_hang_tool() {
    let mut named = Vec::new();
    for tier_name in [
        "E2E_SMOKE",
        "E2E_FULL",
        "E2E_FULL_IGNORED",
        "E2E_S9_GATE",
        "GPU_FULL_IGNORED",
    ] {
        named.extend(
            tier(tier_name)
                .into_iter()
                .filter(|n| named_like_the_hang_tool(n)),
        );
    }
    let mut files = Vec::new();
    rust_files(&workspace().join("crates"), &mut files);
    assert!(
        files.len() > 100,
        "the walk found the sources: {}",
        files.len()
    );
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let tests = test_names(&text);
        if tests.is_empty() {
            continue;
        }
        let relative = file
            .strip_prefix(workspace())
            .unwrap_or(&file)
            .display()
            .to_string();
        if named_like_the_hang_tool(&relative) {
            named.push(relative.clone());
        }
        named.extend(
            tests
                .into_iter()
                .filter(|t| named_like_the_hang_tool(t))
                .map(|t| format!("{relative}: {t}")),
        );
    }
    assert_eq!(named, Vec::<String>::new());
    assert!(named_like_the_hang_tool("tests::an_S7_Hang_run"));
    assert!(!named_like_the_hang_tool(
        "the_bounded_loop_shader_ends_by_itself"
    ));
}

/// The `.rs` files under `dir`, `target` directories left out.
fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target") {
                rust_files(&path, files);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
}

/// The names of the functions of `text` marked `#[test]`, with any attributes or comments
/// between the mark and the function.
fn test_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut marked = false;
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("#[test]") {
            marked = true;
        } else if marked && let Some(rest) = line.strip_prefix("fn ") {
            let name = rest.split(['(', '<']).next().unwrap_or(rest).trim();
            names.push(name.to_owned());
            marked = false;
        }
    }
    names
}
