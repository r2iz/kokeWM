// SPDX-License-Identifier: GPL-3.0-or-later
//! A process kokeWM spawns for one job (a checking child, a pipeline helper), leading a
//! process group of its own, and how both sides keep it from outliving its job:
//!
//! - kokeWM follows it through its pidfd ([`Spawned`]); once it has ended, or when it is
//!   dropped before, its whole group is killed (a tool it started does not outlive it:
//!   CX14-3) and it is reaped. Until it is reaped its pid, and so its group's id, stays
//!   kokeWM's, so the kill cannot reach another process.
//! - The spawned program starts with [`die_with_parent`] (CX14-2): the kernel kills it once
//!   the thread that spawned it ends (kokeWM's death among it; the spawning threads are the
//!   checker's workers and the pipeline helper's thread, which outlive each run), and it
//!   exits at once if kokeWM died before that took (`KOKEWM_PARENT`, [`parent_var`]).

use std::ffi::CString;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};

use rustix::process::{
    Pid, PidfdFlags, Signal, WaitId, WaitIdOptions, WaitOptions, WaitStatus, kill_process_group,
};

/// The variable that names the spawning process to the spawned program.
const PARENT: &str = "KOKEWM_PARENT";

/// `KOKEWM_PARENT=<this process's pid>`, for the spawned program's environment.
pub(crate) fn parent_var() -> CString {
    CString::new(format!("{PARENT}={}", std::process::id())).unwrap_or_default()
}

/// The spawned program's first step: asks the kernel to kill it when its spawning thread
/// ends, then checks that the process `KOKEWM_PARENT` names is still its parent (unset: it
/// was started by hand, nothing to check). `false`: it is to exit now.
pub(crate) fn die_with_parent() -> bool {
    if rustix::process::set_parent_process_death_signal(Some(Signal::KILL)).is_err() {
        return false;
    }
    let Some(parent) = std::env::var(PARENT)
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
    else {
        return true;
    };
    Pid::as_raw(rustix::process::getppid()) == parent
}

/// A spawned process and its pidfd: see the module documentation.
#[derive(Debug)]
pub(crate) struct Spawned {
    pid: Pid,
    pidfd: OwnedFd,
    reaped: bool,
}

impl Spawned {
    /// Follows the process `raw` that this process spawned. Without a pidfd it is killed with
    /// its group and reaped at once, and the error returned.
    pub(crate) fn new(raw: i32) -> io::Result<Self> {
        let pid = Pid::from_raw(raw).ok_or_else(|| io::Error::other("not a pid"))?;
        match rustix::process::pidfd_open(pid, PidfdFlags::empty()) {
            Ok(pidfd) => Ok(Self {
                pid,
                pidfd,
                reaped: false,
            }),
            Err(e) => {
                let _ = kill_process_group(pid, Signal::KILL);
                let _ = rustix::process::waitpid(Some(pid), WaitOptions::empty());
                Err(e.into())
            }
        }
    }

    pub(crate) fn pid(&self) -> Pid {
        self.pid
    }

    /// Readable once the process has ended (for `poll`).
    pub(crate) fn pidfd(&self) -> &OwnedFd {
        &self.pidfd
    }

    /// How it ended, once it has: its group killed, then it reaped. `None` while it runs.
    pub(crate) fn ended(&mut self) -> io::Result<Option<WaitStatus>> {
        let seen = rustix::process::waitid(
            WaitId::Pid(self.pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        );
        match seen {
            Ok(None) => return Ok(None),
            Ok(Some(_)) => {}
            Err(e) => {
                self.reaped = e == rustix::io::Errno::CHILD;
                return Err(e.into());
            }
        }
        // Ended but not reaped: its group's id is still its own.
        let _ = kill_process_group(self.pid, Signal::KILL);
        match rustix::process::waitpid(Some(self.pid), WaitOptions::empty()) {
            Ok(waited) => {
                self.reaped = true;
                Ok(waited.map(|(_, status)| status))
            }
            Err(e) => {
                self.reaped = e == rustix::io::Errno::CHILD;
                Err(e.into())
            }
        }
    }
}

impl Drop for Spawned {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        let _ = rustix::process::pidfd_send_signal(self.pidfd.as_fd(), Signal::KILL);
        let _ = kill_process_group(self.pid, Signal::KILL);
        let _ = rustix::process::waitpid(Some(self.pid), WaitOptions::empty());
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    /// Whether `pid` is gone (or only a zombie its new parent has not reaped yet), within 1 s.
    pub(crate) fn gone_soon(pid: i32) -> bool {
        (0..100).any(|_| {
            let state = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| stat.get(stat.rfind(')')? + 2..)?.chars().next());
            let gone = matches!(state, None | Some('Z'));
            if !gone {
                std::thread::sleep(Duration::from_millis(10));
            }
            gone
        })
    }

    #[test]
    fn the_parent_var_names_this_process() {
        assert_eq!(
            super::parent_var().to_str().unwrap(),
            format!("KOKEWM_PARENT={}", std::process::id())
        );
    }
}
