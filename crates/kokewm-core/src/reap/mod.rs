// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs a command as a child subreaper and ends the processes it leaves behind.
//!
//! `kokewm --reap-leftovers REPORT -- COMMAND [ARGS...]`: the TTY and nested scripts run
//! kokewm under it (R-03 of M2's Codex review). The processes kokewm started and left
//! (clients that outlive it, a kokewm KILLed at its limit) are orphaned to the reaper, which
//! ends them when the command has ended: TERM to each and to the group it leads, KILL after
//! a grace, in rounds until none is left. It signals only its own unreaped children, each
//! through a pidfd, so a number that another process took is never signalled (the scripts
//! used to signal the process groups their log named by number).
//!
//! While the command runs, TERM, INT and HUP sent to the reaper reach the command (a
//! signal the reaper started with ignored stays ignored: bash's background jobs ignore INT),
//! and USR1 KILLs the command's process group (or the command, when it leads none). REPORT
//! gets a line per signal to a leftover; it is written empty first, and stays so when
//! nothing was left or the command could not start. The reaper
//! exits as the command did: its exit code, or 128 + the signal that ended it; 127 when the
//! command cannot start, 2 on a usage error, 1 when it cannot do its work (among others when
//! it started with SIGCHLD ignored: it starts nothing then).

mod leftovers;
mod procfs;

use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nix::spawn::{PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags, posix_spawnp};
use nix::sys::signal::{SigSet, Signal as NixSignal};
use rustix::io::Errno;
use rustix::process::{
    Pid, PidfdFlags, Signal, WaitOptions, WaitStatus, getpgid, getpid, kill_process_group,
    pidfd_open, pidfd_send_signal, set_child_subreaper, wait,
};

use self::leftovers::{Ended, Patience, end_leftovers};
use self::procfs::ProcChildren;

/// The flag that selects the reaper.
pub const FLAG: &str = "--reap-leftovers";

/// The leftovers' patience: 2 s from TERM to KILL, as the scripts gave the client groups.
const PATIENCE: Patience = Patience {
    grace: Duration::from_secs(2),
    after_kill: Duration::from_secs(5),
    rounds: 4,
};
/// The signals passed on to the command, unless ignored at the start.
const PASSED_ON: [NixSignal; 3] = [NixSignal::SIGTERM, NixSignal::SIGINT, NixSignal::SIGHUP];
/// The exit code of a command that cannot start (as a shell's).
const CANNOT_START: i32 = 127;
const USAGE: i32 = 2;

/// Why the reaper could not do its work.
#[derive(Debug, thiserror::Error)]
enum ReapError {
    #[error("usage: kokewm {FLAG} REPORT -- COMMAND [ARGS...]")]
    Usage,
    #[error("cannot become a child subreaper: {0}")]
    Subreaper(#[source] io::Error),
    #[error("cannot read the signals ignored at the start: {0}")]
    Ignored(#[source] io::Error),
    /// The kernel reaps the children of a process that ignores SIGCHLD and tells it nothing:
    /// the end of the command would never be seen.
    #[error("started with SIGCHLD ignored, it cannot see the command end")]
    ChildSignalIgnored,
    #[error("cannot block the signals it waits for: {0}")]
    Block(#[source] nix::Error),
    #[error("cannot start {command:?}: {source}")]
    Start {
        command: OsString,
        #[source]
        source: io::Error,
    },
    #[error("cannot wait for the command: {0}")]
    Wait(#[source] io::Error),
    #[error("cannot end the leftovers: {0}")]
    Leftovers(#[source] io::Error),
    #[error("cannot write the report {}: {source}", path.display())]
    Report {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// What to run, and where the report goes.
#[derive(Debug, PartialEq)]
struct Request {
    report: PathBuf,
    command: Vec<OsString>,
}

impl Request {
    /// `--reap-leftovers REPORT -- COMMAND [ARGS...]`, after the program's name.
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, ReapError> {
        if args.next().as_deref() != Some(FLAG.as_ref()) {
            return Err(ReapError::Usage);
        }
        let report = args
            .next()
            .filter(|r| !r.is_empty())
            .ok_or(ReapError::Usage)?;
        if args.next().as_deref() != Some("--".as_ref()) {
            return Err(ReapError::Usage);
        }
        let command: Vec<OsString> = args.collect();
        if command.is_empty() {
            return Err(ReapError::Usage);
        }
        Ok(Self {
            report: report.into(),
            command,
        })
    }
}

/// Runs the reaper on `args` (the program's name first): the exit code to end with. Errors
/// go to standard error.
pub fn main(args: impl IntoIterator<Item = OsString>) -> i32 {
    let outcome = Request::parse(args.into_iter().skip(1)).and_then(run);
    match outcome {
        Ok(code) => code,
        Err(e) => {
            eprintln!("kokewm {FLAG}: {e}");
            match e {
                ReapError::Usage => USAGE,
                ReapError::Start { .. } => CANNOT_START,
                _ => 1,
            }
        }
    }
}

fn run(request: Request) -> Result<i32, ReapError> {
    // The report is there however the run goes (empty until something is left).
    write_report(&request.report, &[])?;
    // Neither a `pgrep -x kokewm` nor a person takes the reaper for kokewm. The name is
    // cosmetic: a failure to set it changes nothing else.
    let _ = rustix::thread::set_name(c"kokewm-reap");
    set_child_subreaper(Some(getpid())).map_err(|e| ReapError::Subreaper(e.into()))?;
    let ignored = ignored_at_start().map_err(ReapError::Ignored)?;
    if ignored.contains(NixSignal::SIGCHLD) {
        return Err(ReapError::ChildSignalIgnored);
    }
    let passed_on: Vec<NixSignal> = PASSED_ON
        .into_iter()
        .filter(|s| !ignored.contains(*s))
        .collect();
    let mut waited: SigSet = passed_on.iter().copied().collect();
    waited.add(NixSignal::SIGCHLD);
    if !ignored.contains(NixSignal::SIGUSR1) {
        waited.add(NixSignal::SIGUSR1);
    }
    waited.thread_block().map_err(ReapError::Block)?;

    let pid = start(&request.command).map_err(|source| ReapError::Start {
        command: request.command[0].clone(),
        source,
    })?;
    // The command is an unreaped child: its pidfd is its own.
    let pidfd = pidfd_open(pid, PidfdFlags::empty()).map_err(|e| ReapError::Wait(e.into()))?;
    let status = loop {
        let signal = waited.wait().map_err(|e| ReapError::Wait(e.into()))?;
        match signal {
            NixSignal::SIGCHLD => {
                if let Some(status) = reap_until(pid).map_err(ReapError::Wait)? {
                    break status;
                }
            }
            NixSignal::SIGUSR1 => kill_command(pid, &pidfd),
            other => pass_on(&pidfd, other),
        }
    };

    let mut report = Vec::new();
    let ended =
        end_leftovers(&mut ProcChildren, PATIENCE, &mut report).map_err(ReapError::Leftovers)?;
    write_report(&request.report, &report)?;
    if let Ended::NotAll(n) = ended {
        eprintln!("kokewm {FLAG}: {n} leftovers still run (see the report)");
    }
    Ok(exit_code(status.exit_status(), status.terminating_signal()))
}

/// Starts `command` (searched in `PATH`) with this process's environment, descriptors,
/// process group and signal dispositions, but an empty signal mask: the reaper blocks the
/// signals it waits for, and a mask is inherited (std's `Command` keeps it).
fn start(command: &[OsString]) -> io::Result<Pid> {
    let c_string = |s: &OsStr| {
        CString::new(s.as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let argv = command
        .iter()
        .map(|a| c_string(a))
        .collect::<io::Result<Vec<_>>>()?;
    let envp = std::env::vars_os()
        .map(|(key, value)| {
            let mut pair = key;
            pair.push("=");
            pair.push(value);
            c_string(&pair)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let mut attr = PosixSpawnAttr::init()?;
    attr.set_flags(PosixSpawnFlags::POSIX_SPAWN_SETSIGMASK)?;
    attr.set_sigmask(&SigSet::empty())?;
    let pid = posix_spawnp(
        &argv[0],
        &PosixSpawnFileActions::init()?,
        &attr,
        &argv,
        &envp,
    )?;
    Ok(Pid::from_raw(pid.as_raw()).expect("a spawned pid is positive"))
}

/// Writes the report `lines` to `path`, a line each.
fn write_report(path: &Path, lines: &[String]) -> Result<(), ReapError> {
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(path, text).map_err(|source| ReapError::Report {
        path: path.to_owned(),
        source,
    })
}

/// Reaps the children that ended; the command's status if it was among them.
fn reap_until(command: Pid) -> io::Result<Option<WaitStatus>> {
    let mut found = None;
    loop {
        match wait(WaitOptions::NOHANG) {
            Ok(Some((pid, status))) if pid == command => found = Some(status),
            Ok(Some(_)) | Err(Errno::INTR) => {}
            Ok(None) | Err(Errno::CHILD) => return Ok(found),
            Err(e) => return Err(e.into()),
        }
    }
}

/// Passes `signal` on to the command (a command that ended meanwhile is no failure).
fn pass_on(pidfd: &OwnedFd, signal: NixSignal) {
    let Some(signal) = Signal::from_named_raw(signal as i32) else {
        return;
    };
    let _ = pidfd_send_signal(pidfd.as_fd(), signal);
}

/// KILLs the command's process group, or the command when it leads none. The command is not
/// reaped yet, so its number names its own group.
fn kill_command(command: Pid, pidfd: &OwnedFd) {
    if getpgid(Some(command)) == Ok(command) {
        let _ = kill_process_group(command, Signal::KILL);
    } else {
        let _ = pidfd_send_signal(pidfd.as_fd(), Signal::KILL);
    }
}

/// The exit code a shell gives a command that exited with `code` or was ended by `signal`.
fn exit_code(code: Option<i32>, signal: Option<i32>) -> i32 {
    match (code, signal) {
        (Some(code), _) => code,
        (None, Some(signal)) => 128 + signal,
        (None, None) => 1,
    }
}

/// The signals among those it handles (and SIGCHLD) that this process started with ignored
/// (`SigIgn` of `/proc/self/status`).
fn ignored_at_start() -> io::Result<SigSet> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let mask = status
        .lines()
        .find_map(|l| l.strip_prefix("SigIgn:"))
        .and_then(|m| u64::from_str_radix(m.trim(), 16).ok())
        .ok_or_else(|| io::Error::other("no SigIgn line in /proc/self/status"))?;
    Ok(PASSED_ON
        .into_iter()
        .chain([NixSignal::SIGUSR1, NixSignal::SIGCHLD])
        .filter(|s| mask & (1 << (*s as i32 - 1)) != 0)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = OsString> {
        list.iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn the_request_is_the_report_and_the_command_after_the_separator() {
        let request = Request::parse(args(&[
            FLAG,
            "dir/cleanup.txt",
            "--",
            "timeout",
            "5s",
            "kokewm",
        ]));
        assert_eq!(
            request.ok(),
            Some(Request {
                report: "dir/cleanup.txt".into(),
                command: ["timeout", "5s", "kokewm"].map(OsString::from).to_vec(),
            })
        );
        for wrong in [
            &[FLAG][..],
            &[FLAG, "r"],
            &[FLAG, "r", "--"],
            &[FLAG, "", "--", "true"],
            &[FLAG, "r", "true"],
            &["--other", "r", "--", "true"],
        ] {
            assert!(
                matches!(Request::parse(args(wrong)), Err(ReapError::Usage)),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn a_command_ended_by_a_signal_exits_as_a_shell_says() {
        assert_eq!(exit_code(Some(7), None), 7);
        assert_eq!(exit_code(None, Some(9)), 137);
        assert_eq!(exit_code(None, Some(15)), 143);
    }
}
