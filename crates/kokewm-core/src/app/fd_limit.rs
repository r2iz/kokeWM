// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's open-file limit (judgment-log 135, F1). At its start kokeWM raises its soft
//! `RLIMIT_NOFILE` to the hard limit ([`raise_for_session`], before any thread exists): the
//! fds of its clients' buffers are most of what it holds, and running out of them breaks
//! clients that did nothing wrong. The processes kokeWM starts keep the soft limit kokeWM
//! was started with: once raised, each starts through the trampoline
//! `kokewm --exec-with-open-files SOFT STATUS N PATH... ARGV0 ARGS...`
//! ([`exec_with_open_files`]), which sets that soft limit (the hard one stays) and execs the
//! first of the `N` paths it can as `ARGV0 ARGS...` with its environment, trying them as
//! `posix_spawnp` tries the candidates of `PATH` (M8 R's C6-7: past one whose `execve` says it
//! is not there, ENOENT for a script whose interpreter is gone among them). What stopped a
//! start it tells kokeWM through the pipe it finds at `STATUS` ([`exec_status`]), so that the
//! start fails in kokeWM with that errno, as without the trampoline. The limit and the
//! trampoline are recorded once ([`child_open_files`]) for `launch::spawn_program`, the one way
//! kokeWM starts a process; without a raise nothing is recorded and processes start directly.
//!
//! The trampoline execs through std's `CommandExt::exec`, which gives SIGPIPE back its default
//! handling (Rust's runtime ignores it); the signal mask is the empty one the spawn gave it. So
//! the started process gets what `launch` gives every process. std execs through glibc's
//! `execvp`, which runs a file that is neither a binary nor a `#!` script with `/bin/sh`
//! (`posix_spawnp` refuses it, ENOEXEC). Its exit codes: 127 when no path can be executed, 126
//! when the limit cannot be set (both told to kokeWM), 2 on a usage error. What stopped a
//! start goes to its standard error only when it could not be told (kokeWM logs what it is
//! told), and a failed start blocks SIGPIPE first: a reader gone, kokeWM's or the standard
//! error's, does not end it by the signal (judgment-log 145, W8's G1-own-2 and G1c-launch-4).

mod exec_status;

use std::ffi::{CStr, CString, OsStr, OsString};
use std::io::{self, Write};
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::sync::OnceLock;

use nix::errno::Errno;
use nix::sys::signal::{SigSet, SigmaskHow, Signal, pthread_sigmask};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

use exec_status::StatusEnd;
pub(crate) use exec_status::{ExecStatus, Told};

/// The flag that selects the trampoline.
pub const FLAG: &str = "--exec-with-open-files";
const FLAG_C: &CStr = c"--exec-with-open-files";
/// The trampoline kokeWM starts processes through: the build that runs, even if its file was
/// replaced (as the shaders' children are started).
const THIS_BUILD: &CStr = c"/proc/self/exe";
const USAGE: i32 = 2;
const NO_LIMIT: i32 = 126;
const NO_EXEC: i32 = 127;

/// How the processes kokeWM starts get their open-file limit back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChildOpenFiles {
    /// The soft limit kokeWM was started with.
    pub(crate) soft: u64,
    /// The program that speaks the trampoline's arguments.
    pub(crate) trampoline: CString,
}

impl ChildOpenFiles {
    /// The trampoline's arguments that run the first of `paths` it can (each a path, at least
    /// one) with `args` (its own name first; the first path without one), and tell what
    /// stopped it at the fd `status`.
    pub(crate) fn argv<A: AsRef<CStr>>(
        &self,
        status: RawFd,
        paths: &[CString],
        args: &[A],
    ) -> Vec<CString> {
        let first = paths.first().map_or(c"", CString::as_c_str);
        let (argv0, rest) = match args.split_first() {
            Some((argv0, rest)) => (argv0.as_ref(), rest),
            None => (first, &[][..]),
        };
        let number = |n: String| CString::new(n).expect("digits hold no NUL");
        let numbers = [
            number(self.soft.to_string()),
            number(status.to_string()),
            number(paths.len().to_string()),
        ];
        [c"kokewm", FLAG_C]
            .into_iter()
            .chain(numbers.iter().map(CString::as_c_str))
            .chain(paths.iter().map(CString::as_c_str))
            .chain(std::iter::once(argv0))
            .chain(rest.iter().map(AsRef::as_ref))
            .map(CStr::to_owned)
            .collect()
    }
}

static CHILD_OPEN_FILES: OnceLock<ChildOpenFiles> = OnceLock::new();

/// The soft limit a raise of `limit` sets: its hard limit, when that is above its soft one.
pub(crate) fn raised(limit: Rlimit) -> Option<u64> {
    match (limit.current, limit.maximum) {
        (Some(soft), Some(hard)) if soft < hard => Some(hard),
        _ => None,
    }
}

/// Raises this process's soft open-file limit to its hard one, and records the soft limit it
/// had for the processes it starts. Call once, before any thread (`entry::run`). A limit at
/// its hard one already is left, and nothing is recorded; so is one that cannot be raised
/// (a WARN), whose processes then inherit it unchanged.
pub(crate) fn raise_for_session() {
    let limit = getrlimit(Resource::Nofile);
    let (Some(soft), Some(hard)) = (limit.current, raised(limit)) else {
        tracing::info!(
            soft = %Limit(limit.current),
            hard = %Limit(limit.maximum),
            "the open-file limit is at its hard limit already"
        );
        return;
    };
    let raise = Rlimit {
        current: Some(hard),
        maximum: limit.maximum,
    };
    if let Err(e) = setrlimit(Resource::Nofile, raise) {
        tracing::warn!(soft, hard, %e, "the open-file limit cannot be raised");
        return;
    }
    record(ChildOpenFiles {
        soft,
        trampoline: THIS_BUILD.to_owned(),
    });
    tracing::info!(
        soft_from = soft,
        soft_to = hard,
        hard,
        "the open-file limit is raised; the processes kokeWM starts keep the one it had"
    );
}

fn record(open_files: ChildOpenFiles) {
    if CHILD_OPEN_FILES.set(open_files).is_err() {
        tracing::warn!("the open-file limit was recorded before; the first record stays");
    }
}

/// How the processes kokeWM starts get their open-file limit back: `None` when kokeWM did not
/// raise its own.
pub(crate) fn child_open_files() -> Option<&'static ChildOpenFiles> {
    CHILD_OPEN_FILES.get()
}

/// Records `open_files` as a raise would, in a test run alone in a process of its own
/// (`testkit::own_process`): nowhere else, so that no shared test process starts through a
/// trampoline.
#[cfg(test)]
pub(crate) fn record_for_test(open_files: ChildOpenFiles) {
    assert!(
        crate::testkit::own_process::alone_now(),
        "only a test run alone records the open-file limit"
    );
    record(open_files);
}

/// The variable that names the file of the arguments the test trampoline was given.
#[cfg(test)]
const TEST_TRAMPOLINE_ARGS: &str = "KOKEWM_TEST_TRAMPOLINE_ARGS";

/// Records a trampoline for the tests run alone that start processes, with `soft` as the
/// limit: a shell script in `dir` that runs this test binary as the ignored test
/// `tests::test_trampoline` (kokeWM's trampoline, [`exec_with_open_files`]) on its arguments.
/// It writes them to a file in `dir` (named by [`TEST_TRAMPOLINE_ARGS`], which the started
/// program inherits), after the number of the fd where it keeps its standard output (63, or
/// 62 if that is the status's) while the test binary's report goes to /dev/null. The
/// two-digit redirection needs Bash: dash treats the digits as another argument.
#[cfg(test)]
pub(crate) fn record_test_trampoline(dir: &Path, soft: u64) {
    use std::os::unix::fs::PermissionsExt as _;
    let script = dir.join("trampoline");
    let exe = std::env::current_exe().expect("the test binary's path");
    std::fs::write(
        &script,
        format!(
            "#!/bin/bash\n\
             args='{dir}/trampoline-args.'$$\n\
             kept=63\n\
             [ \"$3\" = 63 ] && kept=62\n\
             printf '%s\\0' \"$kept\" \"$@\" >\"$args\" || exit 2\n\
             export {TEST_TRAMPOLINE_ARGS}=\"$args\"\n\
             eval \"exec '{exe}' --exact app::fd_limit::tests::test_trampoline --ignored \
             --test-threads=1 $kept>&1 >/dev/null\"\n",
            dir = dir.display(),
            exe = exe.display(),
        ),
    )
    .expect("the test trampoline");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("the test trampoline runs");
    let trampoline = CString::new(script.as_os_str().as_bytes()).expect("a path without NUL");
    record_for_test(ChildOpenFiles { soft, trampoline });
}

/// Records the shell script `body` (in `dir`) as the trampoline, for the tests run alone
/// whose trampoline acts otherwise than kokeWM's: it gets the trampoline's arguments (the
/// status's fd is `$3`) and runs no program unless it execs one.
#[cfg(test)]
pub(crate) fn record_scripted_trampoline(dir: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let script = dir.join("scripted-trampoline");
    std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).expect("the scripted trampoline");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("the scripted trampoline runs");
    let trampoline = CString::new(script.as_os_str().as_bytes()).expect("a path without NUL");
    record_for_test(ChildOpenFiles {
        soft: 1000,
        trampoline,
    });
}

/// Runs the trampoline on `args` (the program's name first): sets the soft open-file limit
/// and execs the first of the paths it can. Returns only on a failure, the exit code to end
/// with, once it told kokeWM the errno ([`tell_failure`]); the error goes to standard error
/// only when it could not be told. A write that fails is passed over.
pub fn exec_with_open_files(args: impl IntoIterator<Item = OsString>) -> i32 {
    let Some(call) = Call::parse(args.into_iter().skip(1)) else {
        let _ = writeln!(
            io::stderr(),
            "usage: kokewm {FLAG} SOFT STATUS N PATH... ARGV0 [ARGS...] (N paths, each with a \
             '/')"
        );
        return USAGE;
    };
    let status = StatusEnd::take(call.status);
    let hard = getrlimit(Resource::Nofile).maximum;
    let limit = Rlimit {
        current: Some(call.soft),
        maximum: hard,
    };
    if let Err(e) = setrlimit(Resource::Nofile, limit) {
        if !tell_failure(status, Errno::from_raw(e.raw_os_error())) {
            let _ = writeln!(
                io::stderr(),
                "kokewm {FLAG}: cannot set the open-file limit to {}: {e}",
                call.soft
            );
        }
        return NO_LIMIT;
    }
    let errno = exec_first(&call.paths, |path| {
        std::process::Command::new(path)
            .arg0(&call.argv0)
            .args(&call.args)
            .exec()
    });
    if !tell_failure(status, errno) {
        let _ = writeln!(
            io::stderr(),
            "kokewm {FLAG}: cannot run {}: {}",
            Path::new(&call.argv0).display(),
            io::Error::from(errno)
        );
    }
    NO_EXEC
}

/// Tells kokeWM, through `status`, the errno that stopped the start; false when it could not.
/// SIGPIPE is blocked first: a tried exec left it at its default, and a reader gone (kokeWM's,
/// or the standard error's) must not end the trampoline before its exit code.
fn tell_failure(status: Option<StatusEnd>, errno: Errno) -> bool {
    let _ = pthread_sigmask(
        SigmaskHow::SIG_BLOCK,
        Some(&SigSet::from(Signal::SIGPIPE)),
        None,
    );
    status.is_some_and(|status| status.tell(errno))
}

/// Execs the first of `paths` that `exec` (which returns only on a failure) can, trying them
/// as `posix_spawnp` (glibc's `__execvpex`) tries the candidates of `PATH`: past one whose
/// exec says it is not there or not reachable (ENOENT, ENOTDIR, ESTALE, ENODEV, ETIMEDOUT) or
/// may not be run (EACCES), stopped by any other answer. Returns the errno of the start:
/// EACCES when one was denied and none ran, else the last exec's.
fn exec_first(paths: &[OsString], mut exec: impl FnMut(&OsStr) -> io::Error) -> Errno {
    let mut denied = false;
    let mut last = Errno::ENOENT;
    for path in paths {
        last = exec(path)
            .raw_os_error()
            .map_or(Errno::EINVAL, Errno::from_raw);
        match last {
            Errno::EACCES => denied = true,
            Errno::ENOENT | Errno::ENOTDIR | Errno::ESTALE | Errno::ENODEV | Errno::ETIMEDOUT => {}
            _ => return last,
        }
    }
    if denied { Errno::EACCES } else { last }
}

/// The trampoline's arguments, after the program's name.
struct Call {
    soft: u64,
    status: RawFd,
    paths: Vec<OsString>,
    argv0: OsString,
    args: Vec<OsString>,
}

impl Call {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        if args.next()? != FLAG {
            return None;
        }
        let soft = args.next()?.to_str()?.parse().ok()?;
        let status = args
            .next()?
            .to_str()?
            .parse()
            .ok()
            .filter(|&fd: &RawFd| fd > 2)?;
        let count: usize = args.next()?.to_str()?.parse().ok().filter(|&n| n > 0)?;
        // Paths, never names std would search in the started process's PATH.
        let paths = (0..count)
            .map(|_| args.next().filter(|path| path.as_bytes().contains(&b'/')))
            .collect::<Option<Vec<_>>>()?;
        let argv0 = args.next()?;
        Some(Self {
            soft,
            status,
            paths,
            argv0,
            args: args.collect(),
        })
    }
}

/// A limit as the log writes it: a number, or `unlimited`.
struct Limit(Option<u64>);

impl std::fmt::Display for Limit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(limit) => write!(f, "{limit}"),
            None => f.write_str("unlimited"),
        }
    }
}

#[cfg(test)]
mod tests;
