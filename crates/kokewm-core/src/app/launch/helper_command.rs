// SPDX-License-Identifier: GPL-3.0-or-later
//! Helper commands (ADR-014 decision 2, ADR-020 decision 3; M3-0 Z19): short commands kokeWM
//! runs and waits for, such as busctl and systemctl. They start as clients do (the
//! attributes of [`super`]: an empty signal mask, the default SIGINT, SIGTERM and SIGPIPE,
//! a process group of their own, no fd but the standard ones), read /dev/null, and write
//! through pipes kokeWM reads while it waits. One that has not ended by its deadline is
//! killed (SIGKILL to its group, and to itself, which may have left it) and reaped; so is one
//! whose output cannot be followed. One whose deadline passed before its start is not
//! started, and its start waits for the trampoline (`launch::spawn_program_within`) until
//! the deadline at most.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use nix::errno::Errno;
use nix::spawn::PosixSpawnFileActions;
use nix::sys::signal::{Signal, kill, killpg};
use nix::sys::wait::waitpid;
use nix::unistd::Pid;
use rustix::event::{PollFd, PollFlags, Timespec};

use super::{Program, SpawnError, c_string, spawn_attr, spawn_program_within};
use crate::app::clock::MonotonicClock;

/// What a helper command wrote, and how it ended.
#[derive(Debug)]
pub(crate) struct HelperOutput {
    /// How it ended.
    pub(crate) status: ExitStatus,
    /// What it wrote to its standard output.
    pub(crate) stdout: Vec<u8>,
    /// What it wrote to its standard error.
    pub(crate) stderr: Vec<u8>,
}

/// A helper command did not run to its end. Whatever happened, it is not left running nor
/// unreaped.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HelperError {
    /// It could not be started.
    #[error(transparent)]
    Start(#[from] SpawnError),
    /// Its standard input (/dev/null) or the pipes of its output could not be made.
    #[error("cannot make the command's standard input and output: {0}")]
    Stdio(#[source] io::Error),
    /// Its output or its end could not be read, or it wrote more than
    /// [`OUTPUT_LIMIT`] bytes to one of them.
    #[error("cannot follow the command: {0}")]
    Follow(#[source] io::Error),
    /// It had not ended by its deadline.
    #[error("the command did not end in time")]
    Timeout,
}

/// The most a helper command may write to its standard output, and to its error.
const OUTPUT_LIMIT: usize = 1 << 20;
/// How long the waiting thread sleeps at most between two looks at whether it ended.
const STEP: Duration = Duration::from_millis(2);

/// Runs the helper command `argv` (the program searched in kokeWM's `PATH`) with exactly
/// the variables `env`, and returns what it wrote with how it ended. The calling thread
/// waits for it until `deadline` (kokeWM's monotonic clock): one that has not ended by then
/// is [`HelperError::Timeout`], and so is one whose deadline passed before it started (it is
/// not started). On any error it is killed (SIGKILL to its group and to itself) and reaped.
pub(crate) fn run_helper<K, V>(
    argv: &[OsString],
    env: impl IntoIterator<Item = (K, V)>,
    deadline: MonoTime,
) -> Result<HelperOutput, HelperError>
where
    K: AsRef<OsStr>,
    V: AsRef<OsStr>,
{
    let left = deadline.saturating_duration_since(MonotonicClock.now());
    if left.is_zero() {
        return Err(HelperError::Timeout);
    }
    let program = argv.first().ok_or(SpawnError::EmptyCommand)?;
    let program = c_string(program.as_bytes())?;
    let args = argv
        .iter()
        .map(|arg| c_string(arg.as_bytes()))
        .collect::<Result<Vec<_>, _>>()?;
    let envp = env
        .into_iter()
        .map(|(key, value)| {
            let (key, value) = (key.as_ref().as_bytes(), value.as_ref().as_bytes());
            c_string(&[key, b"=", value].concat())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let stdin = rustix::fs::open(
        "/dev/null",
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .and_then(above_stdio)
    .map_err(|e| HelperError::Stdio(e.into()))?;
    let (stdout, stdout_end) = helper_pipe()?;
    let (stderr, stderr_end) = helper_pipe()?;
    let mut actions = PosixSpawnFileActions::init().map_err(SpawnError::Spawn)?;
    for (fd, standard) in [(&stdin, 0), (&stdout_end, 1), (&stderr_end, 2)] {
        actions
            .add_dup2(fd.as_raw_fd(), standard)
            .map_err(SpawnError::Spawn)?;
    }
    let attr = spawn_attr().map_err(SpawnError::Spawn)?;
    let pid = spawn_program_within(
        Program::Searched(&program),
        &mut actions,
        &[],
        &attr,
        &args,
        &envp,
        left,
    )?;
    // The child holds its own ends now: the pipes end with it.
    drop((stdin, stdout_end, stderr_end));
    let mut helper = RunningHelper::new(pid);
    let mut outputs = [HelperPipe::new(stdout), HelperPipe::new(stderr)];
    loop {
        for output in &mut outputs {
            output.drain()?;
        }
        if let Some(status) = helper.ended()? {
            for output in &mut outputs {
                output.drain()?;
            }
            let [stdout, stderr] = outputs.map(|output| output.bytes);
            return Ok(HelperOutput {
                status,
                stdout,
                stderr,
            });
        }
        let left = deadline.saturating_duration_since(MonotonicClock.now());
        if left.is_zero() {
            return Err(HelperError::Timeout);
        }
        wait_for_output(&outputs, left.min(STEP))?;
    }
}

/// A pipe for a helper's output: the end kokeWM reads (non-blocking) and the child's end,
/// both close-on-exec and above the standard fds.
fn helper_pipe() -> Result<(OwnedFd, OwnedFd), HelperError> {
    let stdio = |e: rustix::io::Errno| HelperError::Stdio(e.into());
    let (ours, theirs) =
        rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).map_err(stdio)?;
    let (ours, theirs) = (
        above_stdio(ours).map_err(stdio)?,
        above_stdio(theirs).map_err(stdio)?,
    );
    rustix::fs::fcntl_setfl(&ours, rustix::fs::OFlags::NONBLOCK).map_err(stdio)?;
    Ok((ours, theirs))
}

/// `fd`, moved above the standard fds if it is one of them (kokeWM may have been started
/// with one closed): a child's `dup2` onto its standard fds must not overwrite another of
/// the fds it is handed, nor leave one close-on-exec.
fn above_stdio(fd: OwnedFd) -> rustix::io::Result<OwnedFd> {
    if fd.as_raw_fd() > 2 {
        return Ok(fd);
    }
    rustix::io::fcntl_dupfd_cloexec(&fd, 3)
}

/// A started helper, killed (SIGKILL to its group) and reaped when dropped before it ended.
struct RunningHelper {
    pid: Pid,
    reaped: bool,
}

impl RunningHelper {
    fn new(pid: Pid) -> Self {
        Self { pid, reaped: false }
    }

    /// How it ended, once it has (reaped then); `None` while it runs. A child that is no
    /// longer this process's to wait for (ECHILD) is gone: it is not killed then.
    fn ended(&mut self) -> Result<Option<ExitStatus>, HelperError> {
        let pid = rustix::process::Pid::from_raw(self.pid.as_raw())
            .expect("posix_spawn returns a positive pid");
        match rustix::process::waitpid(Some(pid), rustix::process::WaitOptions::NOHANG) {
            Ok(waited) => Ok(waited.map(|(_, status)| {
                self.reaped = true;
                ExitStatus::from_raw(status.as_raw())
            })),
            Err(e) => {
                self.reaped = e == rustix::io::Errno::CHILD;
                Err(HelperError::Follow(e.into()))
            }
        }
    }
}

impl Drop for RunningHelper {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        // Its group: what it started dies with it, and lets go of the pipes. Itself too: it
        // leads its group but not its session, and may have moved to another group. An
        // unreaped child's pid is not reused.
        if let Err(e) = killpg(self.pid, Signal::SIGKILL) {
            tracing::debug!(pid = self.pid.as_raw(), %e, "cannot kill a helper command's group");
        }
        let _ = kill(self.pid, Signal::SIGKILL);
        loop {
            match waitpid(self.pid, None) {
                Err(Errno::EINTR) => {}
                Err(e) => {
                    tracing::warn!(pid = self.pid.as_raw(), %e, "cannot reap a helper command");
                    break;
                }
                Ok(_) => break,
            }
        }
    }
}

/// The read end of a helper's output pipe and what came through it so far.
struct HelperPipe {
    fd: Option<OwnedFd>,
    bytes: Vec<u8>,
}

impl HelperPipe {
    fn new(fd: OwnedFd) -> Self {
        Self {
            fd: Some(fd),
            bytes: Vec::new(),
        }
    }

    /// Reads what the pipe holds now; at its end (every writer closed it) the pipe is
    /// closed. More than [`OUTPUT_LIMIT`] bytes in all is an error.
    fn drain(&mut self) -> Result<(), HelperError> {
        let Some(fd) = &self.fd else {
            return Ok(());
        };
        let mut chunk = [0_u8; 16 * 1024];
        loop {
            match rustix::io::read(fd, &mut chunk) {
                Ok(0) => {
                    self.fd = None;
                    return Ok(());
                }
                Ok(n) => {
                    if self.bytes.len() + n > OUTPUT_LIMIT {
                        return Err(HelperError::Follow(io::Error::other(format!(
                            "more than {OUTPUT_LIMIT} bytes of output"
                        ))));
                    }
                    self.bytes.extend_from_slice(&chunk[..n]);
                }
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(HelperError::Follow(e.into())),
            }
        }
    }
}

/// Waits up to `timeout` for output on the pipes still open (sleeps that long without any).
fn wait_for_output(outputs: &[HelperPipe], timeout: Duration) -> Result<(), HelperError> {
    let mut fds: Vec<PollFd<'_>> = outputs
        .iter()
        .filter_map(|output| output.fd.as_ref())
        .map(|fd| PollFd::new(fd, PollFlags::IN))
        .collect();
    let timeout =
        Timespec::try_from(timeout).map_err(|e| HelperError::Follow(io::Error::other(e)))?;
    match rustix::event::poll(&mut fds, Some(&timeout)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(e) => Err(HelperError::Follow(e.into())),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::time::Duration;

    use koke_time::{Clock as _, MonoTime};
    use nix::errno::Errno;
    use nix::sys::signal::{SigSet, SigmaskHow, Signal, kill, pthread_sigmask};
    use nix::unistd::Pid;

    use super::{HelperError, run_helper};
    use crate::app::clock::MonotonicClock;
    use crate::app::launch::SpawnError;

    /// The argv of `sh -c script`.
    fn sh(script: &str) -> Vec<OsString> {
        ["/bin/sh", "-c", script].map(OsString::from).to_vec()
    }

    /// A deadline `ms` milliseconds from now.
    fn in_ms(ms: u64) -> MonoTime {
        MonotonicClock
            .now()
            .checked_add(Duration::from_millis(ms))
            .expect("a deadline")
    }

    /// A `/proc/<pid>/status` signal mask line, `name` including its colon.
    fn status_mask(status: &str, name: &str) -> u64 {
        let line = status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .unwrap_or_else(|| panic!("no {name} in {status:?}"));
        u64::from_str_radix(line.trim(), 16).unwrap()
    }

    /// Bits of /proc/<pid>/status signal masks: signal n is bit n - 1.
    fn has_signal(mask: u64, signal: Signal) -> bool {
        mask & (1 << (signal as i32 - 1)) != 0
    }

    /// Z19 (ADR-014, ADR-020 decision 3): a helper command starts as clients do, with an
    /// empty signal mask whatever the starting thread blocks (kokeWM's loop blocks SIGINT,
    /// SIGTERM, SIGHUP and SIGCHLD).
    #[test]
    fn a_helper_command_runs_with_an_empty_signal_mask() {
        let blocked = SigSet::from_iter([
            Signal::SIGINT,
            Signal::SIGTERM,
            Signal::SIGHUP,
            Signal::SIGCHLD,
        ]);
        let mut previous = SigSet::empty();
        pthread_sigmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut previous)).unwrap();

        let ran = run_helper(
            &sh("grep -E '^(SigBlk|SigIgn)' /proc/self/status"),
            std::env::vars_os(),
            in_ms(10_000),
        );
        pthread_sigmask(SigmaskHow::SIG_SETMASK, Some(&previous), None).unwrap();

        let status = String::from_utf8(ran.unwrap().stdout).unwrap();
        assert_eq!(status_mask(&status, "SigBlk:"), 0, "{status}");
        let ignored = status_mask(&status, "SigIgn:");
        for signal in [Signal::SIGINT, Signal::SIGTERM, Signal::SIGPIPE] {
            assert!(!has_signal(ignored, signal), "{signal} ignored: {status}");
        }
    }

    /// Z19: what a helper command writes to its standard output and error, and how it
    /// ended, come back; so does more output than a pipe holds.
    #[test]
    fn a_helper_commands_output_and_status_come_back() {
        let ran = run_helper(
            &sh("printf out; printf err >&2; exit 3"),
            std::env::vars_os(),
            in_ms(10_000),
        )
        .unwrap();

        assert_eq!(ran.stdout, b"out");
        assert_eq!(ran.stderr, b"err");
        assert_eq!(ran.status.code(), Some(3));

        let long = run_helper(
            &sh("head -c 300000 /dev/zero"),
            std::env::vars_os(),
            in_ms(10_000),
        )
        .unwrap();
        assert!(long.status.success(), "{:?}", long.status);
        assert_eq!(long.stdout.len(), 300_000);
    }

    /// Z19: a helper command reads /dev/null and gets the environment given, nothing of
    /// kokeWM's own.
    #[test]
    fn a_helper_command_gets_dev_null_and_the_environment_given() {
        let path = std::env::var_os("PATH").expect("a PATH");
        let env = [
            (OsString::from("PATH"), path),
            (
                OsString::from("KOKEWM_TEST_HELPER"),
                OsString::from("given"),
            ),
        ];

        let ran = run_helper(
            &sh("readlink /proc/self/fd/0; cat; env"),
            env,
            in_ms(10_000),
        )
        .unwrap();

        let out = String::from_utf8(ran.stdout).unwrap();
        assert_eq!(out.lines().next(), Some("/dev/null"), "{out}");
        assert!(
            out.lines().any(|l| l == "KOKEWM_TEST_HELPER=given"),
            "{out}"
        );
        assert!(
            !out.lines().any(|l| l.starts_with("HOME=")),
            "kokeWM's own HOME: {out}"
        );
    }

    /// Z19: a helper command that has not ended by its deadline is killed (SIGKILL) and
    /// reaped: no zombie is left.
    #[test]
    fn a_helper_command_past_its_deadline_is_killed_and_reaped() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());
        let start = MonotonicClock.now();

        let ran = run_helper(&sh(&script), std::env::vars_os(), in_ms(1_000));

        let took = MonotonicClock.now().saturating_duration_since(start);
        assert!(matches!(ran, Err(HelperError::Timeout)), "{ran:?}");
        assert!(took < Duration::from_secs(5), "it took {took:?}");
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_eq!(
            kill(Pid::from_raw(pid), None),
            Err(Errno::ESRCH),
            "the helper is gone, not a zombie"
        );
    }

    /// F1 (judgment-log 135, J-10114): once kokeWM raised its open-file limit, a helper
    /// command gets the soft limit kokeWM was started with, and a missing one is still the
    /// start's error. Run alone: it records a trampoline for its process.
    #[test]
    fn a_helper_command_gets_the_soft_limit_kokewm_was_started_with() {
        crate::testkit::own_process::run_alone(
            module_path!(),
            "a_helper_command_gets_the_soft_limit_kokewm_was_started_with",
            || {
                let dir = tempfile::tempdir().unwrap();
                crate::app::fd_limit::record_test_trampoline(dir.path(), 1000);

                let ran = run_helper(&sh("ulimit -Sn"), std::env::vars_os(), in_ms(10_000));

                let ran = ran.unwrap();
                assert!(ran.status.success(), "{ran:?}");
                assert_eq!(ran.stdout, b"1000\n");
                let missing = [OsString::from("kokewm-test-no-such-program")];
                assert!(matches!(
                    run_helper(&missing, std::env::vars_os(), in_ms(10_000)),
                    Err(HelperError::Start(SpawnError::Spawn(Errno::ENOENT)))
                ));
            },
        );
    }

    /// Where the helper of [`a_helper_that_left_its_group_is_killed_at_its_deadline`] writes,
    /// and the switch that makes it act.
    const LEAVER_DIR: &str = "KOKEWM_TEST_HELPER_LEAVER_DIR";
    /// The process group it moves into.
    const LEAVER_GROUP: &str = "KOKEWM_TEST_HELPER_LEAVER_GROUP";

    /// The helper of [`a_helper_that_left_its_group_is_killed_at_its_deadline`]: moves into
    /// the group [`LEAVER_GROUP`] names, writes its pid to `moved`, and 8 s later `late`.
    /// Does nothing unless that test runs it.
    #[test]
    #[ignore = "run as a helper command by a_helper_that_left_its_group_is_killed_at_its_deadline"]
    fn a_helper_that_leaves_its_group() {
        let Some(dir) = std::env::var_os(LEAVER_DIR) else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let group: i32 = std::env::var(LEAVER_GROUP).unwrap().parse().unwrap();
        nix::unistd::setpgid(Pid::from_raw(0), Pid::from_raw(group)).unwrap();
        std::fs::write(dir.join("moved"), std::process::id().to_string()).unwrap();
        std::thread::sleep(Duration::from_secs(8));
        std::fs::write(dir.join("late"), "").unwrap();
    }

    /// G1c-launch-6 (W8): a helper that left its process group (into the test's) and has not
    /// ended by its deadline (4 s) is killed all the same, and reaped: the caller does not
    /// wait for its end (it would write `late` 8 s after it moved).
    #[test]
    fn a_helper_that_left_its_group_is_killed_at_its_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let helper = "app::launch::helper_command::tests::a_helper_that_leaves_its_group";
        let argv = [
            exe.into_os_string(),
            "--exact".into(),
            helper.into(),
            "--ignored".into(),
            "--test-threads=1".into(),
        ];
        let env = std::env::vars_os().chain([
            (LEAVER_DIR.into(), dir.path().into()),
            (
                LEAVER_GROUP.into(),
                nix::unistd::getpgrp().as_raw().to_string().into(),
            ),
        ]);

        let ran = run_helper(&argv, env, in_ms(4_000));

        assert!(matches!(ran, Err(HelperError::Timeout)), "{ran:?}");
        let moved = std::fs::read_to_string(dir.path().join("moved"))
            .expect("the premise: the helper moved before its deadline");
        assert!(
            !dir.path().join("late").exists(),
            "the caller waited for the helper's end"
        );
        assert_eq!(
            kill(Pid::from_raw(moved.parse().unwrap()), None),
            Err(Errno::ESRCH),
            "the helper is gone, not a zombie"
        );
    }

    /// The trampolines' argument files in `dir` (`fd_limit::record_test_trampoline`'s): one
    /// for each process started through it.
    fn trampoline_starts(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with("trampoline-args.")
            })
            .count()
    }

    /// G1c-launch-3 (W8): a helper whose deadline passed before it started is not started:
    /// a timeout, and nothing went through the trampoline. Run alone: it records a trampoline
    /// for its process.
    #[test]
    fn a_helper_past_its_deadline_before_its_start_is_not_started() {
        crate::testkit::own_process::run_alone(
            module_path!(),
            "a_helper_past_its_deadline_before_its_start_is_not_started",
            || {
                let dir = tempfile::tempdir().unwrap();
                crate::app::fd_limit::record_test_trampoline(dir.path(), 1000);
                let mark = dir.path().join("mark");
                let passed = MonotonicClock.now();

                let ran = run_helper(
                    &sh(&format!("echo ran > '{}'", mark.display())),
                    std::env::vars_os(),
                    passed,
                );

                assert!(matches!(ran, Err(HelperError::Timeout)), "{ran:?}");
                assert_eq!(trampoline_starts(dir.path()), 0, "started");
                assert!(!mark.exists(), "it ran");
            },
        );
    }

    /// G1c-launch-3 (W8): a helper's start does not wait past its deadline for a trampoline
    /// that tells nothing (here: one that sleeps 3 s, writes `late` and ends): the helper
    /// times out at its deadline (1 s), and the trampoline is killed. Run alone: it records a
    /// scripted trampoline.
    #[test]
    fn a_helpers_start_waits_for_its_trampoline_until_the_deadline_at_most() {
        crate::testkit::own_process::run_alone(
            module_path!(),
            "a_helpers_start_waits_for_its_trampoline_until_the_deadline_at_most",
            || {
                let dir = tempfile::tempdir().unwrap();
                let late = dir.path().join("late");
                crate::app::fd_limit::record_scripted_trampoline(
                    dir.path(),
                    &format!("sleep 3\n: > '{}'", late.display()),
                );

                let ran = run_helper(&sh("true"), std::env::vars_os(), in_ms(1_000));

                assert!(matches!(ran, Err(HelperError::Timeout)), "{ran:?}");
                assert!(!late.exists(), "the start waited past the deadline");
            },
        );
    }

    /// Z19: a helper that cannot start is the start's error.
    #[test]
    fn a_missing_helper_command_is_a_start_error() {
        let missing = [OsString::from("kokewm-test-no-such-program")];

        let ran = run_helper(&missing, std::env::vars_os(), in_ms(10_000));

        assert!(
            matches!(
                ran,
                Err(HelperError::Start(SpawnError::Spawn(Errno::ENOENT)))
            ),
            "{ran:?}"
        );
        assert!(matches!(
            run_helper(&[], std::env::vars_os(), in_ms(10_000)),
            Err(HelperError::Start(SpawnError::EmptyCommand))
        ));
    }
}
