// SPDX-License-Identifier: GPL-3.0-or-later
//! The reaper's children on the process table: listed from `/proc/thread-self/children`,
//! each held by a pidfd opened while it is an unreaped child (only the reaper reaps it, so
//! its number cannot pass to another process before the pidfd pins it).

use std::fs;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{
    Pid, PidfdFlags, Signal, WaitOptions, getpgid, kill_process_group, pidfd_open,
    pidfd_send_signal, wait,
};

use super::leftovers::{Children, Stop};

/// How long one look at the pidfds waits (the waits count slices: no clock is read).
const SLICE: Duration = Duration::from_millis(20);

/// A child of the reaper, pinned by its pidfd.
pub(crate) struct Adopted {
    pid: Pid,
    fd: OwnedFd,
}

/// The children of the calling process, which must be single-threaded (orphans go to the
/// thread `/proc/thread-self/children` lists).
pub(crate) struct ProcChildren;

impl Children for ProcChildren {
    type Child = Adopted;

    fn adopted(&mut self) -> io::Result<Vec<Adopted>> {
        reap_ended()?;
        let listed = fs::read_to_string("/proc/thread-self/children")?;
        let mut children = Vec::new();
        for pid in listed.split_whitespace() {
            let Some(pid) = pid.parse().ok().and_then(Pid::from_raw) else {
                continue;
            };
            match pidfd_open(pid, PidfdFlags::empty()) {
                Ok(fd) => children.push(Adopted { pid, fd }),
                Err(Errno::SRCH) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(children)
    }

    fn signal(&mut self, child: &Adopted, stop: Stop) -> io::Result<()> {
        let signal = match stop {
            Stop::Term => Signal::TERM,
            Stop::Kill => Signal::KILL,
        };
        ignore_gone(pidfd_send_signal(child.fd.as_fd(), signal))?;
        // The child is not reaped, so its number stays its own and names its own group.
        if getpgid(Some(child.pid)) == Ok(child.pid) {
            ignore_gone(kill_process_group(child.pid, signal))?;
        }
        Ok(())
    }

    fn wait_for_end(
        &mut self,
        children: Vec<Adopted>,
        limit: Duration,
    ) -> io::Result<Vec<Adopted>> {
        let slice = Timespec::try_from(SLICE).map_err(io::Error::other)?;
        let mut running = children;
        for _ in 0..limit.as_millis().div_ceil(SLICE.as_millis()) {
            if running.is_empty() {
                break;
            }
            let mut fds: Vec<PollFd<'_>> = running
                .iter()
                .map(|c| PollFd::new(&c.fd, PollFlags::IN))
                .collect();
            match poll(&mut fds, Some(&slice)) {
                Ok(_) | Err(Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            // A pidfd is readable once its process ended.
            let ended: Vec<bool> = fds.iter().map(|f| !f.revents().is_empty()).collect();
            drop(fds);
            let mut ended = ended.into_iter();
            running.retain(|_| !ended.next().unwrap_or(false));
        }
        Ok(running)
    }

    fn name(&self, child: &Adopted) -> String {
        let comm = fs::read_to_string(format!("/proc/{}/comm", child.pid.as_raw_nonzero()))
            .unwrap_or_default();
        format!(
            "pid={} comm={}",
            child.pid.as_raw_nonzero(),
            comm.trim_end()
        )
    }
}

/// Reaps every child that has ended.
fn reap_ended() -> io::Result<()> {
    loop {
        match wait(WaitOptions::NOHANG) {
            Ok(Some(_)) => {}
            Ok(None) | Err(Errno::CHILD) => return Ok(()),
            Err(Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

/// A signal to a process (or group) that is gone already is no failure.
fn ignore_gone(result: rustix::io::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(e) => Err(e.into()),
    }
}
