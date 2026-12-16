// SPDX-License-Identifier: GPL-3.0-or-later
//! The process of the unit that holds the user's graphical session for kokeWM (fix 4):
//! `kokewm --hold-graphical-session PID START` lives while the process of the number PID
//! that started at START lives, and ends when it ends, however it ends. A process is named
//! by its number and its start time ([`Process`]): once a process has ended, its number
//! may pass to another one, and a holder that watched the number alone would hold the
//! session for as long as that other process lives (CX4-1).
//!
//! Exit codes: 0 once the process has ended (at once when it had already), 2 on a usage
//! error, 1 when the process cannot be watched.

use std::ffi::OsString;
use std::io;
use std::os::fd::OwnedFd;

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, pidfd_open};

/// The flag that selects the holder.
pub const FLAG: &str = "--hold-graphical-session";

const USAGE: i32 = 2;

/// A process, by its number and its start time (clock ticks after boot, field 22 of
/// `/proc/<pid>/stat`): unlike the number alone, never another process.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    pid: u32,
    start: u64,
}

impl Process {
    /// The process that has the number `pid` now.
    pub(crate) fn of(pid: u32) -> io::Result<Self> {
        let stat = std::fs::read(format!("/proc/{pid}/stat"))?;
        let start = start_time(&stat).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("no start time in /proc/{pid}/stat"),
            )
        })?;
        Ok(Self { pid, start })
    }

    /// This process.
    pub(crate) fn this() -> io::Result<Self> {
        Self::of(std::process::id())
    }

    #[cfg(test)]
    pub(crate) fn named(pid: u32, start: u64) -> Self {
        Self { pid, start }
    }

    pub(crate) fn pid(self) -> u32 {
        self.pid
    }

    /// The holder's arguments for this process, after kokewm's own path.
    pub(crate) fn holder_args(self) -> [OsString; 3] {
        [
            FLAG.into(),
            self.pid.to_string().into(),
            self.start.to_string().into(),
        ]
    }

    /// The process that the holder's arguments ([`Self::holder_args`]) name, or `None`.
    fn from_args(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        if args.next()? != FLAG {
            return None;
        }
        let pid: u32 = args.next()?.to_str()?.parse().ok()?;
        let start: u64 = args.next()?.to_str()?.parse().ok()?;
        let valid = pid > 0 && i32::try_from(pid).is_ok();
        (valid && args.next().is_none()).then_some(Self { pid, start })
    }
}

/// The start time in a `/proc/<pid>/stat` line: its 22nd field, counted past the process's
/// name, which is in parentheses and may hold spaces and parentheses itself.
fn start_time(stat: &[u8]) -> Option<u64> {
    let after_name = &stat[stat.iter().rposition(|&b| b == b')')? + 1..];
    let start = std::str::from_utf8(after_name)
        .ok()?
        .split_ascii_whitespace()
        .nth(22 - 3)?;
    start.parse().ok()
}

/// Runs the holder on `args` (the program's name first): the exit code to end with. Errors
/// go to standard error (the unit's journal).
pub fn main(args: impl IntoIterator<Item = OsString>) -> i32 {
    // Neither a `pgrep -x kokewm` nor a person takes the holder for kokewm. The name is
    // cosmetic: a failure to set it changes nothing else.
    let _ = rustix::thread::set_name(c"kokewm-hold");
    let Some(process) = Process::from_args(args.into_iter().skip(1)) else {
        eprintln!("usage: kokewm {FLAG} PID START");
        return USAGE;
    };
    match wait_for_end(process) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("kokewm {FLAG}: cannot watch process {}: {e}", process.pid);
            1
        }
    }
}

/// Waits until `process` has ended; returns at once when it already has, also when its
/// number is another process's now.
fn wait_for_end(process: Process) -> io::Result<()> {
    let pid = i32::try_from(process.pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let pidfd = match pidfd_open(pid, PidfdFlags::empty()) {
        Ok(pidfd) => pidfd,
        Err(Errno::SRCH) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    // The pidfd is `process`'s when the number's process still has its start time now:
    // `process` held the number from its start until this read, so also when the pidfd was
    // opened. From here on the kernel keeps the pidfd's process, whatever the number does.
    match Process::of(process.pid) {
        Ok(now) if now == process => wait_readable(&pidfd),
        Ok(_) => Ok(()),
        Err(e) if is_gone(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Whether reading a process's `/proc` entry failed because the process is gone (reaped,
/// before the open or between the open and the read).
fn is_gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(Errno::SRCH.raw_os_error())
}

/// Waits until `pidfd` is readable: its process has ended.
fn wait_readable(pidfd: &OwnedFd) -> io::Result<()> {
    let mut fds = [PollFd::new(pidfd, PollFlags::IN)];
    loop {
        match poll(&mut fds, None) {
            Ok(_) if !fds[0].revents().is_empty() => return Ok(()),
            Ok(_) | Err(Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::io;
    use std::process::{Child, Command};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::time::Duration;

    use super::{FLAG, Process, start_time, wait_for_end};

    /// How long a wait that must end may take, on a machine busy with a gate.
    const ENDS_WITHIN: Duration = Duration::from_secs(10);

    /// A child that sleeps until it is killed (at its drop at the latest).
    struct Sleeper(Child);

    impl Sleeper {
        fn start() -> Self {
            Self(Command::new("sleep").arg("60").spawn().expect("sleep"))
        }

        fn pid(&self) -> u32 {
            self.0.id()
        }

        /// Kills and reaps it.
        fn end(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// Waits for `process` on a thread of its own: its result comes on the receiver.
    fn wait_on_a_thread(process: Process) -> Receiver<io::Result<()>> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(wait_for_end(process));
        });
        receiver
    }

    #[test]
    fn the_wait_lasts_while_the_process_lives_and_ends_with_it() {
        let mut watched = Sleeper::start();
        let process = Process::of(watched.pid()).expect("the sleeper's stat");

        let ended = wait_on_a_thread(process);
        let early = ended.recv_timeout(Duration::from_millis(300));
        assert!(matches!(early, Err(RecvTimeoutError::Timeout)), "{early:?}");
        watched.end();

        let ended = ended.recv_timeout(ENDS_WITHIN);
        assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    }

    /// CX4R-1: the wait ends when the process ends, before anyone reaps it. Its number is
    /// still taken then (by the zombie, with the same start time), as it would be by a
    /// process that took the number again: a wait on the number alone would not end.
    #[test]
    fn the_wait_ends_before_the_process_is_reaped() {
        let mut watched = Sleeper::start();
        let process = Process::of(watched.pid()).expect("the sleeper's stat");
        let ended = wait_on_a_thread(process);
        let early = ended.recv_timeout(Duration::from_millis(300));
        assert!(matches!(early, Err(RecvTimeoutError::Timeout)), "{early:?}");

        watched.0.kill().expect("the sleeper killed");
        let ended = ended.recv_timeout(ENDS_WITHIN);

        assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
        assert_eq!(
            Process::of(watched.pid()).ok(),
            Some(process),
            "the unreaped sleeper still holds the number"
        );
    }

    /// CX4-1: the number is another process's now (the process it named ended, and the number
    /// was used again): the wait ends at once, while the process of that number lives on.
    #[test]
    fn a_number_another_process_took_is_not_waited_on() {
        let taker = Sleeper::start();
        let now = Process::of(taker.pid()).expect("the sleeper's stat");
        // The process the number named before started earlier.
        let earlier = Process::named(now.pid, now.start - 1);

        let ended = wait_on_a_thread(earlier).recv_timeout(ENDS_WITHIN);

        assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
        assert_eq!(
            Process::of(taker.pid()).ok(),
            Some(now),
            "the taker lives on"
        );
    }

    #[test]
    fn a_process_that_has_ended_is_not_waited_on() {
        let mut watched = Sleeper::start();
        let process = Process::of(watched.pid()).expect("the sleeper's stat");
        watched.end();

        let ended = wait_on_a_thread(process).recv_timeout(ENDS_WITHIN);

        assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    }

    /// The name may hold spaces and parentheses: the fields are counted past its last `)`.
    #[test]
    fn the_start_time_is_read_past_the_name() {
        let stat = b"4242 (a b) (c) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 \
            987654 1000 100 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 3 0 0 0 0 0\n";
        assert_eq!(start_time(stat), Some(987_654));

        for unreadable in [
            &b"4242 a b S 1"[..],
            b"4242 (a) S 1 4242 4242 0 -1",
            b"4242 (a) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 x 1000",
        ] {
            assert_eq!(start_time(unreadable), None, "{unreadable:?}");
        }
    }

    #[test]
    fn the_holder_reads_back_the_arguments_it_is_given() {
        let process = Process::named(4242, 987_654);

        assert_eq!(
            process.holder_args(),
            [FLAG, "4242", "987654"].map(OsString::from)
        );
        assert_eq!(
            Process::from_args(process.holder_args().into_iter()),
            Some(process)
        );
        for refused in [
            &[][..],
            &[FLAG],
            &[FLAG, "4242"],
            &[FLAG, "x", "1"],
            &[FLAG, "0", "1"],
            &[FLAG, "4294967295", "1"],
            &[FLAG, "4242", "-1"],
            &[FLAG, "4242", "1", "more"],
            &["--other", "4242", "1"],
        ] {
            assert_eq!(
                Process::from_args(refused.iter().map(OsString::from)),
                None,
                "{refused:?}"
            );
        }
    }
}
