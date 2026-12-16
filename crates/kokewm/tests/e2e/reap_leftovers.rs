// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokewm --reap-leftovers REPORT -- COMMAND...` (R-03 of M2's Codex review): the scripts
//! run kokewm under it, and it ends what kokewm left behind by the processes' identity, not
//! by numbers read from a log. Real processes (bash, sleep) stand for kokewm and its clients.

use std::fs;
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline;

const REAPER: &str = env!("CARGO_BIN_EXE_kokewm");

/// A child of the test, killed and reaped when dropped.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The state of the process `pid` (the third field of its `/proc/<pid>/stat`); `None` once
/// it is gone.
fn state_of(pid: u32) -> Option<char> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(") ")?;
    rest.chars().next()
}

/// Whether `pid` ended (gone, or a zombie its parent has not reaped yet) within 10 s.
fn ends(pid: u32) -> bool {
    deadline::poll(Duration::from_secs(10), Duration::from_millis(20), || {
        matches!(state_of(pid), None | Some('Z')).then_some(())
    })
    .is_some()
}

/// The pids a command wrote to `path`, one per line, once there are `count`.
fn pids(path: &Path, count: usize) -> Vec<u32> {
    deadline::poll(Duration::from_secs(10), Duration::from_millis(20), || {
        let text = fs::read_to_string(path).ok()?;
        let pids: Vec<u32> = text.lines().filter_map(|l| l.parse().ok()).collect();
        (pids.len() >= count).then_some(pids)
    })
    .unwrap_or_else(|| panic!("{} did not name {count} pids", path.display()))
}

/// The reaper over `script` (bash), started in a process group of its own, with the report
/// `report`.
fn reaper(report: &Path, script: &str) -> Command {
    let mut command = Command::new(REAPER);
    command
        .arg("--reap-leftovers")
        .arg(report)
        .args(["--", "bash", "-c", script])
        .stdin(Stdio::null())
        .process_group(0);
    command
}

/// What kokewm leaves: a client in a group of its own (bash's job control) with a second
/// process of its group, both handling TERM by ending; the command (kokewm's stand-in) then
/// exits with 7. A process of another identity holds a number in the test's session and
/// leads its own group, as one that took a logged client's number would: the reaper ends
/// the client's group by the client's identity and never signals the other.
#[test]
fn the_reaper_ends_what_the_command_left_and_nothing_else() {
    let artifacts = Artifacts::new("reap_leftovers_ends");
    let report = artifacts.path("cleanup.txt");
    let written = artifacts.path("pids");
    let mut other = Reaped(
        Command::new("sleep")
            .arg("60")
            .process_group(0)
            .stdin(Stdio::null())
            .spawn()
            .expect("sleep runs"),
    );
    let script = format!(
        "set -m\nsh -c 'sleep 60 & echo $! >>\"$0\"; exec sleep 61' '{pids}' &\n\
         echo $! >>'{pids}'\nwait_for() {{ while [ $(wc -l <'{pids}') -lt 2 ]; do sleep 0.01; done; }}\n\
         wait_for\nexit 7",
        pids = written.display()
    );

    let status = reaper(&report, &script).status().expect("the reaper runs");

    assert_eq!(
        status.code(),
        Some(7),
        "the command's exit code: {status:?}"
    );
    let left = pids(&written, 2);
    for pid in &left {
        assert!(ends(*pid), "leftover {pid} still runs");
    }
    assert!(
        other.0.try_wait().unwrap().is_none(),
        "a process of another identity was signalled"
    );
    let said = fs::read_to_string(&report).expect("the report");
    artifacts.write("report.txt", &said);
    assert!(
        said.lines()
            .any(|l| l.starts_with("pid=") && l.ends_with(": TERM")),
        "{said}"
    );
    assert!(!said.contains(&format!("pid={} ", other.0.id())), "{said}");
}

/// A leftover that handles TERM without ending gets KILL after the grace (2 s).
#[test]
fn the_reaper_kills_a_leftover_that_outlives_term() {
    let artifacts = Artifacts::new("reap_leftovers_kill");
    let report = artifacts.path("cleanup.txt");
    let written = artifacts.path("pids");
    let script = format!(
        "set -m\nbash -c 'trap \"\" TERM; echo $$ >>\"$0\"; while :; do sleep 0.05; done' '{pids}' &\n\
         while [ ! -s '{pids}' ]; do sleep 0.01; done\nexit 0",
        pids = written.display()
    );

    let status = reaper(&report, &script).status().expect("the reaper runs");

    assert_eq!(status.code(), Some(0), "{status:?}");
    let stubborn = pids(&written, 1)[0];
    assert!(ends(stubborn), "{stubborn} still runs");
    let said = fs::read_to_string(&report).expect("the report");
    assert!(said.contains(&format!("pid={stubborn} ")), "{said}");
    assert!(said.lines().any(|l| l.ends_with(": KILL")), "{said}");
}

/// The command's end by a signal is the reaper's exit code 128 + the signal, as a shell
/// tells it; a command that cannot start is 127.
#[test]
fn the_reaper_exits_as_its_command_did() {
    let artifacts = Artifacts::new("reap_leftovers_status");
    let report = artifacts.path("cleanup.txt");

    let killed = reaper(&report, "kill -KILL $$").status().unwrap();
    assert_eq!(killed.code(), Some(128 + 9), "{killed:?}");

    let missing = Command::new(REAPER)
        .arg("--reap-leftovers")
        .arg(&report)
        .args(["--", "/nonexistent/kokewm"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(127), "{missing:?}");

    let usage = Command::new(REAPER)
        .args(["--reap-leftovers", "report-only"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(usage.status.code(), Some(2), "{usage:?}");
}

/// A reaper started with SIGCHLD ignored would never learn that its command ended (the
/// kernel reaps the children of such a process itself and sends it nothing): it refuses at
/// once, starting nothing, instead of waiting for ever.
#[test]
fn the_reaper_refuses_to_start_with_sigchld_ignored() {
    let artifacts = Artifacts::new("reap_leftovers_sigchld");
    let report = artifacts.path("cleanup.txt");
    let started = artifacts.path("started");

    let out = crate::deadline::output_within(
        Command::new("env")
            .arg("--ignore-signal=CHLD")
            .arg(REAPER)
            .arg("--reap-leftovers")
            .arg(&report)
            .args(["--", "touch"])
            .arg(&started),
        Duration::from_secs(5),
    )
    .expect("the reaper ends at once");

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("SIGCHLD"),
        "{out:?}"
    );
    assert!(!started.exists(), "the command was started");
}

/// TERM, INT and HUP sent to the reaper reach its command (the scripts stop kokewm through
/// it); USR1 KILLs the command's process group (nested-run.sh's second Ctrl+C). A signal the
/// reaper started with ignored (bash's background jobs ignore INT) stays ignored.
#[test]
fn the_reaper_passes_the_stops_on_and_kills_on_usr1() {
    let artifacts = Artifacts::new("reap_leftovers_signals");
    let report = artifacts.path("cleanup.txt");
    let ready = artifacts.path("ready");
    let waiting = format!(
        "trap 'exit 40' TERM; trap 'exit 41' INT; trap 'exit 42' HUP\n\
         touch '{ready}'\nwhile :; do sleep 0.05; done",
        ready = ready.display()
    );
    let wait_ready = || {
        deadline::poll(Duration::from_secs(10), Duration::from_millis(20), || {
            ready.exists().then_some(())
        })
        .expect("the command is ready");
        let _ = fs::remove_file(&ready);
    };

    for (signal, code) in [
        (Signal::SIGTERM, 40),
        (Signal::SIGINT, 41),
        (Signal::SIGHUP, 42),
    ] {
        let mut child = Reaped(reaper(&report, &waiting).spawn().unwrap());
        wait_ready();
        kill(Pid::from_raw(child.0.id() as i32), signal).unwrap();
        let status = child.0.wait().unwrap();
        assert_eq!(status.code(), Some(code), "{signal}: {status:?}");
    }

    let mut child = Reaped(
        reaper(
            &report,
            "trap '' TERM; touch \"$0\"; while :; do sleep 0.05; done",
        )
        .arg(&ready)
        .spawn()
        .unwrap(),
    );
    wait_ready();
    kill(Pid::from_raw(child.0.id() as i32), Signal::SIGUSR1).unwrap();
    let status = child.0.wait().unwrap();
    assert_eq!(status.code(), Some(128 + 9), "{status:?}");

    // Started with INT ignored, the reaper neither ends nor passes it on.
    let mut child = Reaped(
        Command::new("bash")
            .arg("-c")
            .arg(format!(
                "trap '' INT\nexec '{REAPER}' --reap-leftovers '{}' -- bash -c \"$0\"",
                report.display()
            ))
            .arg(&waiting)
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap(),
    );
    wait_ready();
    kill(Pid::from_raw(child.0.id() as i32), Signal::SIGINT).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "INT ended the reaper"
    );
    kill(Pid::from_raw(child.0.id() as i32), Signal::SIGTERM).unwrap();
    let status = child.0.wait().unwrap();
    assert_eq!(status.code(), Some(40), "{status:?}");
    assert_eq!(status.signal(), None);
}

/// The reaper blocks the signals it waits for; its command starts without them blocked
/// (a mask is inherited), so that kokewm and timeout handle TERM as before.
#[test]
fn the_command_starts_with_an_empty_signal_mask() {
    let artifacts = Artifacts::new("reap_leftovers_mask");
    let report = artifacts.path("cleanup.txt");

    let out = Command::new(REAPER)
        .arg("--reap-leftovers")
        .arg(&report)
        .args(["--", "grep", "^SigBlk:", "/proc/self/status"])
        .stdin(Stdio::null())
        .output()
        .unwrap();

    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "SigBlk:\t0000000000000000\n"
    );
}
