// SPDX-License-Identifier: GPL-3.0-or-later
//! Starting clients: an allowlisted environment with the session's variables (m2-plan
//! 3.37), and `posix_spawn` with an empty signal mask, default handlers for SIGINT, SIGTERM
//! and SIGPIPE, and a process group of its own. A started process may get a connection of
//! its own: one end of a socket pair as `WAYLAND_SOCKET` (or, for a channel that is not
//! Wayland, as the variable the link names), the other for the compositor.
//!
//! A started process keeps no fd but its standard ones and those handed to it: every other
//! fd is closed in it, those kokeWM inherited without close-on-exec too (flock(1)'s lock,
//! say), as kokeWM's own are close-on-exec ([`close_other_fds`]).
//!
//! Short helper commands (busctl, systemctl) start the same way and are waited for, with
//! their output read through pipes and a deadline ([`helper_command`]).
//!
//! Every process kokeWM starts goes through [`spawn_program`]: once kokeWM raised its
//! open-file limit, it starts through the trampoline that gives it back the soft limit kokeWM
//! was started with (`app::fd_limit`; judgment-log 135), and that tells what stopped a start,
//! so that it fails here as without the trampoline (M8 R's C6-7).

pub(crate) mod helper_command;
#[cfg(test)]
pub(crate) mod test_child;

use std::ffi::{CStr, CString, OsStr, OsString};
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use nix::errno::Errno;
use nix::spawn::{
    PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags, posix_spawn, posix_spawnp,
};
use nix::sys::signal::{SigSet, Signal, kill, killpg};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;

use super::entry::{LaunchError, LaunchErrorKind};
use super::fd_limit;

/// Host variables a client may see. Every XDG base directory: fcitx5 keeps its dictionaries
/// and its learning in the session's, not under HOME (the sessions give it copies there).
/// An explicit system bus too: a client of a session given one (a test's sandbox) must not
/// fall back to the system's (m3-plan 3 の 47).
const PASSED_VARS: [&str; 13] = [
    "HOME",
    "PATH",
    "USER",
    "LANG",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_DATA_DIRS",
    "TERM",
    "DBUS_SESSION_BUS_ADDRESS",
    "DBUS_SYSTEM_BUS_ADDRESS",
];
/// Host variables with this prefix are passed too.
const PASSED_PREFIX: &str = "LC_";
/// Toolkits are pointed at Wayland so that none falls back to the host's X server.
const TOOLKIT_VARS: [(&str, &str); 3] = [
    ("GDK_BACKEND", "wayland"),
    ("QT_QPA_PLATFORM", "wayland"),
    ("SDL_VIDEODRIVER", "wayland"),
];
/// What every child is told of the session it runs in (3.37): kokeWM as the desktop, a
/// Wayland session (xdg-desktop-portal-gnome serves no portal without it: m3-plan P7), and
/// fcitx5 as the input method of the X and Qt clients.
const SESSION_VARS: [(&str, &str); 4] = [
    ("XDG_CURRENT_DESKTOP", "kokeWM"),
    ("XDG_SESSION_TYPE", "wayland"),
    ("XMODIFIERS", "@im=fcitx"),
    ("QT_IM_MODULES", "wayland;fcitx"),
];
/// The cursor theme and size children are told unless the runtime sets kokeWM's own
/// (`Runtime::client_env`).
const CURSOR_VARS: [(&str, &str); 2] = [("XCURSOR_THEME", "default"), ("XCURSOR_SIZE", "24")];
/// The session's variables (3.37), in the table's order: what [`ClientEnv::session_vars`]
/// gives, for the import into the user's service managers (`app::env_import`).
const SESSION_KEYS: [&str; 8] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "XCURSOR_THEME",
    "XCURSOR_SIZE",
    "XMODIFIERS",
    "QT_IM_MODULES",
];
const SHELL: &CStr = c"/bin/sh";
/// The `PATH` a program is searched in when kokeWM has none (glibc's).
const DEFAULT_PATH: &[u8] = b"/bin:/usr/bin";
/// The fd a child with a connection of its own finds it at (`WAYLAND_SOCKET=3`).
const CHILD_SOCKET_FD: RawFd = 3;

/// The environment of a client. Pure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClientEnv {
    vars: Vec<(OsString, OsString)>,
}

impl ClientEnv {
    /// Keeps the allowlisted variables of `vars` and points the client at `socket`.
    pub(crate) fn from_host(
        vars: impl IntoIterator<Item = (OsString, OsString)>,
        socket: &OsStr,
    ) -> Self {
        let passed = vars.into_iter().filter(|(key, _)| {
            PASSED_VARS.iter().any(|&p| key == p)
                || key.as_bytes().starts_with(PASSED_PREFIX.as_bytes())
        });
        let set = std::iter::once(("WAYLAND_DISPLAY".into(), socket.to_owned())).chain(
            TOOLKIT_VARS
                .iter()
                .chain(&SESSION_VARS)
                .chain(&CURSOR_VARS)
                .map(|&(key, value)| (key.into(), value.into())),
        );
        Self {
            vars: passed.chain(set).collect(),
        }
    }

    /// Sets `key` to `value`, replacing the value it had (the cursor kokeWM draws; `DISPLAY`
    /// once there is an X display).
    pub(crate) fn set(&mut self, key: impl Into<OsString>, value: impl Into<OsString>) {
        let key = key.into();
        self.vars.retain(|(k, _)| *k != key);
        self.vars.push((key, value.into()));
    }

    /// Every variable, in the order the child gets them.
    pub(crate) fn vars(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        self.vars
            .iter()
            .map(|(key, value)| (key.as_os_str(), value.as_os_str()))
    }

    /// The session's variables (3.37) this environment sets, in the table's order.
    pub(crate) fn session_vars(&self) -> Vec<(OsString, OsString)> {
        SESSION_KEYS
            .iter()
            .filter_map(|&key| self.vars.iter().find(|(k, _)| k == key).cloned())
            .collect()
    }

    /// The `KEY=value` strings, with `extra` added.
    fn envp(&self, extra: Option<(&str, String)>) -> Result<Vec<CString>, SpawnError> {
        let extra = extra.map(|(key, value)| (OsString::from(key), OsString::from(value)));
        self.vars
            .iter()
            .chain(&extra)
            .map(|(key, value)| c_string(&[key.as_bytes(), b"=", value.as_bytes()].concat()))
            .collect()
    }
}

/// A process could not be started.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SpawnError {
    /// The command has no program.
    #[error("the command is empty")]
    EmptyCommand,
    /// An argument or a variable holds a NUL byte.
    #[error("an argument or a variable holds a NUL byte")]
    Nul,
    /// The socket pair of the connection could not be made.
    #[error("cannot make the client's socket pair: {0}")]
    Socket(#[source] io::Error),
    /// A socket to pass could not be readied.
    #[error("cannot pass a socket to the process: {0}")]
    Pass(#[source] io::Error),
    /// The compositor's fds, to close in the process, could not be listed.
    #[error("cannot list the compositor's fds: {0}")]
    Fds(#[source] io::Error),
    /// `posix_spawn` failed (a missing program is ENOENT), or the trampoline told that the
    /// program could not be run.
    #[error("cannot start the process: {0}")]
    Spawn(#[source] Errno),
    /// The pipe through which the trampoline tells what stopped a start could not be made.
    #[error("cannot make the trampoline's status pipe: {0}")]
    Status(#[source] io::Error),
}

impl From<SpawnError> for io::Error {
    /// The errno of a spawn that failed (ENOENT for a missing program), or the error of what
    /// readied it.
    fn from(e: SpawnError) -> Self {
        match e {
            SpawnError::Spawn(errno) => errno.into(),
            SpawnError::Socket(e)
            | SpawnError::Pass(e)
            | SpawnError::Fds(e)
            | SpawnError::Status(e) => e,
            SpawnError::EmptyCommand | SpawnError::Nul => io::Error::other(e),
        }
    }
}

/// How a started process reaches the compositor.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    /// Through the listening socket named by `WAYLAND_DISPLAY`, as any client.
    Display,
    /// Through a connection of its own: the child finds its end of a socket pair at fd 3
    /// (`WAYLAND_SOCKET=3`), the only fd it gets above standard error but the passed
    /// sockets; the compositor gets the other end.
    Socket,
    /// Through the listening socket, as any client, with a channel to the compositor
    /// besides (the policy host's): the child finds its end of a socket pair at fd 3, named
    /// by this variable (`KOKE_POLICY_FD=3`), the only fd it gets above standard error but
    /// the passed sockets; the compositor gets the other end.
    Channel(&'static str),
}

/// A started process.
#[derive(Debug)]
pub(crate) struct Started {
    /// Its pid, which is also its process group's.
    pub(crate) pid: Pid,
    /// The compositor's end of its connection, with [`Link::Socket`] or [`Link::Channel`].
    pub(crate) socket: Option<UnixStream>,
}

/// The fd a child finds the `index`th of the sockets passed to it at: after
/// [`CHILD_SOCKET_FD`], which its link may take (`-listenfd 4`).
pub(crate) fn passed_fd(index: usize) -> RawFd {
    CHILD_SOCKET_FD + 1 + RawFd::try_from(index).expect("a handful of passed sockets")
}

/// Starts `argv` (the program searched in `PATH`) with `env`, in a process group of its
/// own, reaching the compositor as `link` says.
pub(crate) fn start(argv: &[String], env: &ClientEnv, link: Link) -> Result<Started, SpawnError> {
    start_passing(argv, env, link, &[])
}

/// [`start`], and the child finds `passed` (listening sockets, say) at the fds
/// [`passed_fd`] names, in this order, without close-on-exec there. The child gets no other
/// fd above standard error but its end of its connection.
pub(crate) fn start_passing(
    argv: &[String],
    env: &ClientEnv,
    link: Link,
    passed: &[BorrowedFd<'_>],
) -> Result<Started, SpawnError> {
    let program = argv.first().ok_or(SpawnError::EmptyCommand)?;
    let program = c_string(program.as_bytes())?;
    let args = argv
        .iter()
        .map(|arg| c_string(arg.as_bytes()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut actions = PosixSpawnFileActions::init().map_err(SpawnError::Spawn)?;
    // The variable that names the child's end of its socket pair, if it gets one.
    let variable = match link {
        Link::Display => None,
        Link::Socket => Some("WAYLAND_SOCKET"),
        Link::Channel(variable) => Some(variable),
    };
    let (envp, socket) = match variable {
        None => (env.envp(None)?, None),
        Some(variable) => {
            let (ours, theirs) = UnixStream::pair().map_err(SpawnError::Socket)?;
            let theirs = child_end(theirs).map_err(SpawnError::Socket)?;
            actions
                .add_dup2(theirs.as_raw_fd(), CHILD_SOCKET_FD)
                .map_err(SpawnError::Spawn)?;
            let envp = env.envp(Some((variable, CHILD_SOCKET_FD.to_string())))?;
            (envp, Some((ours, theirs)))
        }
    };
    // Copies above every fd the child gets them at: a `dup2` onto itself would leave the fd
    // close-on-exec, and one onto another passed socket's fd would replace that socket.
    let copies = passed
        .iter()
        .map(|fd| rustix::io::fcntl_dupfd_cloexec(fd, passed_fd(passed.len())))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| SpawnError::Pass(e.into()))?;
    for (index, copy) in copies.iter().enumerate() {
        actions
            .add_dup2(copy.as_raw_fd(), passed_fd(index))
            .map_err(SpawnError::Spawn)?;
    }
    let kept: Vec<RawFd> = socket
        .as_ref()
        .map(|_| CHILD_SOCKET_FD)
        .into_iter()
        .chain((0..passed.len()).map(passed_fd))
        .collect();
    let attr = spawn_attr().map_err(SpawnError::Spawn)?;
    let pid = spawn_program(
        Program::Searched(&program),
        &mut actions,
        &kept,
        &attr,
        &args,
        &envp,
    )?;
    // The parent's copy of the child's end goes here, so that the connection ends with the
    // child.
    Ok(Started {
        pid,
        socket: socket.map(|(ours, _theirs)| ours),
    })
}

/// The child's end of a socket pair, at an fd other than [`CHILD_SOCKET_FD`]: `dup2` onto
/// itself would leave it close-on-exec.
fn child_end(end: UnixStream) -> io::Result<OwnedFd> {
    let end = OwnedFd::from(end);
    if end.as_raw_fd() != CHILD_SOCKET_FD {
        return Ok(end);
    }
    Ok(rustix::io::fcntl_dupfd_cloexec(&end, CHILD_SOCKET_FD + 1)?)
}

/// Has `actions` close in the child every fd above standard error but `kept` (where the
/// actions so far put the fds the child is handed: the closes come after them). kokeWM's own
/// fds are close-on-exec; this closes those it inherited without (ADR-020 decision 3). The
/// fds are listed from /proc/self/fd now: one another thread opens without close-on-exec
/// before the spawn would still reach the child (none of kokeWM's does), and one closed by
/// then (the listing's own) is skipped by `posix_spawn`. One at or above the fd limit
/// (lowered after it was opened) cannot be named by a file action: it stays open, with a
/// warning, rather than fail the start.
fn close_other_fds(actions: &mut PosixSpawnFileActions, kept: &[RawFd]) -> Result<(), SpawnError> {
    // glibc refuses such an fd with EBADF, which nix's `add_close` does not report.
    let limit = rustix::process::getrlimit(rustix::process::Resource::Nofile).current;
    for entry in std::fs::read_dir("/proc/self/fd").map_err(SpawnError::Fds)? {
        let name = entry.map_err(SpawnError::Fds)?.file_name();
        let Some(fd) = name.to_str().and_then(|name| name.parse::<RawFd>().ok()) else {
            continue;
        };
        if fd <= 2 || kept.contains(&fd) {
            continue;
        }
        if limit.is_some_and(|limit| u64::try_from(fd).is_ok_and(|fd| fd >= limit)) {
            tracing::warn!(
                fd,
                "an fd above the fd limit stays open in a started process"
            );
            continue;
        }
        actions.add_close(fd).map_err(SpawnError::Spawn)?;
    }
    Ok(())
}

/// What every started process gets: an empty signal mask, the default handling of SIGINT,
/// SIGTERM and SIGPIPE, and a process group of its own.
fn spawn_attr() -> Result<PosixSpawnAttr, Errno> {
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
    ]))?;
    attr.set_pgroup(Pid::from_raw(0))?;
    Ok(attr)
}

fn c_string(bytes: &[u8]) -> Result<CString, SpawnError> {
    CString::new(bytes).map_err(|_| SpawnError::Nul)
}

/// How [`spawn_program`] finds the program it starts.
#[derive(Copy, Clone, Debug)]
pub(in crate::app) enum Program<'a> {
    /// Searched in kokeWM's `PATH`, as `posix_spawnp` searches it: a name with a `/` is a
    /// path.
    Searched(&'a CStr),
    /// At this path.
    At(&'a CStr),
}

/// How long kokeWM waits, on its main loop, for the trampoline to tell what came of a start:
/// the trampoline's own start (the kokewm binary and its libraries loaded) and the program's
/// exec, far less than this (`posix_spawn` itself waits for the trampoline's exec, without a
/// deadline). One not told by then counts as started (its exit tells the rest). A helper
/// command waits no longer than its deadline ([`spawn_program_within`]).
const TRAMPOLINE_TELLS_WITHIN: Duration = Duration::from_secs(5);

/// Starts `program` with `args` (its own name first) and `envp`, with `actions` and `attr`
/// as `posix_spawn` takes them, where `actions` put the fds the child is handed at `kept`
/// (above standard error; every other fd is closed in the child: [`close_other_fds`]): the one
/// way kokeWM starts a process. Once kokeWM raised its open-file limit (`app::fd_limit`), the
/// process starts through the trampoline, which gives it back the soft limit kokeWM was
/// started with and tries the candidates of a searched program as `posix_spawnp` does (in
/// kokeWM's `PATH`); what stopped it (ENOENT, EACCES, ELOOP, ...) it tells, and the start
/// fails here with it, as without the trampoline (the trampoline is killed and reaped then:
/// it is not waited for while it lingers on its way out).
pub(in crate::app) fn spawn_program<A, E>(
    program: Program<'_>,
    actions: &mut PosixSpawnFileActions,
    kept: &[RawFd],
    attr: &PosixSpawnAttr,
    args: &[A],
    envp: &[E],
) -> Result<Pid, SpawnError>
where
    A: AsRef<CStr>,
    E: AsRef<CStr>,
{
    spawn_program_within(
        program,
        actions,
        kept,
        attr,
        args,
        envp,
        TRAMPOLINE_TELLS_WITHIN,
    )
}

/// [`spawn_program`], waiting for the trampoline to tell what came of the start for
/// `tells_within` at most (a helper command's time left before its deadline), and never longer
/// than [`TRAMPOLINE_TELLS_WITHIN`].
pub(in crate::app) fn spawn_program_within<A, E>(
    program: Program<'_>,
    actions: &mut PosixSpawnFileActions,
    kept: &[RawFd],
    attr: &PosixSpawnAttr,
    args: &[A],
    envp: &[E],
    tells_within: Duration,
) -> Result<Pid, SpawnError>
where
    A: AsRef<CStr>,
    E: AsRef<CStr>,
{
    let Some(open_files) = fd_limit::child_open_files() else {
        close_other_fds(actions, kept)?;
        return match program {
            Program::Searched(name) => posix_spawnp(name, actions, attr, args, envp),
            Program::At(path) => posix_spawn(path, actions, attr, args, envp),
        }
        .map_err(SpawnError::Spawn);
    };
    let paths = match program {
        Program::Searched(name) => candidates(name).map_err(SpawnError::Spawn)?,
        Program::At(path) => vec![path.to_owned()],
    };
    let status = fd_limit::ExecStatus::new(kept).map_err(SpawnError::Status)?;
    close_other_fds(actions, &[kept, &status.kept()[..]].concat())?;
    status.hand_to(actions).map_err(SpawnError::Spawn)?;
    let argv = open_files.argv(status.child_fd(), &paths, args);
    let pid = posix_spawn(open_files.trampoline.as_c_str(), actions, attr, &argv, envp)
        .map_err(SpawnError::Spawn)?;
    match status.told(tells_within.min(TRAMPOLINE_TELLS_WITHIN)) {
        fd_limit::Told::Ran => Ok(pid),
        fd_limit::Told::Failed(errno) => {
            // It exits once it told, but may be held up on its way (stopped, or writing to
            // a full standard error): SIGKILL ends it either way. An unreaped child's pid is
            // not reused.
            let _ = kill(pid, Signal::SIGKILL);
            while waitpid(pid, None) == Err(Errno::EINTR) {}
            Err(SpawnError::Spawn(errno))
        }
        fd_limit::Told::Unknown => {
            tracing::warn!(
                pid = pid.as_raw(),
                "the trampoline told nothing of its start in time; it counts as started"
            );
            Ok(pid)
        }
    }
}

/// The paths `posix_spawnp` tries for `name`, in order: a name with a `/` as it is, else that
/// name in each directory of kokeWM's `PATH` (glibc's default without one; an empty entry is
/// the working directory). ENOENT for an empty name.
fn candidates(name: &CStr) -> Result<Vec<CString>, Errno> {
    let bytes = name.to_bytes();
    if bytes.is_empty() {
        return Err(Errno::ENOENT);
    }
    if bytes.contains(&b'/') {
        return Ok(vec![name.to_owned()]);
    }
    let path = std::env::var_os("PATH");
    let dirs = path.as_deref().map_or(DEFAULT_PATH, OsStrExt::as_bytes);
    Ok(dirs
        .split(|&b| b == b':')
        .map(|dir| if dir.is_empty() { &b"."[..] } else { dir })
        .filter_map(|dir| CString::new([dir, b"/", bytes].concat()).ok())
        .collect())
}

/// Starts clients in their own process group and reaps them.
#[derive(Debug, Default)]
pub(crate) struct ClientLauncher {
    live: Vec<Pid>,
}

impl ClientLauncher {
    /// Starts `/bin/sh -c cmd` with `env`, in a process group of its own, with no fd above
    /// standard error. Returns its pid, which is also its group's.
    pub(crate) fn spawn(&mut self, cmd: &str, env: &ClientEnv) -> Result<Pid, LaunchError> {
        let spawn_error = |e: Errno| LaunchError::from(LaunchErrorKind::Spawn(e));
        let nul = |_| spawn_error(Errno::EINVAL);
        let args = [
            c"sh".to_owned(),
            c"-c".to_owned(),
            c_string(cmd.as_bytes()).map_err(nul)?,
        ];
        let envp = env.envp(None).map_err(nul)?;
        let attr = spawn_attr().map_err(spawn_error)?;
        let mut actions = PosixSpawnFileActions::init().map_err(spawn_error)?;
        let pid = spawn_program(Program::At(SHELL), &mut actions, &[], &attr, &args, &envp)
            .map_err(|e| {
                spawn_error(match e {
                    SpawnError::Fds(e) | SpawnError::Status(e) => {
                        e.raw_os_error().map_or(Errno::EIO, Errno::from_raw)
                    }
                    SpawnError::Spawn(errno) => errno,
                    _ => Errno::EIO,
                })
            })?;
        tracing::info!(pid = pid.as_raw(), cmd, "started client");
        self.live.push(pid);
        Ok(pid)
    }

    /// Reaps the clients that have exited, without blocking (call on SIGCHLD).
    pub(crate) fn reap(&mut self) {
        self.live
            .retain(|&pid| match waitpid(pid, Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) => true,
                Ok(status) => {
                    tracing::info!(pid = pid.as_raw(), ?status, "client exited");
                    false
                }
                Err(e) => {
                    tracing::warn!(pid = pid.as_raw(), %e, "cannot wait for client");
                    false
                }
            });
    }

    /// True while a started client has not been reaped.
    pub(crate) fn has_live_clients(&self) -> bool {
        !self.live.is_empty()
    }

    /// Sends SIGTERM to the process group of every live client (at exit). Returns how many
    /// groups it was sent to.
    pub(crate) fn terminate_all(&self) -> usize {
        let mut sent = 0;
        for &pid in &self.live {
            match killpg(pid, Signal::SIGTERM) {
                Ok(()) => sent += 1,
                Err(e) => {
                    tracing::debug!(pid = pid.as_raw(), %e, "cannot terminate client group");
                }
            }
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::io::Read as _;
    use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use koke_time::Clock;

    use nix::errno::Errno;
    use nix::sys::signal::{SigSet, SigmaskHow, Signal, kill, killpg, pthread_sigmask};
    use nix::sys::wait::{WaitStatus, waitpid};
    use nix::unistd::getpgid;

    use super::test_child::{self, Mode};
    use super::{ClientEnv, ClientLauncher, Link, SpawnError, start, start_passing};
    use crate::app::clock::MonotonicClock;
    use crate::app::fd_limit;
    use crate::testkit::own_process::{run_alone, run_alone_with};

    fn host(vars: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        vars.iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    fn get<'a>(env: &'a ClientEnv, key: &str) -> Option<&'a OsStr> {
        let mut values = env.vars.iter().filter(|(k, _)| k == key);
        let value = values.next().map(|(_, v)| v.as_os_str());
        assert!(values.next().is_none(), "{key} is set twice");
        value
    }

    #[test]
    fn client_env_never_contains_host_display() {
        let env = ClientEnv::from_host(
            host(&[
                ("DISPLAY", ":0"),
                ("WAYLAND_DISPLAY", "wayland-1"),
                ("WAYLAND_SOCKET", "3"),
                ("GDK_BACKEND", "x11"),
                ("SECRET_TOKEN", "hunter2"),
                ("HOME", "/home/u"),
                ("PATH", "/usr/bin"),
                ("LC_ALL", "C.UTF-8"),
                ("LANG", "ja_JP.UTF-8"),
            ]),
            OsStr::new("kokewm-3"),
        );
        assert_eq!(get(&env, "WAYLAND_DISPLAY"), Some(OsStr::new("kokewm-3")));
        assert_eq!(get(&env, "DISPLAY"), None);
        assert_eq!(get(&env, "WAYLAND_SOCKET"), None);
        assert_eq!(get(&env, "SECRET_TOKEN"), None);
        assert_eq!(get(&env, "HOME"), Some(OsStr::new("/home/u")));
        assert_eq!(get(&env, "PATH"), Some(OsStr::new("/usr/bin")));
        assert_eq!(get(&env, "LC_ALL"), Some(OsStr::new("C.UTF-8")));
        assert_eq!(get(&env, "LANG"), Some(OsStr::new("ja_JP.UTF-8")));
        for toolkit in ["GDK_BACKEND", "QT_QPA_PLATFORM", "SDL_VIDEODRIVER"] {
            assert_eq!(get(&env, toolkit), Some(OsStr::new("wayland")), "{toolkit}");
        }
    }

    #[test]
    fn client_env_passes_session_bus_address() {
        let bus = "unix:path=/run/user/1000/bus";
        let env = ClientEnv::from_host(
            host(&[
                ("DBUS_SESSION_BUS_ADDRESS", bus),
                ("XDG_RUNTIME_DIR", "/run/user/1000"),
                ("XDG_CONFIG_HOME", "/home/u/.config"),
                ("XDG_DATA_DIRS", "/usr/share"),
                ("USER", "u"),
                ("TERM", "foot"),
            ]),
            OsStr::new("kokewm-0"),
        );
        assert_eq!(get(&env, "DBUS_SESSION_BUS_ADDRESS"), Some(OsStr::new(bus)));
        for key in [
            "XDG_RUNTIME_DIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_DIRS",
            "USER",
            "TERM",
        ] {
            assert!(get(&env, key).is_some(), "{key}");
        }
    }

    /// m3-plan 3 の 47 (Z8): an explicit system bus passes, so that a child of a session
    /// that was given one (the e2e's sandbox) does not fall back to the system's.
    #[test]
    fn client_env_passes_the_system_bus_address() {
        let bus = "unix:path=/s/run/system_bus_socket";
        let env = ClientEnv::from_host(
            host(&[("DBUS_SYSTEM_BUS_ADDRESS", bus)]),
            OsStr::new("kokewm-0"),
        );
        assert_eq!(get(&env, "DBUS_SYSTEM_BUS_ADDRESS"), Some(OsStr::new(bus)));
    }

    /// I5: every XDG base directory passes, so that a child (fcitx5 with its dictionaries
    /// and learning) keeps its files where the session put them, not under HOME.
    #[test]
    fn client_env_passes_the_xdg_base_directories() {
        let dirs = [
            ("XDG_CONFIG_HOME", "/s/config"),
            ("XDG_DATA_HOME", "/s/data"),
            ("XDG_CACHE_HOME", "/s/cache"),
            ("XDG_STATE_HOME", "/s/state"),
            ("XDG_RUNTIME_DIR", "/s/run"),
        ];
        let env = ClientEnv::from_host(host(&dirs), OsStr::new("kokewm-0"));
        for (key, value) in dirs {
            assert_eq!(get(&env, key), Some(OsStr::new(value)), "{key}");
        }
        let listed: Vec<_> = env
            .vars()
            .filter(|(key, _)| key.to_string_lossy().starts_with("XDG_"))
            .collect();
        assert_eq!(
            listed.len(),
            dirs.len() + 2,
            "and XDG_CURRENT_DESKTOP and XDG_SESSION_TYPE: {listed:?}"
        );
    }

    /// 3.37: every child is told it runs in kokeWM, a Wayland session (m3-plan P7: without
    /// it xdg-desktop-portal-gnome serves no portal), that fcitx5 is the input method of X
    /// and Qt clients, and kokeWM's cursor; the host's values of these never pass.
    #[test]
    fn client_env_sets_the_session_variables() {
        let env = ClientEnv::from_host(
            host(&[
                ("XDG_CURRENT_DESKTOP", "Wayfire:wlroots"),
                ("XDG_SESSION_TYPE", "tty"),
                ("XMODIFIERS", "@im=ibus"),
                ("QT_IM_MODULE", "ibus"),
                ("QT_IM_MODULES", "ibus"),
                ("GTK_IM_MODULE", "ibus"),
                ("XCURSOR_THEME", "Adwaita"),
                ("XCURSOR_SIZE", "48"),
                ("DISPLAY", ":0"),
            ]),
            OsStr::new("kokewm-3"),
        );
        for (key, value) in [
            ("XDG_CURRENT_DESKTOP", "kokeWM"),
            ("XDG_SESSION_TYPE", "wayland"),
            ("XMODIFIERS", "@im=fcitx"),
            ("QT_IM_MODULES", "wayland;fcitx"),
            ("XCURSOR_THEME", "default"),
            ("XCURSOR_SIZE", "24"),
            ("WAYLAND_DISPLAY", "kokewm-3"),
        ] {
            assert_eq!(get(&env, key), Some(OsStr::new(value)), "{key}");
        }
        for key in ["QT_IM_MODULE", "GTK_IM_MODULE", "DISPLAY", "WAYLAND_SOCKET"] {
            assert_eq!(get(&env, key), None, "{key}");
        }
    }

    #[test]
    fn set_replaces_a_variable() {
        let mut env = ClientEnv::from_host(host(&[]), OsStr::new("kokewm-3"));
        env.set("DISPLAY", ":91");
        env.set("XCURSOR_SIZE", "36");
        assert_eq!(get(&env, "DISPLAY"), Some(OsStr::new(":91")));
        assert_eq!(get(&env, "XCURSOR_SIZE"), Some(OsStr::new("36")));
    }

    fn strings(vars: &[(OsString, OsString)]) -> Vec<(String, String)> {
        vars.iter()
            .map(|(k, v)| {
                (
                    k.clone().into_string().unwrap(),
                    v.clone().into_string().unwrap(),
                )
            })
            .collect()
    }

    fn pairs(vars: &[(&str, &str)]) -> Vec<(String, String)> {
        vars.iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    /// D9, 3.37: the whole environment of a child of a session with an X display, and its
    /// session part (what the import publishes), in the table's order.
    #[test]
    fn the_child_environment_table() {
        let mut env = ClientEnv::from_host(
            host(&[
                ("HOME", "/home/u"),
                ("PATH", "/usr/bin"),
                ("LANG", "ja_JP.UTF-8"),
                ("XDG_RUNTIME_DIR", "/run/user/1000"),
                ("DISPLAY", ":0"),
                ("XDG_CURRENT_DESKTOP", "Wayfire:wlroots"),
                ("XCURSOR_THEME", "Breeze"),
            ]),
            OsStr::new("kokewm-1"),
        );
        env.set("XCURSOR_THEME", "Adwaita");
        env.set("XCURSOR_SIZE", "36");
        env.set("DISPLAY", ":90");

        let mut all = strings(&env.vars);
        all.sort();
        let mut expected = pairs(&[
            ("HOME", "/home/u"),
            ("PATH", "/usr/bin"),
            ("LANG", "ja_JP.UTF-8"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("GDK_BACKEND", "wayland"),
            ("QT_QPA_PLATFORM", "wayland"),
            ("SDL_VIDEODRIVER", "wayland"),
            ("WAYLAND_DISPLAY", "kokewm-1"),
            ("DISPLAY", ":90"),
            ("XDG_CURRENT_DESKTOP", "kokeWM"),
            ("XDG_SESSION_TYPE", "wayland"),
            ("XCURSOR_THEME", "Adwaita"),
            ("XCURSOR_SIZE", "36"),
            ("XMODIFIERS", "@im=fcitx"),
            ("QT_IM_MODULES", "wayland;fcitx"),
        ]);
        expected.sort();
        assert_eq!(all, expected);
        assert_eq!(
            strings(&env.session_vars()),
            pairs(&[
                ("WAYLAND_DISPLAY", "kokewm-1"),
                ("DISPLAY", ":90"),
                ("XDG_CURRENT_DESKTOP", "kokeWM"),
                ("XDG_SESSION_TYPE", "wayland"),
                ("XCURSOR_THEME", "Adwaita"),
                ("XCURSOR_SIZE", "36"),
                ("XMODIFIERS", "@im=fcitx"),
                ("QT_IM_MODULES", "wayland;fcitx"),
            ])
        );
    }

    /// Without an X display, neither the environment nor its session part has `DISPLAY`.
    #[test]
    fn without_an_x_display_the_session_has_no_display() {
        let env = ClientEnv::from_host(host(&[("DISPLAY", ":0")]), OsStr::new("kokewm-1"));
        assert_eq!(get(&env, "DISPLAY"), None);
        let keys: Vec<String> = strings(&env.session_vars())
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            keys,
            [
                "WAYLAND_DISPLAY",
                "XDG_CURRENT_DESKTOP",
                "XDG_SESSION_TYPE",
                "XCURSOR_THEME",
                "XCURSOR_SIZE",
                "XMODIFIERS",
                "QT_IM_MODULES"
            ]
        );
    }

    /// The environment of the test child: this process's (for PATH), a WAYLAND_DISPLAY that
    /// names nothing, and the child's mode.
    fn child_env(mode: Mode, out: &std::path::Path) -> ClientEnv {
        let mut env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        for (key, value) in test_child::vars(mode, out) {
            env.set(key, value);
        }
        env
    }

    /// The inode of a socket, as /proc/<pid>/fd shows it: `socket:[N]`.
    fn socket_name(socket: &UnixStream) -> String {
        format!("socket:[{}]", rustix::fs::fstat(socket).unwrap().st_ino)
    }

    /// A child with a connection of its own finds its end at fd 3, named by WAYLAND_SOCKET;
    /// the compositor's end stays close-on-exec, so no child holds it, and the parent keeps
    /// no copy of the child's end, so the compositor sees the connection end with the child.
    #[test]
    fn a_child_with_a_connection_gets_only_its_end_as_wayland_socket() {
        let dir = tempfile::tempdir().unwrap();
        let env = child_env(Mode::ListFds, dir.path());
        let started = start(&test_child::argv(), &env, Link::Socket).unwrap();
        let mut socket = started.socket.unwrap();
        let flags = rustix::io::fcntl_getfd(&socket).unwrap();
        assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
        assert_eq!(
            waitpid(started.pid, None).unwrap(),
            WaitStatus::Exited(started.pid, 0)
        );

        let fds = std::fs::read_to_string(dir.path().join("fds")).unwrap();
        assert!(fds.starts_with("WAYLAND_SOCKET=3\n"), "{fds}");
        assert!(
            fds.lines().any(|l| l.starts_with("3 socket:[")),
            "fd 3 is a socket: {fds}"
        );
        assert!(
            !fds.contains(&socket_name(&socket)),
            "the child holds the compositor's end: {fds}"
        );
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        assert_eq!(
            socket.read(&mut [0; 1]).unwrap(),
            0,
            "the connection ends with the child"
        );
    }

    /// A child with a channel finds its end at fd 3, named by the channel's variable, and
    /// reaches the display through the listening socket (no WAYLAND_SOCKET); the connection
    /// ends with the child.
    #[test]
    fn a_child_with_a_channel_finds_it_at_the_channels_variable() {
        let dir = tempfile::tempdir().unwrap();
        let env = child_env(Mode::ListFds, dir.path());
        let started = start(&test_child::argv(), &env, Link::Channel("KOKE_POLICY_FD")).unwrap();
        let mut socket = started.socket.unwrap();
        let flags = rustix::io::fcntl_getfd(&socket).unwrap();
        assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
        assert_eq!(
            waitpid(started.pid, None).unwrap(),
            WaitStatus::Exited(started.pid, 0)
        );

        let fds = std::fs::read_to_string(dir.path().join("fds")).unwrap();
        assert!(
            fds.starts_with("WAYLAND_SOCKET=\nKOKE_POLICY_FD=3\n"),
            "{fds}"
        );
        assert!(
            fds.lines().any(|l| l.starts_with("3 socket:[")),
            "fd 3 is a socket: {fds}"
        );
        assert!(
            !fds.contains(&socket_name(&socket)),
            "the child holds the compositor's end: {fds}"
        );
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        assert_eq!(
            socket.read(&mut [0; 1]).unwrap(),
            0,
            "the connection ends with the child"
        );
    }

    /// Sockets passed to a child land at 4, 5, … in order, after its connection at 3; kokeWM
    /// keeps its own copies close-on-exec.
    #[test]
    fn a_child_finds_the_passed_sockets_after_its_connection() {
        let dir = tempfile::tempdir().unwrap();
        let env = child_env(Mode::ListFds, dir.path());
        let (first, _first_peer) = UnixStream::pair().unwrap();
        let (second, _second_peer) = UnixStream::pair().unwrap();

        let started = start_passing(
            &test_child::argv(),
            &env,
            Link::Socket,
            &[second.as_fd(), first.as_fd()],
        )
        .unwrap();
        assert_eq!(
            waitpid(started.pid, None).unwrap(),
            WaitStatus::Exited(started.pid, 0)
        );

        let fds = std::fs::read_to_string(dir.path().join("fds")).unwrap();
        assert!(fds.lines().any(|l| l.starts_with("3 socket:[")), "{fds}");
        let at = |fd: i32, socket: &UnixStream| format!("{fd} {}", socket_name(socket));
        assert!(fds.lines().any(|l| l == at(4, &second)), "{fds}");
        assert!(fds.lines().any(|l| l == at(5, &first)), "{fds}");
        for socket in [&first, &second] {
            let flags = rustix::io::fcntl_getfd(socket).unwrap();
            assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
        }
    }

    #[test]
    fn a_child_reaching_the_display_gets_no_wayland_socket() {
        let dir = tempfile::tempdir().unwrap();
        let env = child_env(Mode::ListFds, dir.path());
        let started = start(&test_child::argv(), &env, Link::Display).unwrap();
        assert!(started.socket.is_none());
        assert_eq!(
            waitpid(started.pid, None).unwrap(),
            WaitStatus::Exited(started.pid, 0)
        );
        let fds = std::fs::read_to_string(dir.path().join("fds")).unwrap();
        assert!(fds.starts_with("WAYLAND_SOCKET=\n"), "{fds}");
    }

    /// A pipe without close-on-exec, as kokeWM's parent may hand one down (flock(1) hands
    /// its lock so): its ends, and the name /proc/<pid>/fd shows them by, `pipe:[N]`.
    fn inherited_pipe() -> (OwnedFd, OwnedFd, String) {
        let (read, write) = rustix::pipe::pipe().unwrap();
        assert!(
            !rustix::io::fcntl_getfd(&read)
                .unwrap()
                .contains(rustix::io::FdFlags::CLOEXEC),
            "the premise: inherited by children"
        );
        let name = format!("pipe:[{}]", rustix::fs::fstat(&read).unwrap().st_ino);
        (read, write, name)
    }

    /// B5-07, ADR-020 decision 3: a child keeps no fd but those kokeWM hands it (its end at
    /// 3, the passed sockets from 4), whatever its link: one kokeWM inherited without
    /// close-on-exec is closed in it, and so is fd 3 when the link puts nothing there.
    #[test]
    fn a_child_gets_no_fd_the_compositor_did_not_hand_it() {
        let (_read, _write, inherited) = inherited_pipe();
        let (passed, _peer) = UnixStream::pair().unwrap();
        let cases: [(&str, Link, &[BorrowedFd<'_>]); 4] = [
            ("display", Link::Display, &[]),
            ("socket", Link::Socket, &[]),
            ("channel", Link::Channel("KOKE_POLICY_FD"), &[]),
            ("passing", Link::Display, &[passed.as_fd()]),
        ];
        for (what, link, passing) in cases {
            let dir = tempfile::tempdir().unwrap();
            let env = child_env(Mode::ListFds, dir.path());
            let started = start_passing(&test_child::argv(), &env, link, passing).unwrap();
            assert_eq!(
                waitpid(started.pid, None).unwrap(),
                WaitStatus::Exited(started.pid, 0),
                "{what}"
            );
            let fds = std::fs::read_to_string(dir.path().join("fds")).unwrap();
            assert!(
                !fds.contains(&inherited),
                "{what}: the child got the inherited {inherited}: {fds}"
            );
            if what == "passing" {
                let at_4 = format!("4 {}", socket_name(&passed));
                assert!(fds.lines().any(|l| l == at_4), "{fds}");
                // The only fd 3 it may have is the one it lists /proc/self/fd with.
                assert!(
                    fds.lines()
                        .filter(|l| l.starts_with("3 "))
                        .all(|l| l.ends_with("/fd")),
                    "the child got kokeWM's fd 3: {fds}"
                );
            }
        }
    }

    /// B5-07: a `--run` client keeps no fd but its standard ones either.
    #[test]
    fn a_run_client_gets_no_fd_the_compositor_did_not_hand_it() {
        let (_read, _write, inherited) = inherited_pipe();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("fds");
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
        let mut launcher = ClientLauncher::default();
        launcher
            .spawn(&format!("ls -l /proc/self/fd > '{}'", out.display()), &env)
            .unwrap();
        reap_all(&mut launcher);

        let fds = std::fs::read_to_string(&out).unwrap();
        assert!(fds.contains(" 0 -> "), "the premise: the listing: {fds}");
        assert!(
            !fds.contains(&inherited),
            "the client got the inherited {inherited}: {fds}"
        );
    }

    /// The program is searched in PATH, and starts in a process group of its own.
    #[test]
    fn a_started_program_leads_its_own_process_group() {
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        let argv = ["sleep".to_owned(), "30".to_owned()];
        let started = start(&argv, &env, Link::Display).unwrap();
        assert_eq!(getpgid(Some(started.pid)).unwrap(), started.pid);
        kill(started.pid, Signal::SIGKILL).unwrap();
        waitpid(started.pid, None).unwrap();
    }

    #[test]
    fn start_reports_a_missing_program_and_an_empty_command() {
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        let missing = ["kokewm-test-no-such-program".to_owned()];
        assert!(matches!(
            start(&missing, &env, Link::Socket),
            Err(SpawnError::Spawn(Errno::ENOENT))
        ));
        assert!(matches!(
            start(&[], &env, Link::Display),
            Err(SpawnError::EmptyCommand)
        ));
        let nul = ["sleep".to_owned(), "1\0".to_owned()];
        assert!(matches!(
            start(&nul, &env, Link::Display),
            Err(SpawnError::Nul)
        ));
    }

    fn reap_all(launcher: &mut ClientLauncher) {
        wait_until("a client did not exit", || {
            launcher.reap();
            !launcher.has_live_clients()
        });
    }

    #[test]
    fn terminate_all_ends_each_client_process_group() {
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
        let mut launcher = ClientLauncher::default();
        let dir = tempfile::tempdir().unwrap();
        let forked = dir.path().join("forked");
        let cmd = format!("sleep 30 & : > '{}'; sleep 30; wait", forked.display());
        let client = launcher.spawn(&cmd, &env).unwrap();
        assert_eq!(getpgid(Some(client)).unwrap(), client);
        wait_until("the client did not fork", || forked.exists());
        launcher.reap();
        assert!(launcher.has_live_clients());

        launcher.terminate_all();
        reap_all(&mut launcher);
        // The background sleep is reaped by init or a subreaper, not by the launcher.
        wait_until("the client's process group survived", || {
            killpg(client, None) == Err(Errno::ESRCH)
        });
    }

    /// The exit reports how many client groups it sent SIGTERM: the started clients not
    /// reaped yet.
    #[test]
    fn terminate_all_returns_the_signalled_groups() {
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
        let mut launcher = ClientLauncher::default();
        assert_eq!(launcher.terminate_all(), 0, "no client");
        launcher.spawn("true", &env).unwrap();
        reap_all(&mut launcher);
        assert_eq!(
            launcher.terminate_all(),
            0,
            "a reaped client is not signalled"
        );
        for _ in 0..2 {
            launcher.spawn("sleep 30", &env).unwrap();
        }
        assert_eq!(launcher.terminate_all(), 2);
        reap_all(&mut launcher);
    }

    /// A live client whose process group is gone (it was reaped behind the launcher's back)
    /// cannot be signalled, and is not counted.
    #[test]
    fn terminate_all_does_not_count_a_group_it_cannot_signal() {
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
        let mut launcher = ClientLauncher::default();
        launcher.spawn("exec sleep 30", &env).unwrap();
        let gone = launcher.spawn("exec sleep 30", &env).unwrap();
        kill(gone, Signal::SIGKILL).unwrap();
        waitpid(gone, None).unwrap();
        assert!(launcher.has_live_clients());
        assert_eq!(killpg(gone, None), Err(Errno::ESRCH));
        assert_eq!(launcher.terminate_all(), 1, "only the other client");
        reap_all(&mut launcher);
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let clock = MonotonicClock;
        let start = clock.now();
        while !done() {
            let waited = clock.now().saturating_duration_since(start);
            assert!(waited < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Bits of /proc/<pid>/status signal masks: signal n is bit n - 1.
    fn has_signal(mask: u64, signal: Signal) -> bool {
        mask & (1 << (signal as i32 - 1)) != 0
    }

    #[test]
    fn spawned_client_has_empty_sigmask_and_default_handlers() {
        let blocked = SigSet::from_iter([Signal::SIGINT, Signal::SIGTERM]);
        let mut previous = SigSet::empty();
        pthread_sigmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut previous)).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("status");
        let cmd = format!(
            "grep -E '^(SigBlk|SigIgn)' /proc/self/status > '{}'",
            out.display()
        );
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
        let mut launcher = ClientLauncher::default();
        let spawned = launcher.spawn(&cmd, &env);
        pthread_sigmask(SigmaskHow::SIG_SETMASK, Some(&previous), None).unwrap();
        spawned.unwrap();

        reap_all(&mut launcher);

        let status = std::fs::read_to_string(&out).unwrap();
        let mask = |name: &str| {
            let line = status
                .lines()
                .find_map(|l| l.strip_prefix(name))
                .unwrap_or_else(|| panic!("no {name} in {status:?}"));
            u64::from_str_radix(line.trim(), 16).unwrap()
        };
        assert_eq!(mask("SigBlk:"), 0, "{status}");
        let ignored = mask("SigIgn:");
        for signal in [Signal::SIGINT, Signal::SIGTERM, Signal::SIGPIPE] {
            assert!(!has_signal(ignored, signal), "{signal} ignored: {status}");
        }
    }

    /// Where the helper of [`spawned_client_gets_default_sigint_and_sigterm`] writes, and
    /// the switch that makes the helper act.
    const HELPER_OUT: &str = "KOKEWM_TEST_SIGNAL_HELPER_OUT";

    /// A `/proc/<pid>/status` signal mask line, `name` including its colon.
    fn status_mask(status: &str, name: &str) -> u64 {
        let line = status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .unwrap_or_else(|| panic!("no {name} in {status:?}"));
        u64::from_str_radix(line.trim(), 16).unwrap()
    }

    /// The helper of [`spawned_client_gets_default_sigint_and_sigterm`]: run in a process
    /// that ignores SIGINT and SIGTERM, it records its own dispositions and starts a client
    /// that records its. Does nothing unless that test runs it.
    #[test]
    #[ignore = "run in a child process by spawned_client_gets_default_sigint_and_sigterm"]
    fn spawn_from_a_process_that_ignores_sigint_and_sigterm() {
        let Some(out) = std::env::var_os(HELPER_OUT) else {
            return;
        };
        let out = std::path::PathBuf::from(out);
        std::fs::copy("/proc/self/status", out.join("helper")).unwrap();
        let cmd = format!(
            "grep -E '^(SigBlk|SigIgn)' /proc/self/status > '{}'",
            out.join("client").display()
        );
        let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
        let mut launcher = ClientLauncher::default();
        launcher.spawn(&cmd, &env).unwrap();
        reap_all(&mut launcher);
    }

    /// T8: a client gets the default SIGINT and SIGTERM handling even when kokewm's parent
    /// made kokewm ignore them (ignored dispositions survive exec; handled ones do not).
    #[test]
    fn spawned_client_gets_default_sigint_and_sigterm() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let helper = "app::launch::tests::spawn_from_a_process_that_ignores_sigint_and_sigterm";
        let status = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(r#"trap '' INT TERM; exec "$0" "$@""#)
            .arg(&exe)
            .args(["--exact", helper, "--ignored", "--test-threads=1"])
            .env(HELPER_OUT, dir.path())
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "the helper failed: {status}");

        let helper = std::fs::read_to_string(dir.path().join("helper")).unwrap();
        let ignored = status_mask(&helper, "SigIgn:");
        for signal in [Signal::SIGINT, Signal::SIGTERM] {
            assert!(
                has_signal(ignored, signal),
                "the premise: the helper ignores {signal}: {helper}"
            );
        }
        let client = std::fs::read_to_string(dir.path().join("client")).unwrap();
        assert_eq!(status_mask(&client, "SigBlk:"), 0, "{client}");
        let ignored = status_mask(&client, "SigIgn:");
        for signal in [Signal::SIGINT, Signal::SIGTERM, Signal::SIGPIPE] {
            assert!(!has_signal(ignored, signal), "{signal} ignored: {client}");
        }
    }

    /// F1 (judgment-log 135, J-10114): once kokeWM raised its open-file limit, a started
    /// program (a supervised service, a binding's program) gets the soft limit kokeWM was
    /// started with, through the trampoline, and still finds its connection at 3 and the
    /// socket passed to it at 4. Run alone: it records a trampoline for its process.
    #[test]
    fn a_started_program_gets_the_soft_limit_kokewm_was_started_with() {
        run_alone(
            module_path!(),
            "a_started_program_gets_the_soft_limit_kokewm_was_started_with",
            || {
                let dir = tempfile::tempdir().unwrap();
                fd_limit::record_test_trampoline(dir.path(), 1000);
                let env = child_env(Mode::OpenFiles, dir.path());
                let (passed, _peer) = UnixStream::pair().unwrap();

                let started =
                    start_passing(&test_child::argv(), &env, Link::Socket, &[passed.as_fd()])
                        .unwrap();

                let socket = started.socket.unwrap();
                assert_eq!(
                    waitpid(started.pid, None).unwrap(),
                    WaitStatus::Exited(started.pid, 0)
                );
                let report = std::fs::read_to_string(dir.path().join("open-files")).unwrap();
                assert!(
                    report.starts_with("soft=1000\nWAYLAND_SOCKET=3\n"),
                    "{report}"
                );
                assert!(
                    report.lines().any(|l| l.starts_with("3 socket:[")),
                    "{report}"
                );
                let at_4 = format!("4 {}", socket_name(&passed));
                assert!(report.lines().any(|l| l == at_4), "{report}");
                assert!(!report.contains(&socket_name(&socket)), "{report}");
                // G1c-fd-6 (W8): nor the trampoline's status (close-on-exec in it), nor any
                // other: its fds are 0-4 and the one it lists /proc/self/fd with.
                let others: Vec<&str> = report
                    .lines()
                    .filter(|l| {
                        l.split_once(' ').is_some_and(|(fd, target)| {
                            fd.parse::<i32>().is_ok_and(|fd| fd > 4) && !target.ends_with("/fd")
                        })
                    })
                    .collect();
                assert!(others.is_empty(), "{others:?} in {report}");
            },
        );
    }

    /// F1 (J-10114): a `--run` client gets the soft limit kokeWM was started with. Run alone.
    #[test]
    fn a_run_client_gets_the_soft_limit_kokewm_was_started_with() {
        run_alone(
            module_path!(),
            "a_run_client_gets_the_soft_limit_kokewm_was_started_with",
            || {
                let dir = tempfile::tempdir().unwrap();
                fd_limit::record_test_trampoline(dir.path(), 1000);
                let out = dir.path().join("limit");
                let env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test"));
                let mut launcher = ClientLauncher::default();

                launcher
                    .spawn(&format!("ulimit -Sn > '{}'", out.display()), &env)
                    .unwrap();

                reap_all(&mut launcher);
                assert_eq!(std::fs::read_to_string(&out).unwrap(), "1000\n");
            },
        );
    }

    /// F1 (J-10116): through the trampoline, a program that cannot be found still fails its
    /// start at once (ENOENT), as the services' start failures expect; one found in kokeWM's
    /// PATH starts. Run alone.
    #[test]
    fn a_missing_program_under_the_trampoline_still_fails_at_its_start() {
        run_alone(
            module_path!(),
            "a_missing_program_under_the_trampoline_still_fails_at_its_start",
            || {
                let dir = tempfile::tempdir().unwrap();
                fd_limit::record_test_trampoline(dir.path(), 1000);
                let env =
                    ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
                let missing = ["kokewm-test-no-such-program".to_owned()];

                assert!(matches!(
                    start(&missing, &env, Link::Socket),
                    Err(SpawnError::Spawn(Errno::ENOENT))
                ));
                let missing_path = ["/nonexistent/kokewm-test".to_owned()];
                assert!(matches!(
                    start(&missing_path, &env, Link::Display),
                    Err(SpawnError::Spawn(Errno::ENOENT))
                ));
                let found = ["true".to_owned()];
                let started = start(&found, &env, Link::Display).unwrap();
                assert_eq!(
                    waitpid(started.pid, None).unwrap(),
                    WaitStatus::Exited(started.pid, 0)
                );
            },
        );
    }

    /// G1-own-2 = G1c-launch-1 (W8): a trampoline that told what stopped its start is not
    /// waited for while it lingers (stopped, or asleep writing to a full standard error): the
    /// start fails with the errno it told, and the trampoline is gone, never reaching what it
    /// would do after (here: sleep 5 s, then write `late`). Run alone: it records a scripted
    /// trampoline.
    #[test]
    fn a_trampoline_that_told_a_failure_is_not_waited_for() {
        run_alone(
            module_path!(),
            "a_trampoline_that_told_a_failure_is_not_waited_for",
            || {
                let dir = tempfile::tempdir().unwrap();
                let enoent = dir.path().join("enoent");
                std::fs::write(&enoent, (Errno::ENOENT as i32).to_ne_bytes()).unwrap();
                let late = dir.path().join("late");
                fd_limit::record_scripted_trampoline(
                    dir.path(),
                    &format!(
                        "cat '{}' >&\"$3\"\nsleep 5\n: > '{}'\nexit 127",
                        enoent.display(),
                        late.display()
                    ),
                );
                let env =
                    ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));

                let started = start(
                    &["/nonexistent/kokewm-test".to_owned()],
                    &env,
                    Link::Display,
                );

                assert!(
                    matches!(started, Err(SpawnError::Spawn(Errno::ENOENT))),
                    "{started:?}"
                );
                assert!(!late.exists(), "the start waited for the trampoline's end");
            },
        );
    }

    /// G1-own-2 (W8), a guard: a start through kokeWM's trampoline whose standard error is a
    /// full pipe that nobody reads (a terminal with TOSTOP, or a tee that stalls) still fails
    /// at once with the errno it told: the trampoline writes nothing once it told, and is
    /// killed after it told. Run alone: it records a trampoline, and lends its standard error
    /// to the pipe for the start.
    #[test]
    fn a_failed_start_with_a_full_standard_error_fails_at_once() {
        use rustix::fs::{OFlags, fcntl_setfl};
        run_alone(
            module_path!(),
            "a_failed_start_with_a_full_standard_error_fails_at_once",
            || {
                let dir = tempfile::tempdir().unwrap();
                fd_limit::record_test_trampoline(dir.path(), 1000);
                let env =
                    ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
                let (_read, write) =
                    rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).unwrap();
                fcntl_setfl(&write, OFlags::NONBLOCK).unwrap();
                while rustix::io::write(&write, &[0]).is_ok() {}
                fcntl_setfl(&write, OFlags::empty()).unwrap();
                let saved = rustix::io::fcntl_dupfd_cloexec(std::io::stderr(), 3).unwrap();

                rustix::stdio::dup2_stderr(&write).unwrap();
                let started = start(
                    &["/nonexistent/kokewm-test".to_owned()],
                    &env,
                    Link::Display,
                );
                rustix::stdio::dup2_stderr(&saved).unwrap();

                assert!(
                    matches!(started, Err(SpawnError::Spawn(Errno::ENOENT))),
                    "{started:?}"
                );
            },
        );
    }

    /// Writes an executable file at `path` holding `text`.
    fn executable_file(path: &std::path::Path, text: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// M8 R's C6-7: through the trampoline a program runs as `posix_spawnp` runs it, by what
    /// `execve` answers for each candidate in kokeWM's PATH: one it answers ENOENT for (a
    /// script whose interpreter is gone) is passed over for the next; and the start fails with
    /// the error of the last `execve` (ENOENT, ELOOP), not as a start whose process then exits
    /// 127. Run alone, with a PATH of two directories of the shared test process.
    #[test]
    fn the_trampoline_runs_a_program_as_execve_answers() {
        let dirs = tempfile::tempdir().unwrap();
        let path =
            std::env::join_paths([dirs.path().join("first"), dirs.path().join("second")]).unwrap();
        run_alone_with(
            module_path!(),
            "the_trampoline_runs_a_program_as_execve_answers",
            &[("PATH", path.as_os_str())],
            || {
                let path = std::env::var_os("PATH").unwrap();
                let dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path).collect();
                let [first, second] = &dirs[..] else {
                    panic!("two directories: {dirs:?}");
                };
                std::fs::create_dir_all(first).unwrap();
                std::fs::create_dir_all(second).unwrap();
                let ran = second.join("ran");
                let name = "kokewm-test-program";
                executable_file(
                    &first.join(name),
                    "#!/nonexistent/kokewm-test-interpreter\n",
                );
                executable_file(
                    &second.join(name),
                    &format!("#!/bin/sh\necho ran > '{}'\n", ran.display()),
                );
                let dir = tempfile::tempdir().unwrap();
                let looping = dir.path().join("looping");
                executable_file(&looping, &format!("#!{}\n", looping.display()));
                fd_limit::record_test_trampoline(dir.path(), 1000);
                let env =
                    ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));

                let started = start(&[name.to_owned()], &env, Link::Display).unwrap();
                assert_eq!(
                    waitpid(started.pid, None).unwrap(),
                    WaitStatus::Exited(started.pid, 0),
                    "the second directory's program ran"
                );
                assert_eq!(std::fs::read_to_string(&ran).unwrap(), "ran\n");
                let gone = [first.join(name).display().to_string()];
                assert!(
                    matches!(
                        start(&gone, &env, Link::Display),
                        Err(SpawnError::Spawn(Errno::ENOENT))
                    ),
                    "its interpreter is gone"
                );
                let looping = [looping.display().to_string()];
                assert!(
                    matches!(
                        start(&looping, &env, Link::Display),
                        Err(SpawnError::Spawn(Errno::ELOOP))
                    ),
                    "its interpreter is itself"
                );
                let directory = [dir.path().display().to_string()];
                assert!(matches!(
                    start(&directory, &env, Link::Display),
                    Err(SpawnError::Spawn(Errno::EACCES))
                ));
            },
        );
    }

    /// J-10116, M8 R's C6-7: a searched program's candidates are those `posix_spawnp` tries,
    /// in kokeWM's PATH: a name with a `/` as it is, an empty one none (ENOENT).
    #[test]
    fn a_searched_programs_candidates_are_in_kokewms_path() {
        let sh = super::candidates(c"sh").unwrap();
        assert!(!sh.is_empty());
        assert!(
            sh.iter().all(|path| path.to_bytes().ends_with(b"/sh")),
            "{sh:?}"
        );
        assert_eq!(
            super::candidates(c"/bin/sh"),
            Ok(vec![c"/bin/sh".to_owned()])
        );
        assert_eq!(super::candidates(c""), Err(Errno::ENOENT));
    }
}
