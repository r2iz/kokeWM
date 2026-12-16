// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemons a test starts in its sandbox (m3-plan 3 の 47, 3 の 48, 6.2): a private
//! `dbus-daemon` for the session or the system bus, with only the test's service
//! directories, and a minimal private PipeWire that opens no device.
//!
//! Each listens only on its socket in the sandbox's runtime directory, gets the sandbox's
//! environment alone, and runs in a process group of its own, which is ended when it is
//! dropped (what it started, such as the services a bus activated, with it). The addresses
//! they give are checked to be the sandbox's (`testkit::addresses`, `Sandbox::check`), so
//! that a test hands what it starts only these.

mod bus;
mod daemon;
mod pipewire;

use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::time::Duration;

pub use bus::{BusKind, PrivateBus};
pub use pipewire::PrivatePipeWire;

use super::addresses::AddressError;
use super::sandbox::SandboxError;

/// Why a daemon could not be started for a test, or was refused.
#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    /// Its address is outside the sandbox, or leaves the socket to a default.
    #[error(transparent)]
    Address(#[from] AddressError),
    /// Its command leaves the sandbox.
    #[error(transparent)]
    Sandbox(#[from] SandboxError),
    /// A directory it is given is not inside the sandbox (or is reached through a link).
    #[error("{} is not inside the sandbox", .0.display())]
    Outside(PathBuf),
    /// A file of its configuration could not be written.
    #[error("cannot write {}: {source}", path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// What writing it reported.
        #[source]
        source: io::Error,
    },
    /// It could not be started.
    #[error("cannot start {program}: {source}")]
    Start {
        /// The program.
        program: &'static str,
        /// What starting it reported.
        #[source]
        source: io::Error,
    },
    /// It ended before it listened.
    #[error("{program} ended at its start ({status}); its log is {}", log.display())]
    Ended {
        /// The program.
        program: &'static str,
        /// How it ended.
        status: ExitStatus,
        /// Its log.
        log: PathBuf,
    },
    /// It did not listen in time.
    #[error("{program} did not listen on {} within {timeout:?}; its log is {}", socket.display(), log.display())]
    NoSocket {
        /// The program.
        program: &'static str,
        /// The socket it should have made.
        socket: PathBuf,
        /// How long the start waited.
        timeout: Duration,
        /// Its log.
        log: PathBuf,
    },
    /// It opened devices it must leave alone (sound, cameras).
    #[error("{program} opened devices: {devices:?}")]
    Devices {
        /// The program.
        program: &'static str,
        /// What its descriptors name.
        devices: Vec<PathBuf>,
    },
    /// Its descriptors could not be read.
    #[error("cannot read the descriptors of {program}: {source}")]
    Descriptors {
        /// The program.
        program: &'static str,
        /// What reading them reported.
        #[source]
        source: io::Error,
    },
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::testkit::addresses::SOCKET_PATH_MAX;
    use crate::testkit::sandbox::{Sandbox, SandboxDir};

    /// A fresh sandbox of `test` whose runtime directory's path is `len` bytes long.
    fn sandbox_with_runtime_len(test: &str, len: usize) -> Sandbox {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/sb");
        fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let name = format!("{test}-{}-", std::process::id());
        let pad = len
            .checked_sub(base.as_os_str().len() + 1 + name.len() + "/run".len())
            .unwrap_or_else(|| panic!("{} is too deep for this test", base.display()));
        let root = base.join(format!("{name}{}", "x".repeat(pad)));
        let _ = fs::remove_dir_all(&root);
        let sandbox = Sandbox::create(root).expect("a sandbox");
        assert_eq!(sandbox.dir(SandboxDir::Runtime).as_os_str().len(), len);
        sandbox
    }

    /// Whether `started` is the refusal of a socket path that does not fit a unix address,
    /// naming `socket`, and the daemon did not start (it left no log).
    fn refused_too_long<T: std::fmt::Debug>(
        sandbox: &Sandbox,
        started: &Result<T, DaemonError>,
        socket: &str,
    ) -> bool {
        let named = matches!(
            started,
            Err(DaemonError::Address(AddressError::TooLong { path, len, .. }))
                if path.ends_with(socket) && *len > SOCKET_PATH_MAX
        );
        let logs = fs::read_dir(sandbox.dir(SandboxDir::Runtime))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".log"))
            .count();
        named && logs == 0
    }

    /// PipeWire listens on its remote and on `<remote>-manager` next to it: when only the
    /// remote fits a unix address, the start is refused by name before PipeWire runs (it
    /// would end with its exit code 220 instead: J-1043, a worktree under `target/`).
    #[test]
    fn pipewire_is_refused_when_its_manager_socket_does_not_fit() {
        let len = SOCKET_PATH_MAX - "/pipewire-0-manager".len() + 1;
        let sandbox = sandbox_with_runtime_len("pw-long", len);
        assert!(sandbox.pipewire_remote().as_os_str().len() <= SOCKET_PATH_MAX);

        let started = PrivatePipeWire::start(&sandbox);

        assert!(
            refused_too_long(&sandbox, &started, "pipewire-0-manager"),
            "{started:?}"
        );
    }

    /// A bus whose socket does not fit a unix address is refused by name before
    /// `dbus-daemon` runs (it would end with its exit code 1 instead).
    #[test]
    fn a_bus_is_refused_when_its_socket_does_not_fit() {
        let len = SOCKET_PATH_MAX - "/system_bus_socket".len() + 1;
        let sandbox = sandbox_with_runtime_len("bus-long", len);

        let started = PrivateBus::start(&sandbox, BusKind::System, &[]);

        assert!(
            refused_too_long(&sandbox, &started, "system_bus_socket"),
            "{started:?}"
        );
    }
}
