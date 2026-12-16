// SPDX-License-Identifier: GPL-3.0-or-later
//! A daemon of a test: a process in the sandbox, in a process group of its own, that
//! listens on a socket, and whose group is ended when it is dropped.

use std::fs::File;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};
use nix::unistd::Pid;

use super::DaemonError;
use crate::testkit::sandbox::Sandbox;

/// How long a daemon may take to listen.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a daemon may take to end after SIGTERM before its group is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// How often a wait looks (the waits count looks: no clock is read).
const POLL: Duration = Duration::from_millis(10);

/// A running daemon of a test.
#[derive(Debug)]
pub(super) struct Daemon {
    program: &'static str,
    child: Child,
}

impl Daemon {
    /// Starts `command` of `program` (a [`Sandbox::command`], which the sandbox checks),
    /// with its output in `log`, in a process group of its own, and waits for it to listen
    /// on `socket`.
    pub(super) fn start(
        sandbox: &Sandbox,
        program: &'static str,
        mut command: Command,
        log: PathBuf,
        socket: &Path,
    ) -> Result<Self, DaemonError> {
        sandbox.check(&command)?;
        let file = File::create(&log).map_err(|source| DaemonError::Write {
            path: log.clone(),
            source,
        })?;
        let err = file.try_clone().map_err(|source| DaemonError::Write {
            path: log.clone(),
            source,
        })?;
        let child = command
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(err)
            .process_group(0)
            .spawn()
            .map_err(|source| DaemonError::Start { program, source })?;
        let mut daemon = Self { program, child };
        let mut looks = START_TIMEOUT.as_millis().div_ceil(POLL.as_millis());
        while !socket.exists() {
            // Seen without reaping, so that what it left in its group is ended with it.
            if daemon.has_ended().unwrap_or(true) {
                return match daemon.end_group() {
                    Ok(status) => Err(DaemonError::Ended {
                        program,
                        status,
                        log,
                    }),
                    Err(source) => Err(DaemonError::Start { program, source }),
                };
            }
            if looks == 0 {
                return Err(DaemonError::NoSocket {
                    program,
                    socket: socket.to_owned(),
                    timeout: START_TIMEOUT,
                    log,
                });
            }
            looks -= 1;
            std::thread::sleep(POLL);
        }
        Ok(daemon)
    }

    /// The daemon's pid.
    pub(super) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The daemon's name, for errors.
    pub(super) fn program(&self) -> &'static str {
        self.program
    }

    /// The daemon's process group, which has its pid.
    fn group(&self) -> Pid {
        Pid::from_raw(i32::try_from(self.child.id()).unwrap_or(i32::MAX))
    }

    /// Whether the daemon ended, seen without reaping it: while it is a zombie, its pid,
    /// and so its group's id, cannot be another's.
    fn has_ended(&self) -> nix::Result<bool> {
        let flags = WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT;
        waitid(Id::Pid(self.group()), flags).map(|status| status != WaitStatus::StillAlive)
    }

    /// Ends the daemon's process group, what the daemon started (a bus's activated
    /// services) with it: SIGTERM to the group; once the daemon ended, or after
    /// [`STOP_TIMEOUT`], SIGKILL to what is left of the group; then the daemon is reaped,
    /// and how it ended is returned. Only the group of an unreaped daemon is signalled, also
    /// of one that ended (once it is reaped, its pid, the group's id, may be another's); a
    /// daemon reaped already is only asked how it ended.
    fn end_group(&mut self) -> std::io::Result<ExitStatus> {
        if self.has_ended().is_err() {
            return self.child.wait();
        }
        let group = self.group();
        let _ = killpg(group, Signal::SIGTERM);
        let mut looks = STOP_TIMEOUT.as_millis().div_ceil(POLL.as_millis());
        loop {
            match self.has_ended() {
                Ok(false) if looks > 0 => {
                    looks -= 1;
                    std::thread::sleep(POLL);
                }
                Ok(_) => break,
                // Reaped by someone else: the group's id may be another's.
                Err(_) => return self.child.wait(),
            }
        }
        let _ = killpg(group, Signal::SIGKILL);
        self.child.wait()
    }
}

impl Drop for Daemon {
    /// Ends the daemon's process group ([`Daemon::end_group`]), unless that was done.
    fn drop(&mut self) {
        let _ = self.end_group();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Whether `pid` is gone or a zombie.
    fn ended(pid: u32) -> bool {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .as_deref()
            .and_then(|s| s.rsplit_once(") "))
            .is_none_or(|(_, rest)| rest.starts_with('Z'))
    }

    /// A fresh sandbox under the workspace's `target/`.
    fn sandbox(test: &str) -> Sandbox {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/testkit-daemon");
        fs::create_dir_all(&base).unwrap();
        let root = base.join(format!("{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Sandbox::create(root).expect("a sandbox")
    }

    /// A shell daemon that leaves `sleep 600` in its group (as a bus leaves the services it
    /// activated), listens, then runs `then`; with the pid of that `sleep`.
    fn daemon_leaving_a_child(sandbox: &Sandbox, then: &str) -> (Daemon, u32) {
        let run = sandbox.dir(crate::testkit::sandbox::SandboxDir::Runtime);
        let (pid_file, socket) = (run.join("child.pid"), run.join("socket"));
        let mut command = sandbox.command("sh");
        command.arg("-c").arg(format!(
            "sleep 600 & echo $! > {}; : > {}; {then}",
            pid_file.display(),
            socket.display()
        ));
        let daemon = Daemon::start(sandbox, "sh", command, run.join("sh.log"), &socket)
            .expect("the daemon starts");
        // The shell writes the pid before the socket, which `start` waited for.
        let child = fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .expect("the daemon wrote its child's pid");
        (daemon, child)
    }

    /// Whether `pid` has not ended within [`START_TIMEOUT`]; the test's own `sleep 600` that
    /// outlives is killed, so that a failed test does not leave it behind.
    fn outlives(pid: u32) -> bool {
        let mut looks = START_TIMEOUT.as_millis().div_ceil(POLL.as_millis());
        while !ended(pid) && looks > 0 {
            looks -= 1;
            std::thread::sleep(POLL);
        }
        let outlives = !ended(pid);
        if outlives
            && fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default() == b"sleep\x00600\x00"
        {
            let _ =
                nix::sys::signal::kill(Pid::from_raw(i32::try_from(pid).unwrap()), Signal::SIGKILL);
        }
        outlives
    }

    /// A daemon's group ends with it: a child it left in its group (a bus's activated
    /// service) does not outlive the frame.
    #[test]
    fn dropping_a_daemon_ends_its_process_group() {
        let sandbox = sandbox("group");
        let (daemon, child) = daemon_leaving_a_child(&sandbox, "exec sleep 600");

        drop(daemon);

        assert!(!outlives(child), "the daemon's child outlives its frame");
    }

    /// A daemon that ended during the test (a bus that crashed) still has its group ended:
    /// while it is unreaped, its group's id is its own.
    #[test]
    fn dropping_a_daemon_that_ended_ends_what_it_left() {
        let sandbox = sandbox("ended");
        let (daemon, child) = daemon_leaving_a_child(&sandbox, "exec sleep 0.3");
        let mut looks = START_TIMEOUT.as_millis().div_ceil(POLL.as_millis());
        while !ended(daemon.pid()) && looks > 0 {
            looks -= 1;
            std::thread::sleep(POLL);
        }
        assert!(ended(daemon.pid()), "the daemon ends by itself");

        drop(daemon);

        assert!(
            !outlives(child),
            "the child of a daemon that ended outlives its frame"
        );
    }

    /// A daemon that ends at its start, before it listens, has its group ended too: the
    /// start fails, and a child it left in its group does not outlive the failed start.
    #[test]
    fn a_daemon_that_ends_at_its_start_leaves_nothing() {
        let sandbox = sandbox("start");
        let run = sandbox.dir(crate::testkit::sandbox::SandboxDir::Runtime);
        let (pid_file, socket) = (run.join("child.pid"), run.join("socket"));
        let mut command = sandbox.command("sh");
        command.arg("-c").arg(format!(
            "sleep 600 & echo $! > {}; exit 1",
            pid_file.display()
        ));

        let started = Daemon::start(&sandbox, "sh", command, run.join("sh.log"), &socket);

        let child = fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .expect("the daemon wrote its child's pid");
        assert!(
            matches!(started, Err(DaemonError::Ended { .. })),
            "the start of a daemon that ended: {started:?}"
        );
        assert!(
            !outlives(child),
            "the child of a daemon that ended at its start outlives the start"
        );
    }
}
