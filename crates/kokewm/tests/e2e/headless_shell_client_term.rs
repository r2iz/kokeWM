// SPDX-License-Identifier: GPL-3.0-or-later
//! S11's test client as the TTY runs it (kokewm-core's example `shell_client`, which
//! check-gpu.sh builds and names in `KOKEWM_E2E_SHELL_CLIENT`), on kokewm's headless backend
//! in the session's sandbox: a watch told to end by SIGTERM records `{"event":"ended",
//! "how":"term"}` and exits 0, also when the signal comes just before kokewm's connection goes
//! (kokeWM's exit sends SIGTERM to the clients it started before it closes their
//! connections); a watch whose connection went before any SIGTERM came records `error` and
//! exits 1, also when a SIGTERM follows a moment later (the reaper's, once kokewm died
//! without its exit), so that the report does not count it as clean (CP-M6-R's audit).

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::headless::HeadlessSession;
use crate::kokewm::{Kokewm, Launch, Sandboxed as _};

const CLIENT_VAR: &str = "KOKEWM_E2E_SHELL_CLIENT";
/// How long a watch may take to start and record its first event.
const RECORD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a watch may take to end once told, and kokewm to die once killed.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// When the reaper's SIGTERM comes after kokewm died, here: well within the half second the
/// client once took a SIGTERM after a failure as the end it was told.
const REAPER_DELAY: Duration = Duration::from_millis(100);

/// An `output-management watch` of the test client, running.
struct Watch {
    child: Child,
    lines: mpsc::Receiver<String>,
    said: Vec<String>,
    err: PathBuf,
}

impl Watch {
    /// Starts the watch `name` on `kokewm` in `session` (its standard error to `NAME.err`).
    fn start(
        session: &HeadlessSession,
        kokewm: &Kokewm,
        artifacts: &Artifacts,
        name: &str,
    ) -> Self {
        let Some(bin) = std::env::var_os(CLIENT_VAR) else {
            panic!("{CLIENT_VAR} is not set: run e2e through scripts/check-gpu.sh");
        };
        let err = artifacts.path(&format!("{name}.err"));
        let mut command = session.command(&bin);
        command
            .arg("--display")
            .arg(kokewm.socket_path())
            .args(["output-management", "watch", "--for", "60"])
            .stdout(Stdio::piped())
            .stderr(File::create(&err).expect("the watch's standard error"));
        session.assert_in_sandbox(&command);
        let mut child = command
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {}: {e}", bin.to_string_lossy()));
        let stdout = child.stdout.take().expect("a pipe");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            said: Vec::new(),
            err,
        }
    }

    /// Waits for its first record after the build's line: it has bound the manager, so it
    /// takes SIGTERM as it does on the TTY (blocked before it connected).
    fn wait_bound(&mut self) {
        let deadline = Deadline::after(RECORD_TIMEOUT);
        while self.said.len() < 2 {
            match self.lines.recv_timeout(deadline.remaining()) {
                Ok(line) => self.said.push(line),
                Err(e) => panic!(
                    "the watch recorded nothing ({e}): {:?}\n{}",
                    self.said,
                    self.err_text()
                ),
            }
        }
    }

    fn signal(&self, signal: Signal) {
        let pid = Pid::from_raw(i32::try_from(self.child.id()).expect("a pid"));
        kill(pid, signal).expect("the watch, running or not yet reaped, takes the signal");
    }

    /// Waits for it to end: its exit code and its last record.
    fn end(mut self) -> (Option<i32>, String) {
        let status = poll(EXIT_TIMEOUT, POLL, || self.child.try_wait().transpose())
            .unwrap_or_else(|| panic!("the watch did not end within {EXIT_TIMEOUT:?}"))
            .expect("the watch's status");
        let deadline = Deadline::after(EXIT_TIMEOUT);
        while let Ok(line) = self.lines.recv_timeout(deadline.remaining()) {
            self.said.push(line);
        }
        let last = self.said.last().cloned().unwrap_or_default();
        (status.code(), last)
    }

    fn err_text(&self) -> String {
        std::fs::read_to_string(&self.err).unwrap_or_default()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn ended(how: &str) -> String {
    format!(r#""event":"ended","how":"{how}""#)
}

#[test]
fn headless_shell_client_ends_on_term_and_not_on_a_lost_kokewm() {
    let artifacts = Artifacts::new("headless_shell_client_term");
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "640x480@60",
        "--validation",
        "fatal",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);

    // Told to end while kokewm runs.
    let mut told = Watch::start(&session, &kokewm, &artifacts, "told");
    told.wait_bound();
    told.signal(Signal::SIGTERM);
    let (code, last) = told.end();
    assert!(last.contains(&ended("term")), "the last record: {last}");
    assert_eq!(code, Some(0), "the watch told to end");

    // Told to end just before the connection goes, as kokeWM's exit does it; and one whose
    // connection went before the SIGTERM came.
    let mut before = Watch::start(&session, &kokewm, &artifacts, "term-before-loss");
    let mut after = Watch::start(&session, &kokewm, &artifacts, "term-after-loss");
    before.wait_bound();
    after.wait_bound();
    before.signal(Signal::SIGTERM);
    kokewm.signal(Signal::SIGKILL);
    assert!(
        poll(EXIT_TIMEOUT, POLL, || kokewm.poll_exit()).is_some(),
        "kokewm did not die"
    );
    std::thread::sleep(REAPER_DELAY);
    after.signal(Signal::SIGTERM);
    let after_err = after.err.clone();
    let (code, last) = before.end();
    assert!(last.contains(&ended("term")), "the last record: {last}");
    assert_eq!(
        code,
        Some(0),
        "the watch told to end before its connection went"
    );
    let (code, last) = after.end();
    assert!(
        last.contains(&ended("error")),
        "the last record of the watch whose connection went first: {last} ({})",
        std::fs::read_to_string(&after_err).unwrap_or_default()
    );
    assert_eq!(code, Some(1), "the watch whose connection went first");
}
