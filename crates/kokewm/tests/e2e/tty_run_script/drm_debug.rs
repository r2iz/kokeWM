// SPDX-License-Identifier: GPL-3.0-or-later
//! drm.debug for the runs that ask for the kernel's KMS lines (m5b-plan 4.9, H2; S10's
//! s10-144): `scripts/drm-debug-guard.sh`, which the user starts as root before
//! `tty-run.sh`, sets it while `tty-run.sh` holds it and sets the value it found back however
//! `tty-run.sh` ends: after the run, at a Ctrl+C, at an abnormal end (its EXIT trap removes
//! the hold), at a KILL (the guard sees its PID gone), or when the guard itself is ended. The
//! guard runs here as the test's user on a file standing for drm.debug
//! (`KOKEWM_DRM_DEBUG_PARAM`, which it refuses as root).

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;

use super::{ScriptRepo, command, stdout};
use crate::artifacts::Artifacts;
use crate::deadline::Deadline;

/// The guard, from the repository root.
const GUARD: &str = "scripts/drm-debug-guard.sh";
/// The hold and the guard's log, as `tty-run.sh` names them under its runs' directory.
const HOLD: &str = "target/tty-runs/drm-debug.hold";
const GUARD_LOG: &str = "target/tty-runs/drm-debug-guard.log";
/// drm.debug's value before the run, as the kernel writes it (dynamic debug's classes).
const FOUND: &str = "0x0";
/// The bound of each wait on the guard or the script.
const WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);

/// A copy of the scripts with a file standing for drm.debug.
struct Fixture {
    artifacts: Artifacts,
    repo: ScriptRepo,
    param: PathBuf,
}

impl Fixture {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let repo = ScriptRepo::new(&artifacts);
        fs::create_dir_all(repo.root.join("target/tty-runs")).unwrap();
        let param = artifacts.path("param");
        fs::write(&param, format!("{FOUND}\n")).unwrap();
        Self {
            artifacts,
            repo,
            param,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.repo.root.join(relative)
    }

    /// drm.debug's value now.
    fn value(&self) -> String {
        fs::read_to_string(&self.param).unwrap().trim().to_owned()
    }

    fn guard_log(&self) -> String {
        fs::read_to_string(self.path(GUARD_LOG)).unwrap_or_default()
    }

    /// The guard of `value` as the user starts it (its log opened by the caller's shell),
    /// waiting `hold_wait` s at most for the hold; returned once it waits.
    fn start_guard(&self, value: &str, hold_wait: u32) -> Child {
        let log = File::create(self.path(GUARD_LOG)).unwrap();
        let child = command("bash")
            .arg(self.path(GUARD))
            .arg(value)
            .arg(self.path(HOLD))
            .env("KOKEWM_DRM_DEBUG_PARAM", &self.param)
            .env("KOKEWM_DRM_DEBUG_WAIT", hold_wait.to_string())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .expect("the guard starts");
        self.until("the guard waits", |f| {
            f.guard_log().contains("waiting for the hold")
        });
        child
    }

    /// `snippet` in bash after sourcing the copy of `tty-run.sh` (which then runs nothing),
    /// its output in `holder.out` and `holder.err`.
    fn start_script(&self, snippet: &str) -> Child {
        let out = File::create(self.artifacts.path("holder.out")).unwrap();
        let err = File::create(self.artifacts.path("holder.err")).unwrap();
        command("bash")
            .arg("-c")
            .arg(format!("source \"$1\" || exit 99\n{snippet}"))
            .arg("bash")
            .arg(self.repo.script())
            .stdout(out)
            .stderr(err)
            .spawn()
            .expect("bash starts")
    }

    fn script_out(&self) -> String {
        fs::read_to_string(self.artifacts.path("holder.out")).unwrap_or_default()
    }

    fn script_err(&self) -> String {
        fs::read_to_string(self.artifacts.path("holder.err")).unwrap_or_default()
    }

    /// Waits for `what` to hold.
    fn until(&self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Deadline::after(WAIT);
        if deadline.poll(POLL, || ready(self).then_some(())).is_none() {
            panic!(
                "{what}: not within {:?}; guard log:\n{}\nscript:\n{}\n{}",
                WAIT,
                self.guard_log(),
                self.script_out(),
                self.script_err()
            );
        }
    }

    /// Waits for the script to have held drm.debug and the guard to have set it.
    fn until_held(&self) {
        self.until("the script holds drm.debug", |f| {
            f.script_out().contains("held\n")
        });
        assert_eq!(self.value(), "0x4", "{}", self.guard_log());
    }

    /// Waits for drm.debug to be back as it was found, and the guard to have said so.
    fn until_restored(&self, guard: &mut Child) -> ExitStatus {
        let status = wait(guard);
        assert_eq!(self.value(), FOUND, "{}", self.guard_log());
        assert!(
            self.guard_log()
                .contains(&format!("restored {FOUND} read={FOUND}\n")),
            "{}",
            self.guard_log()
        );
        status
    }
}

/// Waits for `child` to end.
fn wait(child: &mut Child) -> ExitStatus {
    let deadline = Deadline::after(WAIT);
    deadline
        .poll(POLL, || child.try_wait().unwrap())
        .unwrap_or_else(|| {
            let _ = child.kill();
            panic!("{child:?} did not end within {WAIT:?}")
        })
}

fn signal(child: &Child, name: &str) {
    let status = Command::new("kill")
        .arg(format!("-{name}"))
        .arg(child.id().to_string())
        .status()
        .unwrap();
    assert!(status.success(), "kill -{name}");
}

/// What the script does while it holds drm.debug: it loops, so that a signal finds it at
/// work (each sleep is short: a signal's trap runs after it).
const WORK: &str = "for _ in $(seq 400); do sleep 0.05; done";

/// After the run the script removes the hold: the guard sets drm.debug back and ends, the
/// script keeps the guard's log in the run's directory and says drm.debug is back.
#[test]
fn the_guard_sets_drm_debug_back_when_the_run_releases_it() {
    let f = Fixture::new("tty_run_drm_debug_released");
    let mut guard = f.start_guard("0x4", 60);
    let dir = f.artifacts.path("run");
    fs::create_dir(&dir).unwrap();
    let mut script = f.start_script(&format!(
        "drm_debug_hold 0x4 || exit 9\necho held\ncat '{param}'\ndrm_debug_release '{dir}'\n\
         echo released=$?\ncat '{param}'\ndrm_debug_summary '{dir}/drm-debug.log'",
        param = f.param.display(),
        dir = dir.display()
    ));
    assert!(wait(&mut script).success(), "{}", f.script_out());
    assert!(f.until_restored(&mut guard).success());
    assert_eq!(
        f.script_out(),
        "held\n0x4\nreleased=0\n0x0\ndrm.debug: set to 0x4 for the run and back to 0x0 \
         (drm-debug.log)\n"
    );
    assert!(!f.path(HOLD).exists());
    assert_eq!(
        fs::read_to_string(dir.join("drm-debug.log")).unwrap(),
        f.guard_log()
    );
    let log = f.guard_log();
    let lines: Vec<&str> = log.lines().map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(
        lines,
        [
            "guard", "saved", "waiting", "held", "set", "released", "restored"
        ],
        "{log}"
    );
    assert!(log.contains("released why=hold-removed\n"), "{log}");
}

/// A Ctrl+C that ends the script (as at a run's prompt, whose trap exits with 130): its EXIT
/// trap removes the hold, and the guard sets drm.debug back.
#[test]
fn drm_debug_is_set_back_when_the_script_is_interrupted() {
    let f = Fixture::new("tty_run_drm_debug_interrupted");
    let mut guard = f.start_guard("0x4", 60);
    let mut script = f.start_script(&format!(
        "drm_debug_hold 0x4 || exit 9\ntrap 'exit 130' INT\necho held\n{WORK}"
    ));
    f.until_held();
    signal(&script, "INT");
    assert_eq!(wait(&mut script).code(), Some(130));
    assert!(f.until_restored(&mut guard).success());
    assert!(f.guard_log().contains("released why=hold-removed\n"));
    assert!(!f.path(HOLD).exists());
}

/// An abnormal end (`die`, or any exit before the run's own release): the EXIT trap removes
/// the hold.
#[test]
fn drm_debug_is_set_back_when_the_script_ends_abnormally() {
    let f = Fixture::new("tty_run_drm_debug_abnormal_end");
    let mut guard = f.start_guard("0x4", 60);
    let mut script = f
        .start_script("drm_debug_hold 0x4 || exit 9\necho held\nsleep 0.5\ndie 'something failed'");
    f.until_held();
    assert_eq!(wait(&mut script).code(), Some(2));
    assert!(f.until_restored(&mut guard).success());
    assert!(f.guard_log().contains("released why=hold-removed\n"));
}

/// A KILL runs no trap: the guard sees the PID in the hold gone.
#[test]
fn drm_debug_is_set_back_when_the_script_is_killed() {
    let f = Fixture::new("tty_run_drm_debug_killed");
    let mut guard = f.start_guard("0x4", 60);
    let mut script = f.start_script(&format!("drm_debug_hold 0x4 || exit 9\necho held\n{WORK}"));
    f.until_held();
    script.kill().unwrap();
    wait(&mut script);
    assert!(f.until_restored(&mut guard).success());
    assert!(f.guard_log().contains("released why=holder-ended\n"));
}

/// The guard ended while it holds (a TERM, a hang-up) sets drm.debug back first.
#[test]
fn drm_debug_is_set_back_when_the_guard_is_ended() {
    let f = Fixture::new("tty_run_drm_debug_guard_ended");
    let mut guard = f.start_guard("0x4", 60);
    let mut script = f.start_script(&format!("drm_debug_hold 0x4 || exit 9\necho held\n{WORK}"));
    f.until_held();
    signal(&guard, "TERM");
    f.until_restored(&mut guard);
    assert!(f.guard_log().contains("released why=signal\n"));
    script.kill().unwrap();
    wait(&mut script);
}

/// Without a hold in time the guard ends and leaves drm.debug as it found it; a value that is
/// no number is refused before anything is read or written.
#[test]
fn the_guard_changes_nothing_without_a_hold_or_with_a_bad_value() {
    let f = Fixture::new("tty_run_drm_debug_untouched");
    let mut guard = f.start_guard("0x4", 1);
    assert!(wait(&mut guard).success(), "{}", f.guard_log());
    assert_eq!(f.value(), FOUND);
    assert!(
        f.guard_log().contains("untouched why=no-hold\n"),
        "{}",
        f.guard_log()
    );
    for value in ["4; reboot", "0x", "-1", "", "0x123456789"] {
        let out = command("bash")
            .arg(f.path(GUARD))
            .arg(value)
            .arg(f.path(HOLD))
            .env("KOKEWM_DRM_DEBUG_PARAM", &f.param)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{value:?}: {out:?}");
        assert_eq!(f.value(), FOUND);
    }
    let relative = command("bash")
        .arg(f.path(GUARD))
        .arg("0x4")
        .arg(HOLD)
        .env("KOKEWM_DRM_DEBUG_PARAM", &f.param)
        .output()
        .unwrap();
    assert_eq!(
        relative.status.code(),
        Some(2),
        "a relative hold: {relative:?}"
    );
}

/// A run that asks for drm.debug without a guard does not start: the hold is gone again
/// once the script has waited for the guard in vain.
#[test]
fn drm_debug_is_not_held_without_its_guard() {
    let f = Fixture::new("tty_run_drm_debug_no_guard");
    let mut script = f.start_script("drm_debug_hold 0x4\necho rc=$?\n[ -e target/tty-runs/drm-debug.hold ] && echo hold-left\nexit 0");
    assert!(wait(&mut script).success());
    assert_eq!(f.script_out(), "rc=1\n");
    assert_eq!(f.value(), FOUND);
}

/// The pre-check finds the guard waiting with the run's value, and `--drm-debug-guard` prints
/// the one root command of such runs, which the user types (the script runs no sudo).
#[test]
fn the_pre_check_finds_the_guard_and_the_script_prints_its_command() {
    let f = Fixture::new("tty_run_drm_debug_precheck");
    let check = |value: &str| {
        let mut script =
            f.start_script(&format!("drm_debug_guard_waiting {value} && echo waiting"));
        wait(&mut script);
        f.script_out()
    };
    assert_eq!(check("0x4"), "", "no guard");
    let mut guard = f.start_guard("0x4", 60);
    assert_eq!(check("0x4"), "waiting\n");
    assert_eq!(check("0x6"), "", "another value");
    guard.kill().unwrap();
    wait(&mut guard);
    assert_eq!(check("0x4"), "", "a guard that ended");

    let out = f.repo.run(&["--drm-debug-guard", "0x4"]);
    assert!(out.status.success(), "{out:?}");
    let root = f.repo.root.display();
    assert_eq!(
        stdout(&out),
        format!(
            "Type this on this VT before scripts/tty-run.sh (sudo asks your password; the \
             guard waits in the background):\n  mkdir -p -- {root}/target/tty-runs && sudo -b \
             {root}/{GUARD} 0x4 {root}/{HOLD} >{root}/{GUARD_LOG} 2>&1\n"
        )
    );
    assert_eq!(
        f.repo.run(&["--drm-debug-guard", "4;x"]).status.code(),
        Some(2)
    );
    assert_eq!(f.repo.run(&["--drm-debug-guard"]).status.code(), Some(2));
}

/// The hold names the script's own PID, which the guard watches.
#[test]
fn the_hold_names_the_scripts_pid() {
    let f = Fixture::new("tty_run_drm_debug_hold_pid");
    let mut guard = f.start_guard("0x4", 60);
    let mut script = f.start_script(&format!(
        "drm_debug_hold 0x4 || exit 9\necho held\necho \"pid=$$ hold=$(cat {HOLD})\"\ndrm_debug_release ''"
    ));
    assert!(wait(&mut script).success());
    f.until_restored(&mut guard);
    let out = f.script_out();
    let line = out.lines().nth(1).unwrap();
    let (pid, hold) = line
        .strip_prefix("pid=")
        .and_then(|l| l.split_once(" hold="))
        .unwrap();
    assert_eq!(pid, hold, "{out}");
    assert!(
        f.guard_log().contains(&format!("held pid={pid}\n")),
        "{}",
        f.guard_log()
    );
}

/// A hold left by a script that was KILLed names a PID that is gone: a guard started after it
/// waits past it, changing nothing, until a script holds drm.debug again.
#[test]
fn a_guard_waits_past_a_hold_whose_pid_is_gone() {
    let f = Fixture::new("tty_run_drm_debug_stale_hold");
    let mut gone = command("true").spawn().unwrap();
    let gone_pid = gone.id();
    wait(&mut gone);
    fs::write(f.path(HOLD), format!("{gone_pid}\n")).unwrap();
    let mut guard = f.start_guard("0x4", 60);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(f.value(), FOUND, "{}", f.guard_log());
    assert!(
        !f.guard_log().contains("held ") && !f.guard_log().contains("untouched "),
        "{}",
        f.guard_log()
    );
    let mut script =
        f.start_script("drm_debug_hold 0x4 || exit 9\necho held\ndrm_debug_release ''");
    assert!(wait(&mut script).success(), "{}", f.script_out());
    assert!(f.until_restored(&mut guard).success());
    assert!(f.guard_log().contains("released why=hold-removed\n"));
}

/// A guard serves one run: a second hold in the same script (its log still saying `set` of
/// the first) is refused at once, not taken for a set.
#[test]
fn a_guard_that_already_served_a_run_holds_nothing_again() {
    let f = Fixture::new("tty_run_drm_debug_second_hold");
    let mut guard = f.start_guard("0x4", 60);
    let mut script = f.start_script(
        "drm_debug_hold 0x4 || exit 9\ndrm_debug_release '' || exit 8\ndrm_debug_hold 0x4\n\
         echo rc=$?\n[ -e target/tty-runs/drm-debug.hold ] && echo hold-left\nexit 0",
    );
    assert!(wait(&mut script).success(), "{}", f.script_out());
    assert!(f.until_restored(&mut guard).success());
    assert_eq!(f.script_out(), "rc=1\n");
    assert_eq!(f.value(), FOUND);
}

/// CP-M5b-1 H4-5: the root command works from a tree whose runs' directory is not there yet
/// and whose path has a space: it makes the directory first (as the user) and quotes each
/// path. Typed here with `sudo` a shell function that records its arguments (and a `sudo`
/// first on the PATH that only says it was reached): nothing runs as root.
#[test]
fn the_guards_command_makes_the_runs_directory_and_quotes_its_paths() {
    let artifacts = Artifacts::new("tty_run_drm_debug_guard_command");
    let repo = ScriptRepo::at(artifacts.path("a tree"));
    assert!(!repo.root.join("target/tty-runs").exists());
    let out = repo.run(&["--drm-debug-guard", "0x4"]);
    assert!(out.status.success(), "{out:?}");
    let printed = stdout(&out);
    let line = printed
        .lines()
        .nth(1)
        .and_then(|l| l.strip_prefix("  "))
        .unwrap_or_else(|| panic!("the command: {printed}"));
    let bin = artifacts.path("bin");
    fs::create_dir(&bin).unwrap();
    fs::write(
        bin.join("sudo"),
        "#!/bin/sh\necho reached >\"$SUDO_ARGS.binary\"\nexit 97\n",
    )
    .unwrap();
    fs::set_permissions(bin.join("sudo"), fs::Permissions::from_mode(0o755)).unwrap();
    let args = artifacts.path("sudo-args");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let typed = command("bash")
        .arg("-c")
        .arg(format!(
            "sudo() {{ printf '%s\\n' \"$@\" >\"$SUDO_ARGS\"; echo guard-started; }}\n{line}"
        ))
        .env("SUDO_ARGS", &args)
        .env(
            "PATH",
            std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&path)))
                .unwrap(),
        )
        .current_dir(artifacts.path(""))
        .output()
        .unwrap();
    assert!(typed.status.success(), "{line}: {typed:?}");
    assert!(!artifacts.path("sudo-args.binary").exists());
    let root = repo.root.display();
    assert_eq!(
        fs::read_to_string(&args).unwrap(),
        format!("-b\n{root}/{GUARD}\n0x4\n{root}/{HOLD}\n")
    );
    assert_eq!(
        fs::read_to_string(repo.root.join(GUARD_LOG)).unwrap(),
        "guard-started\n"
    );
}

/// CP-M5b-1 H4-1: a release that cannot keep the guard's log with the run fails, and says so,
/// though drm.debug is back: the run does not pass on the shared log alone.
#[test]
fn a_release_that_cannot_keep_the_guards_log_fails() {
    let f = Fixture::new("tty_run_drm_debug_log_not_kept");
    let mut guard = f.start_guard("0x4", 60);
    let dir = f.artifacts.path("no-such-run");
    let mut script = f.start_script(&format!(
        "drm_debug_hold 0x4 || exit 9\ndrm_debug_release '{dir}'\necho released=$?",
        dir = dir.display()
    ));
    assert!(wait(&mut script).success(), "{}", f.script_out());
    assert!(f.until_restored(&mut guard).success());
    assert_eq!(f.script_out(), "released=1\n", "{}", f.script_err());
    assert!(
        f.script_err().contains(&format!(
            "WARNING: drm.debug's guard log was not kept as {}/drm-debug.log",
            dir.display()
        )),
        "{}",
        f.script_err()
    );
    assert!(!dir.exists());
}

/// CP-M5b-1 H4-2: a hold its guard never answers (a guard KILLed right after the hold was
/// written: its log stops at its wait; here a process standing for it) fails, lets the hold
/// go, keeps the guard's log with the run and warns that drm.debug may not be back, which the
/// run's summary then tells with the value the guard found.
#[test]
fn a_hold_its_guard_never_answers_keeps_its_log_and_warns() {
    let f = Fixture::new("tty_run_drm_debug_unanswered_hold");
    let mut stand_in = command("sleep").arg("60").spawn().unwrap();
    fs::write(
        f.path(GUARD_LOG),
        format!(
            "guard pid={} value=0x4 hold={}\nsaved {FOUND}\nwaiting for the hold\n",
            stand_in.id(),
            f.path(HOLD).display()
        ),
    )
    .unwrap();
    let dir = f.artifacts.path("run");
    fs::create_dir(&dir).unwrap();
    let mut script = f.start_script(&format!(
        "drm_debug_hold 0x4 '{dir}'\necho rc=$?\n[ -e {HOLD} ] && echo hold-left\n\
         drm_debug_summary '{dir}/drm-debug.log'\nexit 0",
        dir = dir.display()
    ));
    f.until("the hold is written", |f| f.path(HOLD).exists());
    stand_in.kill().unwrap();
    wait(&mut stand_in);
    assert!(wait(&mut script).success(), "{}", f.script_err());
    assert_eq!(
        f.script_out(),
        format!(
            "rc=1\nWARNING: drm.debug may not be back as it was ({FOUND}; drm-debug.log): type \
             echo {FOUND} | sudo tee /sys/module/drm/parameters/debug\n"
        )
    );
    assert!(
        f.script_err().contains(&format!(
            "WARNING: drm.debug may not be back as it was: see {}/drm-debug.log",
            dir.display()
        )),
        "{}",
        f.script_err()
    );
    assert_eq!(
        fs::read_to_string(dir.join("drm-debug.log")).unwrap(),
        f.guard_log()
    );
    assert_eq!(f.value(), FOUND);
}

/// CP-M5b-1 H4-2: a guard's log that does not say what drm.debug was found at makes the
/// summary recommend no value: it asks for the value to be read first.
#[test]
fn the_summary_recommends_no_value_it_does_not_know() {
    let f = Fixture::new("tty_run_drm_debug_summary_unknown");
    let log = f.artifacts.path("drm-debug.log");
    fs::write(&log, "guard pid=1 value=0x4 hold=/nowhere\n").unwrap();
    let mut script = f.start_script(&format!("drm_debug_summary '{}'", log.display()));
    assert!(wait(&mut script).success(), "{}", f.script_err());
    assert_eq!(
        f.script_out(),
        "WARNING: drm.debug may not be back as it was (unknown; drm-debug.log): the guard did \
         not say the value it found: read it with sudo cat /sys/module/drm/parameters/debug \
         and set back the one it had before the run\n"
    );
}
