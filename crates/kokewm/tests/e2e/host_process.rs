// SPDX-License-Identifier: GPL-3.0-or-later
//! A policy host kokewm started, as F1's edges signal it (m6-plan F1; judgment-log 77.7's
//! J-4426, the GiveUp's pid reuse): by the pid kokewm logged, through a pidfd opened only once
//! the process of that pid is known to be kokewm's child. A host that ended and whose number
//! another process took is never signalled: the pidfd holds the process it was opened on, and
//! one that is not kokewm's child is not opened at all.

use std::fs;
use std::os::fd::OwnedFd;

use nix::unistd::Pid;
use rustix::process::{PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

/// A live child of kokewm's, held by a pidfd.
pub(crate) struct HostProcess {
    pidfd: OwnedFd,
}

impl HostProcess {
    /// The process `pid`, if it lives and is a child of `kokewm`.
    pub(crate) fn of(pid: Pid, kokewm: Pid) -> Option<Self> {
        let pidfd = pidfd_open(
            rustix::process::Pid::from_raw(pid.as_raw())?,
            PidfdFlags::empty(),
        )
        .ok()?;
        // Read after the pidfd is open: a number taken meanwhile is the other process's, whose
        // parent is not kokewm (or the pidfd holds an ended process, which no signal reaches).
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        (parent_of(&stat) == Some(kokewm.as_raw())).then_some(Self { pidfd })
    }

    /// Sends `signal`; `false` when the process ended (it may have been reaped).
    pub(crate) fn signal(&self, signal: Signal) -> bool {
        pidfd_send_signal(&self.pidfd, signal).is_ok()
    }
}

/// A host stopped with SIGSTOP through its pidfd, continued when dropped, so that a failing
/// test leaves no stopped process behind (and neither signal reaches a process that took the
/// pid of a host that ended meanwhile).
pub(crate) struct Stopped(Option<HostProcess>);

impl Stopped {
    pub(crate) fn new(host: HostProcess) -> Self {
        assert!(host.signal(Signal::STOP), "the host is stopped");
        Self(Some(host))
    }

    /// The process is gone (killed, and kokewm reaped it): there is nothing to continue.
    pub(crate) fn gone(mut self) {
        self.0 = None;
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        if let Some(host) = &self.0 {
            host.signal(Signal::CONT);
        }
    }
}

/// The parent's pid in a `/proc/<pid>/stat` line: the field after the state, which follows
/// the command's name in parentheses (a name that may hold spaces and parentheses itself).
pub(crate) fn parent_of(stat: &str) -> Option<i32> {
    let (_, rest) = stat.rsplit_once(')')?;
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?;
    fields.next()?.parse().ok()
}

/// The hosts a GiveUp kills, by their place in the order kokewm started them (not by their
/// pids, which an ended host's successor may take again).
#[derive(Debug, Default)]
pub(crate) struct HostKills {
    killed: usize,
}

impl HostKills {
    /// Of `started` (every host kokewm logged, in order), those not killed yet; from now on
    /// they count as killed.
    pub(crate) fn due<'a>(&mut self, started: &'a [Pid]) -> &'a [Pid] {
        let due = started.get(self.killed..).unwrap_or_default();
        self.killed = self.killed.max(started.len());
        due
    }

    /// How many hosts it killed.
    pub(crate) fn count(&self) -> usize {
        self.killed
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use nix::unistd::Pid;
    use rustix::process::Signal;

    use super::{HostKills, HostProcess, parent_of};

    /// M8 R's C9-1: a process is opened only while it lives as the given parent's child, and
    /// its pidfd reaches nothing once it ended: the pid of a child that ended and was reaped
    /// opens nothing, nor does a live process of another parent.
    #[test]
    fn only_a_live_child_is_opened_and_its_pidfd_outlives_nothing() {
        let this = Pid::this();
        let mut child = Command::new("sleep").arg("30").spawn().expect("a child");
        let pid = Pid::from_raw(i32::try_from(child.id()).expect("a pid"));
        assert!(
            HostProcess::of(pid, Pid::from_raw(1)).is_none(),
            "a child of another parent"
        );
        let host = HostProcess::of(pid, this).expect("a live child");
        assert!(host.signal(Signal::KILL));
        child.wait().expect("reaped");
        assert!(
            !host.signal(Signal::KILL),
            "the ended child takes no signal"
        );
        assert!(
            HostProcess::of(pid, this).is_none(),
            "the pid of an ended child opens nothing"
        );
    }

    /// The parent is read past the command's name, whatever the name holds.
    #[test]
    fn the_parent_is_the_field_after_the_state() {
        assert_eq!(parent_of("4242 (dotnet) S 4100 4242 4100 0 -1"), Some(4100));
        assert_eq!(
            parent_of("4242 (a (b) c) R 77 4242 4100 0 -1"),
            Some(77),
            "a name with spaces and parentheses"
        );
        assert_eq!(parent_of("4242 (dotnet"), None);
        assert_eq!(parent_of(""), None);
    }

    /// Each host started is due once, in order, even one whose pid an earlier host had.
    #[test]
    fn each_host_is_killed_once_even_with_a_pid_used_again() {
        let pid = Pid::from_raw;
        let mut kills = HostKills::default();
        assert_eq!(kills.due(&[pid(10)]), [pid(10)]);
        assert_eq!(kills.due(&[pid(10)]), [] as [Pid; 0], "killed already");
        assert_eq!(
            kills.due(&[pid(10), pid(11), pid(10)]),
            [pid(11), pid(10)],
            "the third host took the first one's pid"
        );
        assert_eq!(kills.count(), 3);
    }
}
