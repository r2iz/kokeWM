// SPDX-License-Identifier: GPL-3.0-or-later
//! The checking child's runs of SPIRV-Tools (m7-plan 4.7): `spirv-opt` with the R2S passes
//! and `spirv-val --target-env vulkan1.3`, each at the absolute path kokeWM resolved and
//! handed the child (`super::tool_paths`, J-7223; a child started without them, as tests
//! start the tools, finds them in its `PATH`), started with
//! nix's `posix_spawn` (ADR-014's Z19 addendum: no `pre_exec`) under the lowered limits of
//! [`super::limits`], reading the words from a memfd and writing to pipes the child reads.

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsRawFd as _, OwnedFd};

use nix::spawn::{
    PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags, posix_spawn, posix_spawnp,
};
use nix::sys::signal::{SigSet, Signal};
use rustix::event::{PollFd, PollFlags};
use rustix::process::{Pid, WaitOptions};

use super::limits::{self, Limits};
use super::reason::LOG_BYTES;
use koke_gpu::spirv_bounds::MAX_WORDS;

/// R2S (m7-plan 4.7, J-5446 as its verifier amended it): normalizes, inlines and unrolls,
/// clamps each runtime index into a composite (CX15-1: an index past an array reads an
/// element within it), then folds what the unrolling left, strips what is not semantic and
/// compacts the ids.
pub(super) const R2S: [&CStr; 20] = [
    c"--target-env=vulkan1.3",
    c"--convert-to-sampled-image=0:0 0:1",
    c"--merge-return",
    c"--inline-entry-points-exhaustive",
    c"--eliminate-dead-functions",
    c"--private-to-local",
    c"--scalar-replacement=0",
    c"--ssa-rewrite",
    c"--ccp",
    c"--loop-unroll",
    c"--graphics-robust-access",
    c"--simplify-instructions",
    c"--eliminate-dead-branches",
    c"--merge-blocks",
    c"--local-redundancy-elimination",
    c"--simplify-instructions",
    c"--eliminate-dead-code-aggressive",
    c"--strip-debug",
    c"--strip-nonsemantic",
    c"--compact-ids",
];

/// A tool the child runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    /// `spirv-opt` with R2S, words in and out.
    Optimizer,
    /// `spirv-val --target-env vulkan1.3`, words in, a verdict out.
    Validator,
}

impl Tool {
    fn program(self) -> &'static CStr {
        match self {
            Self::Optimizer => c"spirv-opt",
            Self::Validator => c"spirv-val",
        }
    }

    /// The absolute path kokeWM handed the child for it, if any.
    fn path(self) -> Option<CString> {
        let name = match self {
            Self::Optimizer => super::tool_paths::OPTIMIZER_ENV,
            Self::Validator => super::tool_paths::VALIDATOR_ENV,
        };
        let path = std::env::var_os(name)?;
        let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
        (bytes.first() == Some(&b'/'))
            .then(|| CString::new(bytes).ok())
            .flatten()
    }

    fn args(self) -> Vec<&'static CStr> {
        let mut args = vec![self.program()];
        match self {
            Self::Optimizer => {
                args.extend(R2S);
                args.extend([c"-", c"-o", c"-"]);
            }
            Self::Validator => args.extend([c"--target-env", c"vulkan1.3", c"-"]),
        }
        args
    }

    /// The most standard output kept: the optimizer's is the words (more is a refusal),
    /// the validator's goes to the log.
    fn output_limit(self) -> usize {
        match self {
            Self::Optimizer => MAX_WORDS * 4,
            Self::Validator => LOG_BYTES,
        }
    }
}

/// How a tool's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ToolRun {
    /// It exited with 0; what it wrote to its standard output.
    Done(Vec<u8>),
    /// It exited with another status: it refused the words. What it wrote, for the log (one
    /// that wrote nothing: which tool, and its status).
    Refused(String),
    /// A signal ended it (its CPU limit, an allocation past its address space): its limits.
    OutOfBudget(String),
    /// It is not in the `PATH` (or cannot be run).
    Missing,
    /// The optimizer wrote more than the most words a shader may have.
    TooLong,
}

/// The tools the child runs.
pub(super) trait Tools {
    /// Runs `tool` on `input` until it ends.
    fn run(&self, tool: Tool, input: &[u8]) -> ToolRun;
}

/// The installed tools, started under `limits` (lowered around each start), or under the
/// caller's own limits when `None` (only tests run them so: lowering the limits of a test
/// process would starve its other threads).
#[derive(Debug)]
pub(super) struct SpawnedTools {
    pub(super) limits: Option<Limits>,
}

impl Tools for SpawnedTools {
    fn run(&self, tool: Tool, input: &[u8]) -> ToolRun {
        match self.spawn_and_wait(tool, input) {
            Ok(run) => run,
            Err(Start::Missing) => ToolRun::Missing,
            Err(Start::Failed(e)) => ToolRun::OutOfBudget(format!(
                "{} could not be run: {e}",
                tool.program().to_string_lossy()
            )),
        }
    }
}

/// A tool could not be started.
enum Start {
    Missing,
    Failed(io::Error),
}

impl From<io::Error> for Start {
    fn from(e: io::Error) -> Self {
        Self::Failed(e)
    }
}

impl From<rustix::io::Errno> for Start {
    fn from(e: rustix::io::Errno) -> Self {
        Self::Failed(e.into())
    }
}

impl SpawnedTools {
    fn spawn_and_wait(&self, tool: Tool, input: &[u8]) -> Result<ToolRun, Start> {
        let stdin = input_memfd(input)?;
        let (stdout, stdout_end) = pipe()?;
        let (stderr, stderr_end) = pipe()?;
        let mut actions = PosixSpawnFileActions::init().map_err(errno)?;
        for (fd, standard) in [(&stdin, 0), (&stdout_end, 1), (&stderr_end, 2)] {
            actions.add_dup2(fd.as_raw_fd(), standard).map_err(errno)?;
        }
        let attr = tool_attr().map_err(errno)?;
        let args = tool.args();
        let env = tool_env();
        let path = tool.path();
        let pid = {
            let _lowered = self.limits.map(limits::lower).transpose()?;
            match &path {
                Some(path) => posix_spawn(path.as_c_str(), &actions, &attr, &args, &env),
                None => posix_spawnp(tool.program(), &actions, &attr, &args, &env),
            }
        };
        let pid = match pid {
            Ok(pid) => pid,
            Err(nix::errno::Errno::ENOENT | nix::errno::Errno::EACCES) => {
                return Err(Start::Missing);
            }
            Err(e) => return Err(errno(e).into()),
        };
        drop((stdin, stdout_end, stderr_end));
        let pid = Pid::from_raw(pid.as_raw()).expect("posix_spawn returns a positive pid");
        let mut out = Capture::new(stdout, tool.output_limit());
        let mut err = Capture::new(stderr, LOG_BYTES);
        let mut too_long = false;
        while out.fd.is_some() || err.fd.is_some() {
            wait_readable(&out, &err)?;
            out.drain()?;
            err.drain()?;
            if out.overflowed && tool == Tool::Optimizer && !too_long {
                too_long = true;
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
        }
        let status = loop {
            match rustix::process::waitpid(Some(pid), WaitOptions::empty()) {
                Ok(Some((_, status))) => break status,
                Ok(None) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
        };
        let log = || {
            let mut log = String::from_utf8_lossy(&err.bytes).into_owned();
            if tool == Tool::Validator {
                log.push_str(&String::from_utf8_lossy(&out.bytes));
            }
            log
        };
        Ok(if too_long {
            ToolRun::TooLong
        } else if let Some(signal) = status.terminating_signal() {
            ToolRun::OutOfBudget(format!(
                "{} ended by signal {signal}: {}",
                tool.program().to_string_lossy(),
                log()
            ))
        } else if status.exit_status() == Some(0) {
            ToolRun::Done(out.bytes)
        } else {
            let log = log();
            // A tool that refuses without a word (spirv-opt's sampled-image conversion, J-7585)
            // says which and how it ended.
            ToolRun::Refused(if log.trim().is_empty() {
                format!(
                    "{} exited {} without a message",
                    tool.program().to_string_lossy(),
                    status.exit_status().unwrap_or_default()
                )
            } else {
                log
            })
        })
    }
}

/// A memfd holding `input`, at its start: a tool's standard input, which cannot block the
/// child as a pipe would while it reads the tool's output.
pub(super) fn input_memfd(input: &[u8]) -> io::Result<OwnedFd> {
    let fd = rustix::fs::memfd_create("kokewm-spirv", rustix::fs::MemfdFlags::CLOEXEC)?;
    let mut written = 0;
    while written < input.len() {
        match rustix::io::write(&fd, &input[written..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => written += n,
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    rustix::fs::seek(&fd, rustix::fs::SeekFrom::Start(0))?;
    Ok(fd)
}

fn errno(e: nix::errno::Errno) -> io::Error {
    io::Error::from_raw_os_error(e as i32)
}

/// A tool starts with an empty signal mask and the default handling of the signals its
/// limits and its pipes send, in the child's process group (so that kokeWM's kill of the
/// group takes it too).
fn tool_attr() -> nix::Result<PosixSpawnAttr> {
    let mut attr = PosixSpawnAttr::init()?;
    attr.set_flags(
        PosixSpawnFlags::POSIX_SPAWN_SETSIGMASK | PosixSpawnFlags::POSIX_SPAWN_SETSIGDEF,
    )?;
    attr.set_sigmask(&SigSet::empty())?;
    attr.set_sigdefault(&SigSet::from_iter([
        Signal::SIGINT,
        Signal::SIGTERM,
        Signal::SIGPIPE,
        Signal::SIGXCPU,
    ]))?;
    Ok(attr)
}

/// A tool gets the child's `PATH` and nothing else.
fn tool_env() -> Vec<CString> {
    std::env::var_os("PATH")
        .and_then(|path| {
            let mut entry = b"PATH=".to_vec();
            entry.extend_from_slice(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()));
            CString::new(entry).ok()
        })
        .into_iter()
        .collect()
}

/// A pipe for a tool's output: the child's end (non-blocking) and the tool's, both
/// close-on-exec (the tool's is duplicated onto its standard fd).
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (ours, theirs) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    rustix::fs::fcntl_setfl(&ours, rustix::fs::OFlags::NONBLOCK)?;
    Ok((ours, theirs))
}

/// What came through a pipe, up to a limit; the rest is read and dropped.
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

    fn drain(&mut self) -> io::Result<()> {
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
                    let room = self.limit.saturating_sub(self.bytes.len());
                    self.bytes.extend_from_slice(&chunk[..n.min(room)]);
                    self.overflowed |= n > room;
                }
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// Waits until either open pipe has something to read or has ended.
fn wait_readable(out: &Capture, err: &Capture) -> io::Result<()> {
    let mut fds: Vec<PollFd<'_>> = [out, err]
        .into_iter()
        .filter_map(|c| c.fd.as_ref())
        .map(|fd| PollFd::new(fd, PollFlags::IN))
        .collect();
    match rustix::event::poll(&mut fds, None) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(e) => Err(e.into()),
    }
}
