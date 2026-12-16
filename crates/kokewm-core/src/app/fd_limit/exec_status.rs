// SPDX-License-Identifier: GPL-3.0-or-later
//! How the trampoline tells kokeWM what came of the start of its program (M8 R's C6-7):
//! `posix_spawn` tells kokeWM only of the trampoline's own exec. The trampoline gets the write
//! end of a pipe at a number of its arguments and holds it close-on-exec from then: the end
//! closes when the program's exec succeeds (kokeWM reads the end of the pipe), and before the
//! trampoline exits on a failure it writes the errno that stopped it (4 bytes).

use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::fd::{AsRawFd as _, OwnedFd, RawFd};
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use nix::errno::Errno;
use nix::spawn::PosixSpawnFileActions;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{Mode, OFlags};
use rustix::io::fcntl_dupfd_cloexec;
use rustix::pipe::{PipeFlags, pipe_with};

use crate::app::clock::MonotonicClock;

/// kokeWM's side: the pipe of one start through the trampoline.
pub(crate) struct ExecStatus {
    read: OwnedFd,
    /// The write end the child's file action copies.
    from: OwnedFd,
    /// The number the trampoline finds the write end at, held open here so that no other fd
    /// takes it meanwhile.
    at: OwnedFd,
}

/// What the trampoline told of the start.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// The program's exec succeeded (or the trampoline ended without telling).
    Ran,
    /// The trampoline did not run the program: the errno that stopped it.
    Failed(Errno),
    /// Nothing within the deadline.
    Unknown,
}

impl ExecStatus {
    /// A pipe whose write end the trampoline finds at a number above `kept` (the fds the
    /// child is handed, where the file actions put them): that end and the copy the file
    /// action reads are both above them, so that no handed fd replaces either in the child.
    pub(crate) fn new(kept: &[RawFd]) -> io::Result<Self> {
        let above = kept.iter().copied().max().unwrap_or(2).max(2) + 1;
        let (read, write) = pipe_with(PipeFlags::CLOEXEC)?;
        let from = fcntl_dupfd_cloexec(&write, above)?;
        let at = fcntl_dupfd_cloexec(&write, above)?;
        Ok(Self { read, from, at })
    }

    /// The fds of the pipe that no file action may close in the child.
    pub(crate) fn kept(&self) -> [RawFd; 2] {
        [self.from.as_raw_fd(), self.at.as_raw_fd()]
    }

    /// The number the trampoline finds the write end at.
    pub(crate) fn child_fd(&self) -> RawFd {
        self.at.as_raw_fd()
    }

    /// Has `actions` give the trampoline the write end, without close-on-exec there. Comes
    /// after every other file action.
    pub(crate) fn hand_to(&self, actions: &mut PosixSpawnFileActions) -> Result<(), Errno> {
        actions.add_dup2(self.from.as_raw_fd(), self.at.as_raw_fd())
    }

    /// What the trampoline tells, once it was spawned: waits for it up to `deadline`.
    pub(crate) fn told(self, deadline: Duration) -> Told {
        let Self { read, from, at } = self;
        drop((from, at));
        let now = MonotonicClock.now();
        let until: MonoTime = now.checked_add(deadline).unwrap_or(now);
        loop {
            let left = until.saturating_duration_since(MonotonicClock.now());
            let mut fds = [PollFd::new(&read, PollFlags::IN)];
            match poll(&mut fds, Timespec::try_from(left).ok().as_ref()) {
                Ok(0) => return Told::Unknown,
                Ok(_) => break,
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => return Told::Unknown,
            }
        }
        let mut errno = [0; 4];
        let mut got = 0;
        let mut read = File::from(read);
        while got < errno.len() {
            match read.read(&mut errno[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Told::Unknown,
            }
        }
        match got {
            0 => Told::Ran,
            4 => Told::Failed(Errno::from_raw(i32::from_ne_bytes(errno))),
            _ => Told::Unknown,
        }
    }
}

/// The trampoline's side: the write end it was handed, close-on-exec.
pub(crate) struct StatusEnd(File);

impl StatusEnd {
    /// Takes the write end handed at `fd`: opens it again close-on-exec and closes `fd`,
    /// which the program would otherwise keep. `None` if it cannot be opened (`fd` is closed
    /// then too), as when kokeWM stopped waiting and closed its end (an open that would
    /// wait for a reader fails at once): kokeWM reads the pipe's end then.
    pub(crate) fn take(fd: RawFd) -> Option<Self> {
        let end = rustix::fs::open(
            format!("/proc/self/fd/{fd}"),
            OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .ok()
        .map(File::from);
        // A number of this process's that nothing else here holds: the trampoline opened
        // nothing before.
        let _ = nix::unistd::close(fd);
        end.map(Self)
    }

    /// Tells kokeWM the errno that stopped the start; false when it could not be written.
    pub(crate) fn tell(mut self, errno: Errno) -> bool {
        self.0.write_all(&(errno as i32).to_ne_bytes()).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nix::errno::Errno;

    use super::{ExecStatus, StatusEnd, Told};

    /// The trampoline's errno reaches kokeWM; an end closed without one says the program ran;
    /// the pipe's fds are above those the child is handed.
    #[test]
    fn the_status_tells_the_errno_or_the_run() {
        let status = ExecStatus::new(&[3, 7]).unwrap();
        assert!(
            status.kept().iter().all(|&fd| fd > 7),
            "{:?}",
            status.kept()
        );
        assert_ne!(status.kept()[0], status.kept()[1]);
        // The trampoline's copy of the write end, which it takes and closes.
        let handed = rustix::io::fcntl_dupfd_cloexec(&status.at, 0).unwrap();
        assert!(
            StatusEnd::take(std::os::fd::IntoRawFd::into_raw_fd(handed))
                .expect("the end opens again")
                .tell(Errno::ELOOP)
        );
        assert_eq!(
            status.told(Duration::from_secs(5)),
            Told::Failed(Errno::ELOOP)
        );

        let status = ExecStatus::new(&[]).unwrap();
        assert_eq!(status.told(Duration::from_secs(5)), Told::Ran);
    }
}
