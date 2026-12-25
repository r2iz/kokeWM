// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's run of one pipeline helper (m7-plan 4.7, J-5560): `kokewm --make-pipeline`
//! started from `/proc/self/exe` with nix's `posix_spawn` (`launch::spawn_program`: through
//! the open-file trampoline once kokeWM raised its limit, judgment-log 135) in a process
//! group of its own, its request in a memfd on its standard input, its answer in a memfd on
//! its fd 3 (the temporary file a blob of several MB comes back in), its standard error read
//! up to 4 KiB. While it runs, kokeWM reads its resident memory (`VmRSS`) and CPU time from
//! `/proc/<pid>` every [`WATCH`] and kills it through its pidfd, its group with it, once it
//! is past its limits or its wall time ([`super::pipeline_helper::HelperLimits`]), and one
//! that ended takes its group along ([`super::spawned`]; it dies with kokeWM); RLIMIT_AS
//! and RLIMIT_DATA are not used (G4 measured them on anv: judgment-log 112). The calling
//! thread waits: kokeWM calls it from its pipeline thread only.

use std::ffi::{CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use nix::spawn::{PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags};
use nix::sys::signal::{SigSet, Signal};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::process::{Pid, WaitStatus};
use thiserror::Error;

use super::pipeline_helper::{ANSWER_MEMFD, FLAG, HelperLimits};
use super::reason::LOG_BYTES;
use super::spawned::{Spawned, parent_var};
use crate::app::clock::MonotonicClock;
use crate::app::launch::{Program, spawn_program};

/// How often a running helper's memory and CPU time are read.
pub(crate) const WATCH: Duration = Duration::from_millis(10);
/// The flag of a process that did not reach its program yet (`PF_FORKNOEXEC` of the kernel's
/// `sched.h`), among those of its `/proc/<pid>/stat`.
const FORKED_NO_EXEC: u64 = 0x40;
/// The `/proc` clock ticks per second of CPU time (`USER_HZ`, 100 on Linux).
const TICKS_PER_SECOND: u64 = 100;

/// Runs pipeline helpers: one call, one helper.
pub(crate) trait HelperRun: Send + Sync {
    /// Runs a helper on `request` until it ends, and returns its answer's bytes (at most
    /// `max_answer`).
    fn run(&self, request: &[u8], max_answer: usize) -> Result<Vec<u8>, HelperFailed>;

    /// Stops the helper that runs now, if any, and every later one at once (its run ends
    /// [`HelperFailed::Stopped`]): the maker is going away.
    fn stop(&self) {}
}

/// Which limit a helper ran past.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    Memory,
    Cpu,
    Wall,
}

/// A helper did not answer. Whatever happened, it is not left running nor unreaped.
#[derive(Debug, Error)]
pub(crate) enum HelperFailed {
    /// It could not be started.
    #[error("cannot start the pipeline helper: {0}")]
    Start(#[source] io::Error),
    /// kokeWM killed it past a limit (peak resident KiB seen).
    #[error("the pipeline helper ran past its {over:?} limit ({peak_kib} KiB at most)")]
    Over { over: Over, peak_kib: u64 },
    /// A signal ended it (the CPU or file size limit's, or a crash).
    #[error("the pipeline helper was killed by signal {signal}: {log}")]
    Signaled { signal: i32, log: String },
    /// It exited without an answer.
    #[error("the pipeline helper exited with {code:?} without an answer: {log}")]
    Exited { code: Option<i32>, log: String },
    /// Its answer was longer than an answer may be.
    #[error("the pipeline helper's answer is too long")]
    TooLong,
    /// kokeWM stopped it (the maker is going away).
    #[error("the pipeline helper was stopped")]
    Stopped,
    /// Its end or its answer could not be followed.
    #[error("cannot follow the pipeline helper: {0}")]
    Follow(#[source] io::Error),
}

/// The helper program started for each pipeline.
#[derive(Debug)]
pub(crate) struct SpawnedHelper {
    program: CString,
    args: Vec<CString>,
    env: Vec<CString>,
    limits: HelperLimits,
    /// Set by [`HelperRun::stop`]: the running helper is killed at its next watch.
    stopped: std::sync::atomic::AtomicBool,
}

/// The variables of kokeWM's environment the helper gets, so that the Vulkan loader finds
/// the same driver and layers kokeWM's device has.
const PASSED: [&str; 3] = [
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_LAYERS_DISABLE",
];

impl SpawnedHelper {
    /// The running build as the helper (`/proc/self/exe --make-pipeline`) under `limits`.
    pub(crate) fn this_build(limits: HelperLimits) -> Self {
        Self::new(OsStr::new("/proc/self/exe"), &[], limits)
    }

    /// `program FLAG args...` as the helper, with Mesa's disk cache off (it compiles cold;
    /// nothing of it lands in the user's cache) and the loader's variables of kokeWM's
    /// environment.
    pub(crate) fn new(program: &OsStr, args: &[&OsStr], limits: HelperLimits) -> Self {
        let c = |bytes: &[u8]| CString::new(bytes).unwrap_or_default();
        let mut argv = vec![c(b"kokewm"), c(FLAG.as_bytes())];
        argv.extend(args.iter().map(|a| c(a.as_bytes())));
        let mut env = vec![
            c(b"MESA_SHADER_CACHE_DISABLE=true"),
            c(b"__GL_SHADER_DISK_CACHE=0"),
        ];
        for name in PASSED {
            if let Some(value) = std::env::var_os(name) {
                env.push(c(&[name.as_bytes(), b"=", value.as_bytes()].concat()));
            }
        }
        Self {
            program: c(program.as_bytes()),
            args: argv,
            env,
            limits,
            stopped: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Adds `NAME=value` to the helper's environment.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn with_env(mut self, name: &str, value: &OsStr) -> Self {
        self.env.push(
            CString::new([name.as_bytes(), b"=", value.as_bytes()].concat()).unwrap_or_default(),
        );
        self
    }

    /// Replaces the arguments (the program's own included).
    #[cfg(test)]
    pub(crate) fn with_args(mut self, args: &[&str]) -> Self {
        self.args = args
            .iter()
            .map(|a| CString::new(*a).unwrap_or_default())
            .collect();
        self
    }
}

impl HelperRun for SpawnedHelper {
    fn stop(&self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn run(&self, request: &[u8], max_answer: usize) -> Result<Vec<u8>, HelperFailed> {
        if self.stopped.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(HelperFailed::Stopped);
        }
        let start = MonotonicClock.now();
        let deadline: MonoTime = start.checked_add(self.limits.wall).unwrap_or(start);
        let failed = |e: io::Error| HelperFailed::Start(e);
        let stdin = memfd("kokewm-pipeline-request", request).map_err(failed)?;
        let answer = memfd(ANSWER_MEMFD, &[]).map_err(failed)?;
        let (stderr, stderr_end) = pipe().map_err(failed)?;
        let null = rustix::fs::open(
            "/dev/null",
            rustix::fs::OFlags::WRONLY | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .map_err(|e| failed(e.into()))
        .and_then(|fd| above_fd3(fd).map_err(failed))?;
        let mut actions = PosixSpawnFileActions::init().map_err(|e| failed(e.into()))?;
        for (fd, standard) in [(&stdin, 0), (&null, 1), (&stderr_end, 2), (&answer, 3)] {
            actions
                .add_dup2(fd.as_raw_fd(), standard)
                .map_err(|e| failed(e.into()))?;
        }
        let attr = helper_attr().map_err(|e| failed(e.into()))?;
        let mut env = self.env.clone();
        env.push(parent_var());
        let program = Program::At(self.program.as_c_str());
        let pid = spawn_program(program, &mut actions, &[3], &attr, &self.args, &env)
            .map_err(|e| failed(e.into()))?;
        drop((stdin, null, stderr_end));
        let mut helper = Spawned::new(pid.as_raw()).map_err(HelperFailed::Follow)?;
        let mut log = Capture::new(stderr);
        let mut peak_kib = 0;
        loop {
            log.drain()?;
            if let Some(status) = helper.ended().map_err(HelperFailed::Follow)? {
                log.drain()?;
                return end(status, &answer, max_answer, log.text());
            }
            if answer_len(&answer)? > max_answer {
                drop(helper);
                return Err(HelperFailed::TooLong);
            }
            let usage = Usage::of(helper.pid());
            peak_kib = peak_kib.max(usage.rss_kib);
            let over = if usage.rss_kib.saturating_mul(1024) > self.limits.rss_bytes {
                Some(Over::Memory)
            } else if usage.cpu_ticks > self.limits.cpu_seconds * TICKS_PER_SECOND {
                Some(Over::Cpu)
            } else if MonotonicClock.now() >= deadline {
                Some(Over::Wall)
            } else {
                None
            };
            if let Some(over) = over {
                drop(helper);
                return Err(HelperFailed::Over { over, peak_kib });
            }
            if self.stopped.load(std::sync::atomic::Ordering::SeqCst) {
                // Its drop kills it (and its group) through its pidfd and reaps it.
                drop(helper);
                return Err(HelperFailed::Stopped);
            }
            wait(&log, helper.pidfd(), WATCH)?;
        }
    }
}

/// What an ended helper left: its answer if it exited with 0.
fn end(
    status: WaitStatus,
    answer: &OwnedFd,
    max_answer: usize,
    log: String,
) -> Result<Vec<u8>, HelperFailed> {
    if let Some(signal) = status.terminating_signal() {
        return Err(HelperFailed::Signaled { signal, log });
    }
    if status.exit_status() != Some(0) {
        return Err(HelperFailed::Exited {
            code: status.exit_status(),
            log,
        });
    }
    let len = answer_len(answer)?;
    if len > max_answer {
        return Err(HelperFailed::TooLong);
    }
    let mut bytes = vec![0; len];
    let mut read = 0;
    while read < len {
        match rustix::io::pread(answer, &mut bytes[read..], read as u64) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(HelperFailed::Follow(e.into())),
        }
    }
    bytes.truncate(read);
    Ok(bytes)
}

/// The bytes in the answer's file so far (a memfd: its pages are not the helper's RSS).
fn answer_len(answer: &OwnedFd) -> Result<usize, HelperFailed> {
    let len = rustix::fs::fstat(answer)
        .map_err(|e| HelperFailed::Follow(e.into()))?
        .st_size;
    usize::try_from(len).map_err(|_| HelperFailed::TooLong)
}

/// What `/proc` says a running process uses.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct Usage {
    rss_kib: u64,
    cpu_ticks: u64,
}

impl Usage {
    /// Of `pid`; zeros for what cannot be read (it may just have ended). The spawn returns a
    /// moment before the helper lets kokeWM's memory go, which it shares until then: that is
    /// not the helper's. What tells it is read first, so that no reading of before passes for
    /// one of after.
    fn of(pid: Pid) -> Self {
        let raw = pid.as_raw_nonzero().get();
        let stat = std::fs::read_to_string(format!("/proc/{raw}/stat")).unwrap_or_default();
        let status = std::fs::read_to_string(format!("/proc/{raw}/status")).unwrap_or_default();
        Self {
            rss_kib: if runs_its_program(&stat) {
                rss_kib(&status)
            } else {
                0
            },
            cpu_ticks: cpu_ticks(&stat),
        }
    }
}

/// `VmRSS` of a `/proc/<pid>/status`, in KiB.
fn rss_kib(status: &str) -> u64 {
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

/// Whether the process of a `/proc/<pid>/stat` runs its own program, not still the image of
/// the one that started it (its flags are field 9).
fn runs_its_program(stat: &str) -> bool {
    stat_field(stat, 9).is_some_and(|flags| flags & FORKED_NO_EXEC == 0)
}

/// `utime + stime` of a `/proc/<pid>/stat` (fields 14 and 15).
fn cpu_ticks(stat: &str) -> u64 {
    stat_field(stat, 14).unwrap_or(0) + stat_field(stat, 15).unwrap_or(0)
}

/// Field `n` (from 4 on) of a `/proc/<pid>/stat`, if it is a number that is not negative. The
/// command in parentheses, field 2, may hold spaces and parentheses itself.
fn stat_field(stat: &str, n: usize) -> Option<u64> {
    let (_, rest) = stat.rsplit_once(')')?;
    // `rest` starts at field 3 (the state).
    rest.split_whitespace().nth(n - 3)?.parse().ok()
}

/// The helper starts as the checking child does: an empty signal mask, the default
/// handling of the signals that end it (its CPU limit's included), a process
/// group of its own.
fn helper_attr() -> nix::Result<PosixSpawnAttr> {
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

/// A memfd holding `bytes`, read from its start, above the standard fds and fd 3 (so that
/// the helper's `dup2`s cannot overwrite another).
fn memfd(name: &str, bytes: &[u8]) -> io::Result<OwnedFd> {
    let fd = rustix::fs::memfd_create(name, rustix::fs::MemfdFlags::CLOEXEC)?;
    let mut written = 0;
    while written < bytes.len() {
        match rustix::io::write(&fd, &bytes[written..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => written += n,
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    rustix::fs::seek(&fd, rustix::fs::SeekFrom::Start(0))?;
    above_fd3(fd)
}

fn above_fd3(fd: OwnedFd) -> io::Result<OwnedFd> {
    if fd.as_raw_fd() > 3 {
        return Ok(fd);
    }
    Ok(rustix::io::fcntl_dupfd_cloexec(&fd, 4)?)
}

/// A pipe for the helper's standard error: kokeWM's end (non-blocking) and the helper's.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (ours, theirs) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    let (ours, theirs) = (above_fd3(ours)?, above_fd3(theirs)?);
    rustix::fs::fcntl_setfl(&ours, rustix::fs::OFlags::NONBLOCK)?;
    Ok((ours, theirs))
}

/// The helper's standard error, up to [`LOG_BYTES`].
struct Capture {
    fd: Option<OwnedFd>,
    bytes: Vec<u8>,
}

impl Capture {
    fn new(fd: OwnedFd) -> Self {
        Self {
            fd: Some(fd),
            bytes: Vec::new(),
        }
    }

    fn drain(&mut self) -> Result<(), HelperFailed> {
        let Some(fd) = &self.fd else {
            return Ok(());
        };
        let mut chunk = [0_u8; 4096];
        loop {
            match rustix::io::read(fd, &mut chunk) {
                Ok(0) => {
                    self.fd = None;
                    return Ok(());
                }
                Ok(n) => {
                    let room = LOG_BYTES.saturating_sub(self.bytes.len());
                    self.bytes.extend_from_slice(&chunk[..n.min(room)]);
                }
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(HelperFailed::Follow(e.into())),
            }
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

/// Waits up to `timeout` for output on the log or for the helper's end.
fn wait(log: &Capture, pidfd: &OwnedFd, timeout: Duration) -> Result<(), HelperFailed> {
    let mut fds: Vec<PollFd<'_>> = log
        .fd
        .iter()
        .chain([pidfd])
        .map(|fd| PollFd::new(fd, PollFlags::IN))
        .collect();
    let timeout =
        Timespec::try_from(timeout).map_err(|e| HelperFailed::Follow(io::Error::other(e)))?;
    match rustix::event::poll(&mut fds, Some(&timeout)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(e) => Err(HelperFailed::Follow(e.into())),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::time::Duration;

    use koke_time::Clock as _;

    use super::{
        HelperFailed, HelperRun, Over, SpawnedHelper, cpu_ticks, rss_kib, runs_its_program,
    };
    use crate::app::clock::MonotonicClock;
    use crate::app::shaders::pipeline_helper::HelperLimits;

    const LIMITS: HelperLimits = HelperLimits {
        rss_bytes: 64 << 20,
        cpu_seconds: 1,
        wall: Duration::from_secs(3),
    };

    /// A helper that runs `script` under `/bin/sh` (fd 3 is its answer file).
    fn sh(script: &str, limits: HelperLimits) -> SpawnedHelper {
        SpawnedHelper::new(OsStr::new("/bin/sh"), &[], limits)
            .with_args(&["sh", "-c", script, "sh"])
    }

    /// F1 (judgment-log 135, J-10114): once kokeWM raised its open-file limit, the pipeline
    /// helper gets the soft limit kokeWM was started with, its answer file still at fd 3. Run
    /// alone: it records a trampoline for its process.
    #[test]
    fn the_pipeline_helper_gets_the_soft_limit_kokewm_was_started_with() {
        crate::testkit::own_process::run_alone(
            module_path!(),
            "the_pipeline_helper_gets_the_soft_limit_kokewm_was_started_with",
            || {
                let dir = tempfile::tempdir().unwrap();
                crate::app::fd_limit::record_test_trampoline(dir.path(), 1000);

                let ran = sh("ulimit -Sn >&3", LIMITS).run(b"", 100);

                assert_eq!(ran.expect("an answer"), b"1000\n");
            },
        );
    }

    #[test]
    fn the_answer_comes_back_through_fd_3() {
        let ran = sh("cat >&3; printf ' and more' >&3; echo noise", LIMITS).run(b"request", 100);
        assert_eq!(ran.expect("an answer"), b"request and more");
    }

    #[test]
    fn an_answer_past_its_cap_is_too_long() {
        let ran = sh("head -c 2000 /dev/zero >&3", LIMITS).run(b"", 1000);
        assert!(matches!(ran, Err(HelperFailed::TooLong)), "{ran:?}");
        // One that keeps writing is killed while it writes.
        let ran = sh("head -c 1000000 /dev/zero >&3; sleep 30", LIMITS).run(b"", 1000);
        assert!(matches!(ran, Err(HelperFailed::TooLong)), "{ran:?}");
    }

    #[test]
    fn a_helper_past_its_memory_is_killed_by_kokewm() {
        let big = sh(
            "exec awk 'BEGIN { s = sprintf(\"%268435456s\", \"\"); print length(s) > \"/dev/fd/3\" }'",
            LIMITS,
        )
        .run(b"", 100);
        assert!(
            matches!(big, Err(HelperFailed::Over { over: Over::Memory, peak_kib }) if peak_kib > 64 << 10),
            "{big:?}"
        );
    }

    #[test]
    fn a_helper_past_its_cpu_time_is_killed() {
        let start = MonotonicClock.now();
        let ran = sh("while :; do :; done", LIMITS).run(b"", 100);
        assert!(
            matches!(
                ran,
                Err(HelperFailed::Over {
                    over: Over::Cpu,
                    ..
                })
            ),
            "{ran:?}"
        );
        assert!(MonotonicClock.now().saturating_duration_since(start) < Duration::from_secs(3));
    }

    #[test]
    fn a_helper_past_its_wall_time_is_killed_with_its_group() {
        let limits = HelperLimits {
            wall: Duration::from_millis(300),
            ..LIMITS
        };
        let ran = sh("sleep 30", limits).run(b"", 100);
        assert!(
            matches!(
                ran,
                Err(HelperFailed::Over {
                    over: Over::Wall,
                    ..
                })
            ),
            "{ran:?}"
        );
    }

    /// CX14-3: a helper that ends while a process of its group still runs takes it along.
    #[test]
    fn a_helper_that_ends_takes_what_its_group_left_running() {
        for end in ["printf x >&3; exit 0", "exit 4"] {
            let dir = tempfile::tempdir().unwrap();
            let pid_file = dir.path().join("pid");
            let script = format!(
                "sleep 30 </dev/null >/dev/null 2>&1 3>&- & echo $! > '{p}'; {end}",
                p = pid_file.display()
            );
            let _ = sh(&script, LIMITS).run(b"", 100);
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
    fn a_helper_killed_by_a_signal_or_failing_has_no_answer() {
        let ran = sh("kill -SEGV $$", LIMITS).run(b"", 100);
        assert!(
            matches!(ran, Err(HelperFailed::Signaled { signal: 11, .. })),
            "{ran:?}"
        );
        let ran = sh("echo why >&2; exit 4", LIMITS).run(b"", 100);
        match ran {
            Err(HelperFailed::Exited { code: Some(4), log }) => assert!(log.contains("why")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_product_helper_is_this_build_with_its_flag_and_mesas_cache_off() {
        let helper = SpawnedHelper::this_build(LIMITS);
        assert_eq!(helper.program.as_bytes(), b"/proc/self/exe");
        assert_eq!(helper.args[1].as_bytes(), b"--make-pipeline");
        assert_eq!(helper.env[0].as_bytes(), b"MESA_SHADER_CACHE_DISABLE=true");
        assert_eq!(helper.env[1].as_bytes(), b"__GL_SHADER_DISK_CACHE=0");
        assert!(
            helper
                .env
                .iter()
                .all(|v| v.as_bytes().starts_with(b"MESA_SHADER_CACHE_DISABLE=")
                    || v.as_bytes().starts_with(b"__GL_SHADER_DISK_CACHE=")
                    || v.as_bytes().starts_with(b"VK_")),
            "{:?}",
            helper.env
        );
    }

    #[test]
    fn proc_fields_are_read() {
        assert_eq!(
            rss_kib("Name:\tx\nVmRSS:\t  12345 kB\nVmHWM:\t1 kB\n"),
            12_345
        );
        assert_eq!(rss_kib("Name:\tx\n"), 0);
        let stat = "123 (a (b) c) R 1 2 3 4 5 6 7 8 9 10 250 50 0 0 20 0 4 0";
        assert_eq!(cpu_ticks(stat), 300);
        assert_eq!(cpu_ticks("garbage"), 0);
        // The flags of kernel 7.3: a process that runs its program, one still to reach it.
        let flags = |flags: u32| format!("123 (a (b) c) R 1 2 3 4 5 {flags} 7 8 9 10 250 50");
        assert!(runs_its_program(&flags(0x0040_0000)));
        assert!(!runs_its_program(&flags(0x0040_0040)));
        assert!(!runs_its_program("garbage"));
    }
}
