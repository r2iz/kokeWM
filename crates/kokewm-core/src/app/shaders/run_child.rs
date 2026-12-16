// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's run of one checking child (m7-plan 4.7): `kokewm --check-spirv` started from
//! `/proc/self/exe` (the build that is running, even if the file was replaced) with nix's
//! `posix_spawn` (`launch::spawn_program`: through the open-file trampoline once kokeWM
//! raised its limit, judgment-log 135) in a process group of its own, its request in a memfd
//! on its standard input, its answer read from a pipe up to 2 MiB. One that has not ended by
//! its wall deadline (2 s) is killed through its pidfd, its group (its tools) with it, and
//! reaped; one that ended takes its group along too ([`super::spawned`]), and it dies with
//! kokeWM. The calling thread waits: kokeWM calls it from the checker's worker threads only.

use std::ffi::{CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use nix::spawn::{PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags};
use nix::sys::signal::{SigSet, Signal};
use rustix::event::{PollFd, PollFlags, Timespec};
use thiserror::Error;

use super::child::FLAG;
use super::protocol::MAX_ANSWER_BYTES;
use super::reason::LOG_BYTES;
use super::spawned::{Spawned, parent_var};
use super::tool_paths::ToolPaths;
use super::tools::input_memfd;
use crate::app::clock::MonotonicClock;
use crate::app::launch::{Program, spawn_program};

/// How long a child may take, start to answer (freeze table 1.7).
pub(crate) const WALL_DEADLINE: Duration = Duration::from_secs(2);

/// Runs checking children: one call, one child.
pub(crate) trait ChildRun: Send + Sync {
    /// Runs a child on `request` until it ends, and returns its answer's bytes.
    fn run(&self, request: &[u8]) -> Result<Vec<u8>, ChildFailed>;
}

/// A child did not answer. Whatever happened, it is not left running nor unreaped.
#[derive(Debug, Error)]
pub(crate) enum ChildFailed {
    /// It could not be started.
    #[error("cannot start the checking child: {0}")]
    Start(#[source] io::Error),
    /// It had not ended by its deadline.
    #[error("the checking child ran past its {0:?} deadline")]
    Deadline(Duration),
    /// It ended without answering (a signal, its limits, a status other than 0).
    #[error("the checking child ended without an answer: {0}")]
    Ended(String),
    /// It wrote more than an answer may hold.
    #[error("the checking child wrote more than 2 MiB")]
    TooLong,
    /// Its output or its end could not be followed.
    #[error("cannot follow the checking child: {0}")]
    Follow(#[source] io::Error),
}

/// A child program started for each check.
#[derive(Debug)]
pub(crate) struct SpawnedChild {
    program: CString,
    args: Vec<CString>,
    env: Vec<CString>,
    deadline: Duration,
}

impl SpawnedChild {
    /// The running build as the child (`/proc/self/exe --check-spirv`), handed the tools'
    /// absolute paths (its whole environment; J-7223).
    pub(crate) fn this_build(tools: &ToolPaths) -> Self {
        Self {
            env: tools.env(),
            ..Self::new(
                OsStr::new("/proc/self/exe"),
                &[],
                OsStr::new(""),
                WALL_DEADLINE,
            )
        }
    }

    /// `program FLAG args...` as the child, with `path` as its `PATH`.
    pub(crate) fn new(program: &OsStr, args: &[&OsStr], path: &OsStr, deadline: Duration) -> Self {
        let c = |bytes: &[u8]| CString::new(bytes).unwrap_or_default();
        let mut argv = vec![c(b"kokewm"), c(FLAG.as_bytes())];
        argv.extend(args.iter().map(|a| c(a.as_bytes())));
        Self {
            program: c(program.as_bytes()),
            args: argv,
            env: vec![c(&[b"PATH=", path.as_bytes()].concat())],
            deadline,
        }
    }
}

#[cfg(test)]
impl SpawnedChild {
    /// A child that runs `script` under `/bin/sh` (its `$1` is the flag, which it ignores):
    /// the tests' stand-in for a checking child that misbehaves.
    pub(crate) fn shell(script: &str, deadline: Duration) -> Self {
        let mut child = Self::new(
            OsStr::new("/bin/sh"),
            &[],
            &std::env::var_os("PATH").unwrap_or_default(),
            deadline,
        );
        child.args = ["sh", "-c", script, "sh"]
            .into_iter()
            .map(|a| CString::new(a).expect("no NUL"))
            .collect();
        child
    }
}

impl ChildRun for SpawnedChild {
    fn run(&self, request: &[u8]) -> Result<Vec<u8>, ChildFailed> {
        let now = MonotonicClock.now();
        let deadline: MonoTime = now.checked_add(self.deadline).unwrap_or(now);
        let start = |e: io::Error| ChildFailed::Start(e);
        let stdin = input_memfd(request).and_then(above_stdio).map_err(start)?;
        let (stdout, stdout_end) = pipe().map_err(start)?;
        let (stderr, stderr_end) = pipe().map_err(start)?;
        let mut actions = PosixSpawnFileActions::init().map_err(|e| start(e.into()))?;
        for (fd, standard) in [(&stdin, 0), (&stdout_end, 1), (&stderr_end, 2)] {
            actions
                .add_dup2(fd.as_raw_fd(), standard)
                .map_err(|e| start(e.into()))?;
        }
        let attr = child_attr().map_err(|e| start(e.into()))?;
        let mut env = self.env.clone();
        env.push(parent_var());
        let program = Program::At(self.program.as_c_str());
        let pid = spawn_program(program, &mut actions, &[], &attr, &self.args, &env)
            .map_err(|e| start(e.into()))?;
        drop((stdin, stdout_end, stderr_end));
        let mut child = Spawned::new(pid.as_raw()).map_err(ChildFailed::Follow)?;
        let mut out = Capture::new(stdout, MAX_ANSWER_BYTES);
        let mut err = Capture::new(stderr, LOG_BYTES);
        loop {
            out.drain()?;
            err.drain()?;
            if out.overflowed {
                return Err(ChildFailed::TooLong);
            }
            if out.fd.is_none()
                && err.fd.is_none()
                && let Some(status) = child.ended().map_err(ChildFailed::Follow)?
            {
                return match status.exit_status() {
                    Some(0) => Ok(out.bytes),
                    _ => Err(ChildFailed::Ended(format!(
                        "{status:?}: {}",
                        String::from_utf8_lossy(&err.bytes)
                    ))),
                };
            }
            let left = deadline.saturating_duration_since(MonotonicClock.now());
            if left.is_zero() {
                return Err(ChildFailed::Deadline(self.deadline));
            }
            wait(&out, &err, child.pidfd(), left)?;
        }
    }
}

/// The child starts as kokeWM's helper commands do: an empty signal mask, the default
/// handling of the signals that end it, a process group of its own (its tools join it).
fn child_attr() -> nix::Result<PosixSpawnAttr> {
    let mut attr = PosixSpawnAttr::init()?;
    attr.set_flags(
        PosixSpawnFlags::POSIX_SPAWN_SETSIGMASK
            | PosixSpawnFlags::POSIX_SPAWN_SETSIGDEF
            | PosixSpawnFlags::POSIX_SPAWN_SETPGROUP,
    )?;
    attr.set_sigmask(&SigSet::empty())?;
    attr.set_sigdefault(&SigSet::from_iter([
        Signal::SIGINT,
        Signal::SIGTERM,
        Signal::SIGPIPE,
        Signal::SIGXCPU,
    ]))?;
    attr.set_pgroup(nix::unistd::Pid::from_raw(0))?;
    Ok(attr)
}

/// `fd`, moved above the standard fds if it is one of them (kokeWM may have been started
/// with one closed), so that the child's `dup2`s onto them cannot overwrite another.
fn above_stdio(fd: OwnedFd) -> io::Result<OwnedFd> {
    if fd.as_raw_fd() > 2 {
        return Ok(fd);
    }
    Ok(rustix::io::fcntl_dupfd_cloexec(&fd, 3)?)
}

/// A pipe for the child's output: kokeWM's end (non-blocking) and the child's.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (ours, theirs) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    let (ours, theirs) = (above_stdio(ours)?, above_stdio(theirs)?);
    rustix::fs::fcntl_setfl(&ours, rustix::fs::OFlags::NONBLOCK)?;
    Ok((ours, theirs))
}

/// What came through a pipe, up to a limit (past it, `overflowed`).
struct Capture {
    fd: Option<OwnedFd>,
    bytes: Vec<u8>,
    limit: usize,
    overflowed: bool,
}

impl Capture {
    fn new(fd: OwnedFd, limit: usize) -> Self {
        Self {
            fd: Some(fd),
            bytes: Vec::new(),
            limit,
            overflowed: false,
        }
    }

    fn drain(&mut self) -> Result<(), ChildFailed> {
        let Some(fd) = &self.fd else {
            return Ok(());
        };
        let mut chunk = [0_u8; 64 * 1024];
        loop {
            match rustix::io::read(fd, &mut chunk) {
                Ok(0) => {
                    self.fd = None;
                    return Ok(());
                }
                Ok(n) => {
                    let room = self.limit.saturating_sub(self.bytes.len());
                    self.bytes.extend_from_slice(&chunk[..n.min(room)]);
                    if n > room {
                        self.overflowed = true;
                        return Ok(());
                    }
                }
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(ChildFailed::Follow(e.into())),
            }
        }
    }
}

/// Waits up to `timeout` for output on the open pipes or for the child's end.
fn wait(
    out: &Capture,
    err: &Capture,
    pidfd: &OwnedFd,
    timeout: Duration,
) -> Result<(), ChildFailed> {
    let mut fds: Vec<PollFd<'_>> = [out, err]
        .into_iter()
        .filter_map(|c| c.fd.as_ref())
        .chain([pidfd])
        .map(|fd| PollFd::new(fd, PollFlags::IN))
        .collect();
    let timeout =
        Timespec::try_from(timeout).map_err(|e| ChildFailed::Follow(io::Error::other(e)))?;
    match rustix::event::poll(&mut fds, Some(&timeout)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(e) => Err(ChildFailed::Follow(e.into())),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::time::Duration;

    use koke_time::Clock as _;

    use super::{ChildFailed, ChildRun, SpawnedChild};
    use crate::app::clock::MonotonicClock;

    fn sh(script: &str, deadline: Duration) -> SpawnedChild {
        SpawnedChild::shell(script, deadline)
    }

    #[test]
    fn a_child_reads_its_request_and_its_answer_comes_back() {
        let ran = sh("cat; printf done", Duration::from_secs(10)).run(b"request ");
        assert_eq!(ran.unwrap(), b"request done");
    }

    #[test]
    fn a_child_past_its_deadline_is_killed_with_its_group_and_reaped() {
        let dir = tempfile::tempdir().unwrap();
        let pids = dir.path().join("pids");
        let script = format!(
            "sleep 30 & echo $! > '{p}'; echo $$ >> '{p}'; wait",
            p = pids.display()
        );
        let start = MonotonicClock.now();
        let ran = sh(&script, Duration::from_millis(500)).run(b"");
        assert!(matches!(ran, Err(ChildFailed::Deadline(_))), "{ran:?}");
        let took = MonotonicClock.now().saturating_duration_since(start);
        assert!(took < Duration::from_secs(5), "{took:?}");
        for pid in std::fs::read_to_string(&pids).unwrap().lines() {
            let pid = nix::unistd::Pid::from_raw(pid.trim().parse().unwrap());
            // The group's other member is reaped by whoever it was reparented to.
            let gone = (0..100).any(|_| {
                let gone = nix::sys::signal::kill(pid, None) == Err(nix::errno::Errno::ESRCH);
                if !gone {
                    std::thread::sleep(Duration::from_millis(10));
                }
                gone
            });
            assert!(gone, "{pid} is gone");
        }
    }

    /// CX14-3: a child that ends (with an answer or without) while a process of its group
    /// still runs (a tool it started, its fds closed) takes that process with it.
    #[test]
    fn a_child_that_ends_takes_what_its_group_left_running() {
        for (end, answered) in [("exit 0", true), ("exit 3", false)] {
            let dir = tempfile::tempdir().unwrap();
            let pid_file = dir.path().join("pid");
            let script = format!(
                "sleep 30 </dev/null >/dev/null 2>&1 & echo $! > '{p}'; {end}",
                p = pid_file.display()
            );
            let ran = sh(&script, Duration::from_secs(10)).run(b"");
            assert_eq!(ran.is_ok(), answered, "{end}: {ran:?}");
            let pid: i32 = std::fs::read_to_string(&pid_file)
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            assert!(
                crate::app::shaders::spawned::tests::gone_soon(pid),
                "{end}: the group's sleep {pid} is gone"
            );
        }
    }

    #[test]
    fn a_child_that_writes_more_than_an_answer_holds_is_too_long() {
        let ran = sh("head -c 3000000 /dev/zero", Duration::from_secs(10)).run(b"");
        assert!(matches!(ran, Err(ChildFailed::TooLong)), "{ran:?}");
    }

    /// CP-M7-5 verify: a child that floods its standard error past the log's 4 KiB is still
    /// read (it does not block on a full pipe until its deadline) and its answer comes back.
    #[test]
    fn a_child_that_floods_its_standard_error_still_answers() {
        let ran = sh(
            "head -c 4000000 /dev/zero >&2; cat",
            Duration::from_secs(10),
        )
        .run(b"ok");
        assert_eq!(ran.expect("its answer"), b"ok");
    }

    /// CP-M7-5 verify: a child that closes its output and stops is ended by its deadline, and
    /// reaped (no pipe to wait on: its pidfd and the deadline alone).
    #[test]
    fn a_stopped_child_with_its_output_closed_is_ended_by_its_deadline() {
        let start = MonotonicClock.now();
        let ran = sh("exec >&- 2>&-; kill -STOP $$", Duration::from_millis(300)).run(b"");
        assert!(matches!(ran, Err(ChildFailed::Deadline(_))), "{ran:?}");
        let took = MonotonicClock.now().saturating_duration_since(start);
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn a_child_that_fails_has_no_answer() {
        let ran = sh("echo why >&2; exit 3", Duration::from_secs(10)).run(b"");
        match ran {
            Err(ChildFailed::Ended(why)) => assert!(why.contains("why"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    /// J-7223 as choice (d) settled it: the product child gets the tools' absolute paths
    /// that kokeWM resolved, and no `PATH`.
    #[test]
    fn the_product_child_is_this_build_with_its_flag_and_the_tools_paths_alone() {
        let tools = crate::app::shaders::tool_paths::ToolPaths {
            optimizer: "/opt/bin/spirv-opt".into(),
            validator: "/usr/bin/spirv-val".into(),
        };
        let child = SpawnedChild::this_build(&tools);
        assert_eq!(child.program.as_bytes(), b"/proc/self/exe");
        assert_eq!(child.args[1].as_bytes(), b"--check-spirv");
        assert_eq!(
            child.env,
            [
                std::ffi::CString::new("KOKEWM_SPIRV_OPT=/opt/bin/spirv-opt").unwrap(),
                std::ffi::CString::new("KOKEWM_SPIRV_VAL=/usr/bin/spirv-val").unwrap(),
            ]
        );
        assert_eq!(child.deadline, super::WALL_DEADLINE);
    }

    /// F1 (judgment-log 135, J-10114): once kokeWM raised its open-file limit, the checking
    /// child gets the soft limit kokeWM was started with (its own limits are its own). Run
    /// alone: it records a trampoline for its process.
    #[test]
    fn the_checking_child_gets_the_soft_limit_kokewm_was_started_with() {
        crate::testkit::own_process::run_alone(
            module_path!(),
            "the_checking_child_gets_the_soft_limit_kokewm_was_started_with",
            || {
                let dir = tempfile::tempdir().unwrap();
                crate::app::fd_limit::record_test_trampoline(dir.path(), 1000);

                let ran = sh("ulimit -Sn", Duration::from_secs(10)).run(b"");

                assert_eq!(ran.unwrap(), b"1000\n");
            },
        );
    }

    #[test]
    fn a_missing_program_is_a_start_error() {
        let child = SpawnedChild::new(
            OsStr::new("/nonexistent/kokewm"),
            &[],
            OsStr::new("/usr/bin"),
            Duration::from_secs(1),
        );
        assert!(matches!(child.run(b""), Err(ChildFailed::Start(_))));
    }
}
