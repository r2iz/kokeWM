// SPDX-License-Identifier: GPL-3.0-or-later
//! Input injection into a host compositor (M2 plan, 4.11, 6.4): the guard in front of it
//! ([`connect`]), and the injector the e2e tests type and point with ([`HostInjector`]).
//! Tests create virtual input devices only on the headless host that the e2e harness
//! started, never on the user's desktop. The kernel's virtual input devices are never used
//! at all (`scripts/check-forbidden.sh`).

mod injector;
mod keyboard;

use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

pub use injector::{HostInjector, InjectError};
pub use keyboard::KeymapError;

/// Why a host socket was refused for input injection.
#[derive(Debug, thiserror::Error)]
pub enum HostInputError {
    /// The socket path is relative: it would resolve against the test's own runtime
    /// directory or working directory.
    #[error("the host socket {} is not an absolute path", .0.display())]
    NotAbsolute(PathBuf),
    /// The runtime directory is a desktop session's, or is inside or holds one.
    #[error(
        "{} overlaps a desktop session's runtime directory {}, not a harness's",
        runtime_dir.display(),
        desktop.display()
    )]
    DesktopRuntimeDir {
        /// The runtime directory given to the guard.
        runtime_dir: PathBuf,
        /// The desktop runtime directory that it is in or holds.
        desktop: PathBuf,
    },
    /// The socket (symbolic links resolved) is not inside the harness's runtime directory.
    #[error(
        "the host socket {} is outside the harness's runtime directory {}",
        socket.display(),
        runtime_dir.display()
    )]
    OutsideRuntimeDir {
        /// The socket path, resolved.
        socket: PathBuf,
        /// The runtime directory, resolved.
        runtime_dir: PathBuf,
    },
    /// A path could not be resolved (it does not exist, for one).
    #[error("cannot resolve {}: {source}", path.display())]
    Resolve {
        /// The path.
        path: PathBuf,
        /// What resolving it reported.
        #[source]
        source: io::Error,
    },
    /// The socket could not be connected to.
    #[error("cannot connect to the host socket {}: {source}", socket.display())]
    Connect {
        /// The socket.
        socket: PathBuf,
        /// What connecting reported.
        #[source]
        source: io::Error,
    },
    /// The socket's peer credentials could not be read.
    #[error("cannot read the peer of the host socket {}: {source}", socket.display())]
    PeerCredentials {
        /// The socket.
        socket: PathBuf,
        /// What `SO_PEERCRED` reported.
        #[source]
        source: io::Error,
    },
    /// Another process than the host the harness started listens on the socket.
    #[error(
        "the host socket {} is served by pid {served_by}, not by the harness's host (pid {host})",
        socket.display()
    )]
    ForeignHost {
        /// The socket.
        socket: PathBuf,
        /// The pid of the host that the harness started.
        host: u32,
        /// The pid of the process that listens on the socket.
        served_by: u32,
    },
}

/// Connects to a host compositor's Wayland socket for creating virtual input devices on
/// it, once the host is known to be the harness's own:
/// - `runtime_dir` neither is, nor is inside, nor holds a desktop session's runtime
///   directory (`/run/user/*`, or the test process's own `XDG_RUNTIME_DIR`);
/// - `socket` is an absolute path and, symbolic links and `..` resolved, inside
///   `runtime_dir`;
/// - the process that listens on it (`SO_PEERCRED`) is `host_pid`, the host the harness
///   started.
///
/// The caller hands the stream to its Wayland connection. Tests panic on an error.
pub fn connect(
    socket: &Path,
    runtime_dir: &Path,
    host_pid: u32,
) -> Result<UnixStream, HostInputError> {
    let runtime_dir = check_runtime_dir(runtime_dir, &desktop_runtime_dirs())?;
    if !socket.is_absolute() {
        return Err(HostInputError::NotAbsolute(socket.to_owned()));
    }
    let socket = resolve(socket)?;
    if !socket.starts_with(&runtime_dir) {
        return Err(HostInputError::OutsideRuntimeDir {
            socket,
            runtime_dir,
        });
    }
    let stream = UnixStream::connect(&socket).map_err(|source| HostInputError::Connect {
        socket: socket.clone(),
        source,
    })?;
    let peer = rustix::net::sockopt::socket_peercred(&stream).map_err(|e| {
        HostInputError::PeerCredentials {
            socket: socket.clone(),
            source: e.into(),
        }
    })?;
    // A pid is positive.
    let served_by = peer.pid.as_raw_nonzero().get().unsigned_abs();
    if served_by != host_pid {
        return Err(HostInputError::ForeignHost {
            socket,
            host: host_pid,
            served_by,
        });
    }
    Ok(stream)
}

/// The runtime directories of desktop sessions: every user's under `/run/user`, and the
/// test process's own.
fn desktop_runtime_dirs() -> Vec<PathBuf> {
    let own = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    [PathBuf::from("/run/user")]
        .into_iter()
        .chain(own)
        .collect()
}

/// `runtime_dir` resolved, unless it is, is inside, or holds one of `desktop`.
fn check_runtime_dir(runtime_dir: &Path, desktop: &[PathBuf]) -> Result<PathBuf, HostInputError> {
    let resolved = resolve(runtime_dir)?;
    for dir in desktop {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if resolved.starts_with(&dir) || dir.starts_with(&resolved) {
            return Err(HostInputError::DesktopRuntimeDir {
                runtime_dir: runtime_dir.to_owned(),
                desktop: dir,
            });
        }
    }
    Ok(resolved)
}

fn resolve(path: &Path) -> Result<PathBuf, HostInputError> {
    path.canonicalize()
        .map_err(|source| HostInputError::Resolve {
            path: path.to_owned(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::MetadataExt as _;
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    static DIRS: AtomicU32 = AtomicU32::new(0);

    /// A fresh directory under the workspace's `target/`, standing in for a harness's
    /// runtime directory or a place outside it.
    fn new_dir(test: &str) -> PathBuf {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/testkit-host-input");
        let n = DIRS.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("{test}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn own_pid() -> u32 {
        std::process::id()
    }

    /// This user's desktop runtime directory, `/run/user/<uid>`.
    fn own_desktop_runtime_dir() -> PathBuf {
        let uid = fs::metadata("/proc/self").unwrap().uid();
        PathBuf::from(format!("/run/user/{uid}"))
    }

    /// A socket name in this user's desktop runtime directory that nothing listens on: a
    /// guard that let it through would fail to connect, never reach the desktop.
    fn absent_desktop_socket() -> PathBuf {
        own_desktop_runtime_dir().join("kokewm-guard-absent")
    }

    #[test]
    fn connects_to_the_harness_host() {
        let runtime = new_dir("ok");
        let socket = runtime.join("wayland-1");
        let _host = UnixListener::bind(&socket).unwrap();

        let stream = connect(&socket, &runtime, own_pid());

        assert!(stream.is_ok(), "{stream:?}");
        fs::remove_dir_all(&runtime).unwrap();
    }

    #[test]
    fn refuses_a_host_that_is_not_the_one_the_harness_started() {
        let runtime = new_dir("foreign");
        let socket = runtime.join("wayland-1");
        let _host = UnixListener::bind(&socket).unwrap();
        let started = own_pid() + 1;

        let refused = connect(&socket, &runtime, started);

        assert!(
            matches!(refused, Err(HostInputError::ForeignHost { host, served_by, .. })
                if host == started && served_by == own_pid()),
            "{refused:?}"
        );
        fs::remove_dir_all(&runtime).unwrap();
    }

    #[test]
    fn refuses_a_relative_socket_path() {
        let runtime = new_dir("relative");

        let refused = connect(Path::new("wayland-1"), &runtime, own_pid());

        assert!(
            matches!(refused, Err(HostInputError::NotAbsolute(_))),
            "{refused:?}"
        );
        fs::remove_dir_all(&runtime).unwrap();
    }

    /// A socket outside the runtime directory, named directly, through `..`, or through a
    /// symbolic link inside the runtime directory.
    #[test]
    fn refuses_a_socket_outside_the_runtime_directory() {
        let runtime = new_dir("inside");
        let elsewhere = new_dir("outside");
        let socket = elsewhere.join("wayland-0");
        let _other = UnixListener::bind(&socket).unwrap();
        std::os::unix::fs::symlink(&socket, runtime.join("wayland-1")).unwrap();
        let dotdot = runtime
            .join("..")
            .join(elsewhere.file_name().unwrap())
            .join("wayland-0");

        for path in [socket.clone(), dotdot, runtime.join("wayland-1")] {
            let refused = connect(&path, &runtime, own_pid());
            assert!(
                matches!(refused, Err(HostInputError::OutsideRuntimeDir { .. })),
                "{}: {refused:?}",
                path.display()
            );
        }
        fs::remove_dir_all(&runtime).unwrap();
        fs::remove_dir_all(&elsewhere).unwrap();
    }

    /// The runtime directory of a desktop session is never a harness's, whatever socket is
    /// named in it: the check refuses before anything is opened.
    #[test]
    fn refuses_a_desktop_runtime_directory() {
        let desktop = new_dir("desktop");
        let nested = desktop.join("sub");
        fs::create_dir(&nested).unwrap();

        for runtime in [&desktop, &nested] {
            let refused = check_runtime_dir(runtime, std::slice::from_ref(&desktop));
            assert!(
                matches!(refused, Err(HostInputError::DesktopRuntimeDir { .. })),
                "{}: {refused:?}",
                runtime.display()
            );
        }
        let harness = new_dir("harness");
        assert!(check_runtime_dir(&harness, std::slice::from_ref(&desktop)).is_ok());
        fs::remove_dir_all(&desktop).unwrap();
        fs::remove_dir_all(&harness).unwrap();
    }

    /// A directory that holds a desktop session's runtime directory (`/run` holds
    /// `/run/user`) is no harness's either: a socket inside it could be the desktop's.
    #[test]
    fn refuses_a_runtime_directory_that_holds_a_desktop_one() {
        let holder = new_dir("holder");
        let desktop = holder.join("run/user");

        let refused = check_runtime_dir(&holder, std::slice::from_ref(&desktop));

        assert!(
            matches!(refused, Err(HostInputError::DesktopRuntimeDir { .. })),
            "{refused:?}"
        );
        fs::remove_dir_all(&holder).unwrap();
    }

    /// `connect` itself refuses the user's own runtime directory, and `/run` and `/`, which
    /// hold every user's, before it looks at the socket.
    #[test]
    fn connect_refuses_the_desktop_runtime_directories() {
        let own = own_desktop_runtime_dir();

        for runtime in [own.as_path(), Path::new("/run"), Path::new("/")] {
            let refused = connect(&absent_desktop_socket(), runtime, 1);
            assert!(
                matches!(refused, Err(HostInputError::DesktopRuntimeDir { .. })),
                "{}: {refused:?}",
                runtime.display()
            );
        }
    }

    #[test]
    fn the_desktop_runtime_directories_cover_every_user_session() {
        let dirs = desktop_runtime_dirs();

        assert!(dirs.contains(&PathBuf::from("/run/user")), "{dirs:?}");
        if let Some(own) = std::env::var_os("XDG_RUNTIME_DIR") {
            assert!(dirs.contains(&PathBuf::from(own)), "{dirs:?}");
        }
    }
}
