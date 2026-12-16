// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/effects-run.sh` without a run (m4-plan 2.1 の 5; V8's preparation): its dry run
//! prints the pre-checks and the commands of the 3-output load and the soak and writes
//! nothing; a run without the user's approval and wrong arguments are refused; the tests it
//! runs exist, are ignored and are in no tier of `scripts/e2e-tiers.sh` (no gate runs them).
//! A run that is stopped (CP-M4-4's R5-4) runs in a git repository of its own, with stand-ins
//! for the GPU run, the desktop's fingerprint and systemd: nothing here reaches the GPU, the
//! user's desktop or the user's systemd.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::gate_scripts::tier;

const SCRIPT: &str = "scripts/effects-run.sh";
const TESTS: [&str; 2] = [
    "headless_effects::headless_effects_budget_3out",
    "headless_effects::headless_effects_soak",
];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(args: &[&str]) -> Output {
    let nowhere = workspace().join("target/e2e-artifacts/effects_run_script/no-runtime");
    Command::new(workspace().join(SCRIPT))
        .args(args)
        .current_dir(workspace())
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("DISPLAY")
        .env("XDG_RUNTIME_DIR", &nowhere)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", nowhere.join("bus").display()),
        )
        .stdin(Stdio::null())
        .output()
        .expect("the script runs")
}

/// The runs' records in the main checkout's target/ (none is made by a dry run).
fn records() -> Vec<PathBuf> {
    let common = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(workspace())
        .output()
        .expect("git");
    let common = String::from_utf8(common.stdout).expect("a UTF-8 path");
    let dir = Path::new(common.trim()).join("../target/effects-runs");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map(|d| d.map(|e| e.expect("an entry").path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

#[test]
fn the_dry_runs_print_the_runs_and_write_nothing() {
    let before = records();
    for (args, test, env) in [
        (
            ["--dry-run", "load", "--secs", "30"],
            TESTS[0],
            "KOKEWM_EFFECTS_LOAD_SECS=30",
        ),
        (
            ["--dry-run", "soak", "--hours", "8"],
            TESTS[1],
            "KOKEWM_EFFECTS_SOAK_HOURS=8",
        ),
    ] {
        let out = run(&args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{args:?}: {out:?}");
        // The test's artifacts go into the run's record (CP-M5a-1 C1-1).
        assert!(
            stdout.contains(&format!("{env} KOKEWM_E2E_ARTIFACTS_ROOT=/"))
                && stdout.contains("/target/effects-runs/")
                && stdout.contains(&format!(
                    "-XXXXXXXX/e2e-artifacts scripts/check-gpu.sh -p kokewm --run-ignored only -E \
                 test(={test})"
                )),
            "{stdout}"
        );
        assert!(
            stdout.contains("desktop-fingerprint.sh --compare"),
            "{stdout}"
        );
        assert!(
            stdout.contains("dry run: nothing started, nothing written"),
            "{stdout}"
        );
    }
    assert_eq!(records(), before, "a dry run keeps no record");
}

/// The full e2e of S8's gate (m4-plan 7.0) goes through the same script: the full tier of
/// `scripts/check-gpu.sh`, a standing gate (m3-plan 3 の 43) that needs no `--approved`.
/// Every record keeps the build ID it ran on, the packages held back for S8 (12 の 17) and how
/// it ended, which `tty-run.sh`'s S8 pre-checks read.
#[test]
fn the_full_e2e_runs_through_it_and_every_record_names_its_build() {
    let before = records();
    for (args, command) in [
        (
            &["--dry-run", "e2e"][..],
            "scripts/check-gpu.sh --tier full",
        ),
        (
            &["--dry-run", "load", "--approved"],
            "scripts/check-gpu.sh -p kokewm --run-ignored only",
        ),
    ] {
        let out = run(args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{args:?}: {out:?}");
        for said in [
            command,
            "scripts/tty-run.sh --build-id >",
            "/build-id",
            "scripts/tty-run.sh --held-packages >",
            "/held-packages.txt",
            "/result",
        ] {
            assert!(stdout.contains(said), "{args:?}: {said} in {stdout}");
        }
    }
    assert_eq!(records(), before, "a dry run keeps no record");
    for args in [
        &["--dry-run", "e2e", "--hours", "2"][..],
        &["--dry-run", "e2e", "--secs", "30"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
}

#[test]
fn a_run_needs_the_users_approval_and_right_arguments() {
    for args in [
        &["load"][..],
        &["soak", "--hours", "8"],
        &["--dry-run"],
        &["--dry-run", "load", "--hours", "2"],
        &["--dry-run", "soak", "--secs", "60"],
        &["--dry-run", "soak", "--hours", "0"],
        &["--dry-run", "load", "--secs", "1e3"],
        &["--dry-run", "load", "soak"],
        &["--dry-run", "load", "--all"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: nothing planned: {out:?}");
    }
}

#[test]
fn the_runs_tests_are_ignored_and_in_no_tier() {
    let script = fs::read_to_string(workspace().join(SCRIPT)).expect("the script");
    let tiers = [
        tier("E2E_SMOKE"),
        tier("E2E_FULL"),
        tier("E2E_FULL_IGNORED"),
    ]
    .concat();
    for name in TESTS {
        assert!(script.contains(name), "{SCRIPT} runs {name}");
        assert!(!tiers.iter().any(|t| t == name), "{name} is in a tier");
        let (module, function) = name.split_once("::").expect("module::test");
        let text =
            fs::read_to_string(workspace().join(format!("crates/kokewm/tests/e2e/{module}.rs")))
                .expect("the test's module");
        let at = text
            .find(&format!("\nfn {function}()"))
            .unwrap_or_else(|| panic!("no test {name}"));
        let attributes: Vec<&str> = text[..at]
            .lines()
            .rev()
            .take_while(|l| {
                l.starts_with("#[")
                    || l.starts_with("//")
                    || l.starts_with(' ')
                    || l.starts_with(')')
            })
            .collect();
        assert!(
            attributes.iter().any(|l| l.starts_with("#[test]")),
            "{name}"
        );
        assert!(
            attributes.iter().any(|l| l.starts_with("#[ignore")),
            "{name}"
        );
    }
}

/// The stand-in GPU run: a tree of two sleeps under a shell, one of them in a session and a
/// process group of its own (as kokewm is, out of the test's process group), whose PIDs it
/// writes to `$1`, and which waits for them.
const GPU_STAND_IN: &str = r#"#!/usr/bin/env bash
setsid sleep 300 &
first=$!
sleep 300 &
second=$!
echo "$$ $first $second" >"TREE.part"
mv "TREE.part" "TREE"
wait
"#;
/// The stand-in fingerprint: it notes each call (`before`, or `after` for `--compare`).
const FINGERPRINT_STAND_IN: &str = r#"#!/usr/bin/env bash
if [[ ${1:-} == --compare ]]; then echo after >>"CALLS"; else echo before >>"CALLS"; echo stand-in; fi
"#;
/// tty-run.sh's stand-in for the build ID and the held packages a record keeps (S8's gate).
const TTY_RUN_STAND_IN: &str = r#"#!/usr/bin/env bash
case ${1:-} in
  --build-id) echo stand-in-build ;;
  --held-packages) echo stand-in 1.0 ;;
  *) exit 2 ;;
esac
"#;
/// systemd-run's stand-in: a scope is the processes whose environment names it.
const SYSTEMD_RUN_STAND_IN: &str = r#"#!/usr/bin/env bash
unit=
while (($#)); do
  case $1 in
    --) shift; break ;;
    --unit=*) unit=${1#--unit=}; shift ;;
    --unit | -p | --property) [[ $1 == --unit ]] && unit=$2; shift 2 ;;
    -*) shift ;;
    *) break ;;
  esac
done
export KOKEWM_STAND_IN_SCOPE=$unit
exec "$@"
"#;
/// systemctl's stand-in for `systemctl --user stop NAME.scope`: it ends the processes whose
/// environment names the scope (TERM, then KILL after 10 s), by PID, and fails (5, as
/// systemctl for a unit that is not loaded) when there is none.
const SYSTEMCTL_STAND_IN: &str = r#"#!/usr/bin/env bash
[[ $# == 3 && $1 == --user && $2 == stop && $3 == *.scope ]] || exit 2
unit=${3%.scope}
echo "$unit" >>"STOPS"
members() {
  local environ pid
  for environ in /proc/[0-9]*/environ; do
    pid=${environ#/proc/}
    pid=${pid%/environ}
    [[ $pid != "$$" ]] || continue
    if tr '\0' '\n' <"$environ" 2>/dev/null | grep -qxF "KOKEWM_STAND_IN_SCOPE=$unit"; then
      echo "$pid"
    fi
  done
}
pids=$(members)
[[ -n $pids ]] || exit 5
# shellcheck disable=SC2086
kill -TERM $pids 2>/dev/null || true
for _ in $(seq 100); do
  [[ -n $(members) ]] || exit 0
  sleep 0.1
done
# shellcheck disable=SC2046
kill -KILL $(members) 2>/dev/null || true
"#;

/// A copy of the script and `scripts/capped.sh` in a git repository of its own, whose
/// `scripts/check-gpu.sh`, `scripts/desktop-fingerprint.sh` and `scripts/tty-run.sh` are
/// stand-ins, with stand-ins for systemd-run and systemctl first in `PATH`, a runtime
/// directory and a /proc (empty: no session of the user's) of the test's own.
struct Stage {
    artifacts: Artifacts,
    root: PathBuf,
    bin: PathBuf,
}

impl Stage {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let root = artifacts.path("repo");
        let bin = artifacts.path("bin");
        for dir in [root.join("scripts"), bin.clone(), artifacts.path("proc")] {
            fs::create_dir_all(dir).expect("the stage's directories");
        }
        let runtime = artifacts.path("rt");
        fs::create_dir_all(&runtime).expect("the runtime directory");
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).expect("0700");
        for script in [SCRIPT, "scripts/capped.sh"] {
            fs::copy(workspace().join(script), root.join(script))
                .unwrap_or_else(|e| panic!("cannot copy {script}: {e}"));
        }
        let stand_in = |path: PathBuf, text: &str| {
            let text = text
                .replace("TREE", &artifacts.path("tree").to_string_lossy())
                .replace("CALLS", &artifacts.path("fingerprints").to_string_lossy())
                .replace("STOPS", &artifacts.path("stops").to_string_lossy());
            fs::write(&path, text).expect("a stand-in");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("0755");
        };
        stand_in(root.join("scripts/check-gpu.sh"), GPU_STAND_IN);
        stand_in(
            root.join("scripts/desktop-fingerprint.sh"),
            FINGERPRINT_STAND_IN,
        );
        stand_in(root.join("scripts/tty-run.sh"), TTY_RUN_STAND_IN);
        stand_in(bin.join("systemd-run"), SYSTEMD_RUN_STAND_IN);
        stand_in(bin.join("systemctl"), SYSTEMCTL_STAND_IN);
        let git = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .expect("git");
        assert!(git.success(), "git init");
        Self {
            artifacts,
            root,
            bin,
        }
    }

    /// The copied script with `args`, in the stage's environment.
    fn command(&self, args: &[&str]) -> Command {
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let runtime = self.artifacts.path("rt");
        let mut command = Command::new(self.root.join(SCRIPT));
        command
            .args(args)
            .current_dir(&self.root)
            .env("PATH", std::env::join_paths(paths).expect("PATH"))
            .env("XDG_RUNTIME_DIR", &runtime)
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}", runtime.join("bus").display()),
            )
            .env("KOKEWM_EFFECTS_RUN_PROC", self.artifacts.path("proc"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            // As under a gate's cap: capped.sh makes the named scope all the same.
            .env("KOKEWM_CAPPED", "32G")
            .stdin(Stdio::null());
        command
    }

    /// The stand-in GPU run's PIDs, once it wrote them.
    fn tree(&self) -> Option<Vec<i32>> {
        let text = fs::read_to_string(self.artifacts.path("tree")).ok()?;
        Some(
            text.split_whitespace()
                .map(|pid| pid.parse().expect("a PID"))
                .collect(),
        )
    }

    /// Has the stand-in GPU run end at once with success, as a run that passed.
    fn with_passing_gpu(&self) {
        fs::write(
            self.root.join("scripts/check-gpu.sh"),
            "#!/bin/sh\nexit 0\n",
        )
        .expect("a stand-in");
    }

    /// Has systemd-run's stand-in answer its first call (the script's pre-check) and fail
    /// every later one, as a manager that stops answering between the pre-check and the run.
    fn with_systemd_answering_once(&self) {
        let count = self.artifacts.path("systemd-run-calls");
        let body = SYSTEMD_RUN_STAND_IN
            .strip_prefix("#!/usr/bin/env bash\n")
            .expect("the stand-in's shebang");
        let text = format!(
            "#!/usr/bin/env bash\nn=$(cat {count} 2>/dev/null || echo 0)\n\
             echo $((n + 1)) >{count}\n((n == 0)) || exit 1\n{body}",
            count = count.display()
        );
        fs::write(self.bin.join("systemd-run"), text).expect("a stand-in");
    }

    /// Has the stand-in GPU run pass at once, noting the scope it ran in (the stand-in
    /// systemd-run's) in `scopes`.
    fn with_passing_gpu_noting_its_scope(&self) {
        let text = format!(
            "#!/bin/sh\necho \"$KOKEWM_STAND_IN_SCOPE\" >>{}\nexit 0\n",
            self.artifacts.path("scopes").display()
        );
        fs::write(self.root.join("scripts/check-gpu.sh"), text).expect("a stand-in");
    }

    /// Has the stand-in GPU run write the load's artifacts as the e2e does
    /// (`Artifacts::new`: the test's directory under `KOKEWM_E2E_ARTIFACTS_ROOT`, else under
    /// the checkout's `target/e2e-artifacts/`, emptied first): a mark with its PID, then,
    /// once a second run has started too (or after 30 s), its verdict, its PID.
    fn with_gpu_writing_artifacts(&self) {
        let started = self.artifacts.path("started");
        fs::create_dir_all(&started).expect("the runs' start marks");
        let text = format!(
            r#"#!/usr/bin/env bash
dir=${{KOKEWM_E2E_ARTIFACTS_ROOT:-$PWD/target/e2e-artifacts}}/headless_effects_budget_3out
rm -rf "$dir"
mkdir -p "$dir"
echo $$ >"$dir/mark-$$"
touch "{started}/$$"
for _ in $(seq 300); do
  (($(ls "{started}" | wc -l) >= 2)) && break
  sleep 0.1
done
echo $$ >"$dir/verdict.txt"
"#,
            started = started.display()
        );
        fs::write(self.root.join("scripts/check-gpu.sh"), text).expect("a stand-in");
    }

    /// Has `date -u +%Y%m%dT%H%M%SZ` (the runs' stamp) say the same second at every call.
    fn with_one_second(&self) {
        let date = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|dir| dir.join("date"))
            .find(|path| path.is_file())
            .expect("date");
        let text = format!(
            "#!/bin/sh\nif [ \"$*\" = '-u +%Y%m%dT%H%M%SZ' ]; then echo 20261015T030000Z; exit 0; fi\n\
             exec {} \"$@\"\n",
            date.display()
        );
        let path = self.bin.join("date");
        fs::write(&path, text).expect("a stand-in");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("0755");
    }

    /// Has systemd-run's stand-in fail, as without systemd's user manager.
    fn without_systemd(&self) {
        fs::write(self.bin.join("systemd-run"), "#!/bin/sh\nexit 1\n").expect("a stand-in");
    }

    /// The runs' records.
    fn records(&self) -> Vec<PathBuf> {
        fs::read_dir(self.root.join("target/effects-runs"))
            .map(|d| d.map(|e| e.expect("an entry").path()).collect())
            .unwrap_or_default()
    }
}

/// Ends the stand-in tree's processes that are still there when a test fails before they
/// are gone (each one the test's stand-in started, by PID).
struct EndsTree(Vec<i32>);

impl Drop for EndsTree {
    fn drop(&mut self) {
        for &pid in &self.0 {
            if alive(pid) {
                let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
            }
        }
    }
}

/// Whether `pid` is a process that has not ended (not gone, not a zombie).
fn alive(pid: i32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, rest)| !rest.trim_start().starts_with('Z'))
    })
}

/// Waits for `child` to end, killing it (by PID) if it does not within `timeout`.
fn ended(child: &mut Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let status = poll(timeout, Duration::from_millis(20), || {
        child.try_wait().expect("the script's status")
    });
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    status
}

/// CP-M4-4's R5-4: a run stopped by SIGTERM (the user's VR, or a night cut short) stops the
/// whole tree of its GPU run, also the processes out of its process group, compares the
/// desktop's fingerprint once and keeps its record, and exits with a failure.
#[test]
fn a_stopped_run_ends_its_whole_tree_and_closes_its_record() {
    let stage = Stage::new("effects_run_script_stopped");
    let dry = stage
        .command(&["--dry-run", "load", "--secs", "1"])
        .output()
        .expect("the dry run");
    let planned = String::from_utf8_lossy(&dry.stdout);
    assert!(
        dry.status.success() && planned.contains(&format!("record: {}", stage.root.display())),
        "the copy plans its run in its own repository: {dry:?}"
    );
    let mut script = stage
        .command(&["load", "--secs", "1", "--approved"])
        .stdout(fs::File::create(stage.artifacts.path("stdout")).expect("stdout"))
        .stderr(fs::File::create(stage.artifacts.path("stderr")).expect("stderr"))
        .spawn()
        .expect("the script starts");
    let Some(tree) = poll(Duration::from_secs(30), Duration::from_millis(20), || {
        stage.tree()
    }) else {
        let _ = script.kill();
        let _ = script.wait();
        panic!(
            "the stand-in GPU run did not start; see {}",
            stage.artifacts.dir().display()
        );
    };
    let _ends = EndsTree(tree.clone());
    let pid = i32::try_from(script.id()).expect("a PID");
    kill(Pid::from_raw(pid), Signal::SIGTERM).expect("SIGTERM to the script");
    let status = ended(&mut script, Duration::from_secs(60)).expect("the script ends");

    let left: Vec<i32> = poll(Duration::from_secs(15), Duration::from_millis(50), || {
        let left: Vec<i32> = tree.iter().copied().filter(|&pid| alive(pid)).collect();
        left.is_empty().then_some(Vec::new())
    })
    .unwrap_or_else(|| tree.iter().copied().filter(|&pid| alive(pid)).collect());
    assert!(
        left.is_empty(),
        "the GPU run's processes {left:?} outlived the stop"
    );
    assert!(
        status.code().is_some_and(|code| code != 0),
        "the script exits with a failure of its own: {status:?}"
    );
    let calls = fs::read_to_string(stage.artifacts.path("fingerprints")).unwrap_or_default();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        ["before", "after"],
        "the fingerprint is compared once"
    );
    let records = stage.records();
    assert_eq!(records.len(), 1, "{records:?}");
    for kept in [
        "build-id",
        "held-packages.txt",
        "fingerprint-after.txt",
        "check-gpu.log",
        "stopped.txt",
        "parameters.txt",
    ] {
        assert!(
            records[0].join(kept).is_file(),
            "the record keeps {kept}: {}",
            records[0].display()
        );
    }
    assert_eq!(
        fs::read_to_string(records[0].join("parameters.txt"))
            .ok()
            .as_deref(),
        Some("kind=load\nload_phase_secs=1\n"),
        "the record keeps the run's length"
    );
    // S8's pre-checks take only a record whose result is `passed` (scripts/tty-run.sh).
    assert_eq!(
        fs::read_to_string(records[0].join("result"))
            .ok()
            .as_deref(),
        Some("stopped (SIGTERM)\n"),
        "a stopped run is not one that passed"
    );
}

/// CP-M4-4's R5-4: without systemd's user manager the GPU run would have no scope, and a
/// stop could leave kokewm and the tests behind: the run is refused for now (75) before it
/// starts anything or keeps a record.
#[test]
fn a_run_without_systemds_user_manager_is_refused() {
    let stage = Stage::new("effects_run_script_no_systemd");
    stage.without_systemd();
    let out = stage
        .command(&["load", "--secs", "1", "--approved"])
        .output()
        .expect("the script runs");
    assert_eq!(out.status.code(), Some(75), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("systemd's user manager does not answer"),
        "{out:?}"
    );
    assert!(stage.tree().is_none(), "the GPU run did not start");
    assert!(stage.records().is_empty(), "no record is kept");
}

/// CP-M4-R1's S4-3: every record keeps what the run was asked for in `parameters.txt` (its
/// kind, and the load's phase or the soak's hours), which S8's pre-checks hold to the length
/// m4-plan 7.0 asks for: a short run that passed is kept as one, with its length.
#[test]
fn every_record_keeps_the_runs_parameters() {
    for (key, args, parameters) in [
        (
            "soak",
            &["soak", "--hours", "1", "--approved"][..],
            "kind=soak\nsoak_hours=1\n",
        ),
        (
            "load",
            &["load", "--secs", "30", "--approved"],
            "kind=load\nload_phase_secs=30\n",
        ),
        (
            "soak-default",
            &["soak", "--approved"],
            "kind=soak\nsoak_hours=8\n",
        ),
        ("e2e", &["e2e"], "kind=e2e\n"),
    ] {
        let stage = Stage::new(&format!("effects_run_script_parameters_{key}"));
        stage.with_passing_gpu();
        let dry = stage
            .command(&[&["--dry-run"][..], args].concat())
            .output()
            .expect("the dry run");
        let planned = String::from_utf8_lossy(&dry.stdout);
        assert!(
            dry.status.success() && planned.contains("/parameters.txt"),
            "{args:?}: the dry run names parameters.txt: {dry:?}"
        );
        assert_eq!(
            planned.contains("a trial, which S8's pre-checks do not count"),
            key == "soak" || key == "load",
            "{args:?}: a short run is planned as a trial: {planned}"
        );
        let out = stage.command(args).output().expect("the script runs");
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        let records = stage.records();
        assert_eq!(records.len(), 1, "{args:?}: {records:?}");
        assert_eq!(
            fs::read_to_string(records[0].join("result"))
                .ok()
                .as_deref(),
            Some("passed\n"),
            "{args:?}"
        );
        assert_eq!(
            fs::read_to_string(records[0].join("parameters.txt"))
                .ok()
                .as_deref(),
            Some(parameters),
            "{args:?}: {}",
            records[0].display()
        );
    }
}

/// CP-M4-R1 S4-1: once the pre-check saw systemd's user manager answer, capped.sh refuses
/// (75) to run the GPU run without the scope it was asked to make (`--unit`) when the manager
/// no longer answers: the run does not start, so a stop cannot leave it behind, and the
/// record says the run failed.
#[test]
fn a_manager_that_stops_answering_after_the_pre_check_starts_no_gpu_run() {
    let stage = Stage::new("effects_run_script_manager_gone");
    stage.with_systemd_answering_once();
    let mut script = stage
        .command(&["load", "--secs", "1", "--approved"])
        .stdout(fs::File::create(stage.artifacts.path("stdout")).expect("stdout"))
        .stderr(fs::File::create(stage.artifacts.path("stderr")).expect("stderr"))
        .spawn()
        .expect("the script starts");
    let status = poll(Duration::from_secs(30), Duration::from_millis(20), || {
        if stage.tree().is_some() {
            return Some(None);
        }
        script.try_wait().expect("the script's status").map(Some)
    })
    .flatten();
    let _ends = stage.tree().map(EndsTree);
    if status.is_none() {
        let _ = script.kill();
        let _ = script.wait();
    }

    assert!(
        stage.tree().is_none(),
        "the GPU run started without its scope"
    );
    assert_eq!(status.and_then(|s| s.code()), Some(1), "{status:?}");
    let records = stage.records();
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        fs::read_to_string(records[0].join("result"))
            .ok()
            .as_deref(),
        Some("failed (status 75)\n")
    );
    let log = fs::read_to_string(records[0].join("check-gpu.log")).unwrap_or_default();
    assert!(log.contains("refuses to run without the scope"), "{log}");
}

/// CP-M4-R1 S4-5: two runs of a kind started within one second keep records of their own,
/// each with the scope named after it (a stop of one never stops the other) and the time it
/// started.
#[test]
fn two_runs_within_a_second_keep_records_and_scopes_of_their_own() {
    let stage = Stage::new("effects_run_script_same_second");
    stage.with_one_second();
    stage.with_passing_gpu_noting_its_scope();
    for _ in 0..2 {
        let out = stage
            .command(&["load", "--secs", "1", "--approved"])
            .output()
            .expect("the script runs");
        assert_eq!(out.status.code(), Some(0), "{out:?}");
    }

    let mut records = stage.records();
    records.sort();
    assert_eq!(records.len(), 2, "{records:?}");
    let scopes = fs::read_to_string(stage.artifacts.path("scopes")).unwrap_or_default();
    let mut scopes: Vec<&str> = scopes.lines().collect();
    scopes.sort_unstable();
    let named: Vec<String> = records
        .iter()
        .map(|r| {
            let name = r.file_name().unwrap().to_string_lossy();
            assert!(name.starts_with("load-20261015T030000Z-"), "{name}");
            format!("kokewm-effects-{name}")
        })
        .collect();
    assert_eq!(scopes, named, "each run's scope is named after its record");
    for record in &records {
        let started = fs::read_to_string(record.join("started.txt")).unwrap_or_default();
        assert!(
            started.starts_with("20"),
            "{}: {started:?}",
            record.display()
        );
    }
}

/// CP-M5a-1 C1-1: two loads at once in one checkout (each one the user allowed) keep the
/// artifacts of their own test run in their records: each run's e2e writes into its record
/// (`KOKEWM_E2E_ARTIFACTS_ROOT`), not into the checkout's shared `target/e2e-artifacts/`,
/// which the other run's start empties. Each record's `artifacts/` holds its own run's mark
/// and verdict only, where S8 reads them (`artifacts/verdict.txt`).
#[test]
fn two_runs_at_once_keep_the_artifacts_of_their_own() {
    let stage = Stage::new("effects_run_script_artifacts");
    stage.with_gpu_writing_artifacts();
    let mut scripts: Vec<Child> = (0..2)
        .map(|n| {
            stage
                .command(&["load", "--secs", "1", "--approved"])
                .stdout(
                    fs::File::create(stage.artifacts.path(&format!("stdout-{n}"))).expect("stdout"),
                )
                .stderr(
                    fs::File::create(stage.artifacts.path(&format!("stderr-{n}"))).expect("stderr"),
                )
                .spawn()
                .expect("the script starts")
        })
        .collect();
    for script in &mut scripts {
        let status = ended(script, Duration::from_secs(90)).expect("the script ends");
        assert_eq!(
            status.code(),
            Some(0),
            "see {}",
            stage.artifacts.dir().display()
        );
    }

    let records = stage.records();
    assert_eq!(records.len(), 2, "{records:?}");
    let mut runs = Vec::new();
    for record in &records {
        let artifacts = record.join("artifacts");
        let verdict = fs::read_to_string(artifacts.join("verdict.txt"))
            .unwrap_or_else(|e| panic!("{}: {e}", artifacts.display()));
        let pid = verdict.trim().to_owned();
        let mut files: Vec<String> = fs::read_dir(&artifacts)
            .expect("the record's artifacts")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        files.sort();
        assert_eq!(
            files,
            [format!("mark-{pid}"), "verdict.txt".to_owned()],
            "{}: the run's own artifacts only",
            record.display()
        );
        runs.push(pid);
    }
    assert_ne!(runs[0], runs[1], "each record has its own run's");
}
