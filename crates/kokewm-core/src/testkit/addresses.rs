// SPDX-License-Identifier: GPL-3.0-or-later
//! The addresses a test may hand to what it starts (m3-plan 3 の 47): only a socket of its
//! sandbox, never the user's session bus, the system bus or the user's PipeWire, and never
//! one that leaves the socket to a default.
//!
//! zbus falls back to `$XDG_RUNTIME_DIR/bus` and `/var/run/dbus/system_bus_socket`, and
//! PipeWire to `$XDG_RUNTIME_DIR/pipewire-0`: a test that hands kokeWM such an address, or
//! none, lets it take names on the user's bus, put nodes on the user's PipeWire or take an
//! inhibitor from the real logind. The user's runtime directory need not be under `/run`,
//! so an address must name a socket path of its own inside the sandbox (without `..` and
//! without a symbolic link: [`Sandbox`]'s rule), where a test's sockets live.

use std::path::{Path, PathBuf};

use super::sandbox::Sandbox;

/// The longest socket path a unix address holds, in bytes (`sun_path` is 108 with its NUL).
pub const SOCKET_PATH_MAX: usize = 107;

/// Why a test may not hand out an address.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    /// It names a socket outside the sandbox (or one reached through `..` or a symbolic
    /// link): the user's session bus, the system bus or the user's PipeWire among them.
    #[error("{address:?} names {}, outside the sandbox", path.display())]
    Outside {
        /// The address.
        address: String,
        /// The socket it names.
        path: PathBuf,
    },
    /// It names no socket path of its own: a transport that finds its socket by itself or
    /// elsewhere (`unix:runtime=yes`, `unix:dir=`, `autolaunch:`, `tcp:`, ...), a relative
    /// PipeWire name, or nothing.
    #[error("{address:?} names no socket path of its own")]
    NotExplicit {
        /// The address.
        address: String,
    },
    /// It names a socket path longer than a unix address holds ([`SOCKET_PATH_MAX`]): it can
    /// be neither bound nor reached, and a daemon told to listen there ends with an exit code
    /// of its own. A shorter sandbox root fixes it (`Sandbox::for_test`).
    #[error(
        "{address:?} names {} ({len} bytes), longer than a unix address holds \
         ({SOCKET_PATH_MAX} bytes): give the sandbox a shorter root",
        path.display()
    )]
    TooLong {
        /// The address.
        address: String,
        /// The socket it names.
        path: PathBuf,
        /// The socket path's length in bytes.
        len: usize,
    },
}

/// Accepts a D-Bus address only when each of its entries (`;`-separated) is
/// `unix:path=PATH`, with an absolute PATH (`%XX` escapes decoded) inside `sandbox` that
/// fits a unix address ([`SOCKET_PATH_MAX`]).
pub fn check_bus_address(sandbox: &Sandbox, address: &str) -> Result<(), AddressError> {
    let not_explicit = || AddressError::NotExplicit {
        address: address.to_owned(),
    };
    if address.is_empty() {
        return Err(not_explicit());
    }
    for entry in address.split(';') {
        let keys = entry.strip_prefix("unix:").ok_or_else(not_explicit)?;
        let mut path = None;
        for pair in keys.split(',') {
            match pair.split_once('=') {
                Some(("path", value)) => path = Some(unescape(value).ok_or_else(not_explicit)?),
                Some(("guid", _)) => {}
                _ => return Err(not_explicit()),
            }
        }
        check_socket(sandbox, address, &path.ok_or_else(not_explicit)?)?;
    }
    Ok(())
}

/// Accepts a PipeWire remote only when it is an absolute socket path inside `sandbox` (a
/// name such as `pipewire-0` resolves in the runtime directory) that fits a unix address
/// ([`SOCKET_PATH_MAX`]).
pub fn check_pipewire_remote(sandbox: &Sandbox, remote: &str) -> Result<(), AddressError> {
    check_socket(sandbox, remote, remote)
}

/// Accepts the socket `path` of `address` when it is absolute, inside `sandbox` and short
/// enough for a unix address.
fn check_socket(sandbox: &Sandbox, address: &str, path: &str) -> Result<(), AddressError> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(AddressError::NotExplicit {
            address: address.to_owned(),
        });
    }
    if !sandbox.contains(path) {
        return Err(AddressError::Outside {
            address: address.to_owned(),
            path: path.to_owned(),
        });
    }
    let len = path.as_os_str().len();
    if len > SOCKET_PATH_MAX {
        return Err(AddressError::TooLong {
            address: address.to_owned(),
            path: path.to_owned(),
            len,
        });
    }
    Ok(())
}

/// A D-Bus address value with its `%XX` escapes decoded; `None` when an escape is malformed
/// or the result is no UTF-8.
fn unescape(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        if b == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(b);
            rest = tail;
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sandbox::SandboxDir;

    fn sandbox(test: &str) -> Sandbox {
        Sandbox::for_test(&format!("addr-{test}")).expect("a sandbox")
    }

    fn run_dir(sandbox: &Sandbox) -> String {
        sandbox
            .dir(SandboxDir::Runtime)
            .to_str()
            .unwrap()
            .to_owned()
    }

    fn outside(sandbox: &Sandbox, address: &str) -> bool {
        matches!(
            check_bus_address(sandbox, address),
            Err(AddressError::Outside { .. })
        )
    }

    fn not_explicit(sandbox: &Sandbox, address: &str) -> bool {
        matches!(
            check_bus_address(sandbox, address),
            Err(AddressError::NotExplicit { .. })
        )
    }

    #[test]
    fn the_users_and_the_systems_buses_are_refused_however_they_are_spelled() {
        let sandbox = sandbox("real");
        let run = run_dir(&sandbox);
        for address in [
            "unix:path=/run/user/1000/bus",
            "unix:path=/run/user/1000/bus,guid=0123456789abcdef0123456789abcdef",
            "unix:path=%2frun%2fuser%2f1000%2fbus",
            "unix:path=/run/user/1000/../1000/./bus",
            "unix:path=/run/dbus/system_bus_socket",
            "unix:path=/var/run/dbus/system_bus_socket",
            "unix:path=/run/user/60578/bus",
            "unix:path=/../run/dbus/system_bus_socket",
            &format!("unix:path={run}/bus;unix:path=/run/user/1000/bus"),
            &format!("unix:path={run}{}/run/user/1000/bus", "/..".repeat(32)),
        ] {
            assert!(outside(&sandbox, address), "{address}");
        }
    }

    /// The user's runtime directory need not be under `/run` (the gates' own is under
    /// `target/`): only the sandbox's sockets are accepted, not anything outside `/run`.
    #[test]
    fn a_socket_outside_the_sandbox_is_refused_wherever_it_is() {
        let sandbox = sandbox("elsewhere");
        let run = run_dir(&sandbox);
        for address in [
            "unix:path=/tmp/runtime-user/bus".to_owned(),
            format!("unix:path={run}/../bus"),
            format!("unix:path={run}/bus;unix:path=/tmp/runtime-user/bus"),
        ] {
            assert!(outside(&sandbox, &address), "{address}");
        }
        for remote in [
            "/tmp/runtime-user/pipewire-0".to_owned(),
            format!("{run}/../pipewire-0"),
        ] {
            assert!(
                matches!(
                    check_pipewire_remote(&sandbox, &remote),
                    Err(AddressError::Outside { .. })
                ),
                "{remote}"
            );
        }
    }

    /// A link in the sandbox may lead anywhere: a socket reached through one is refused.
    #[test]
    fn a_socket_through_a_symbolic_link_is_refused() {
        let sandbox = sandbox("link");
        let link = sandbox.dir(SandboxDir::Runtime).join("user");
        std::os::unix::fs::symlink("/run/user/1000", &link).unwrap();
        let link = link.to_str().unwrap();

        assert!(outside(&sandbox, &format!("unix:path={link}/bus")));
        assert!(matches!(
            check_pipewire_remote(&sandbox, &format!("{link}/pipewire-0")),
            Err(AddressError::Outside { .. })
        ));
    }

    #[test]
    fn an_address_that_leaves_its_socket_to_a_default_is_refused() {
        let sandbox = sandbox("default");
        for address in [
            "",
            "unix:runtime=yes",
            "unix:abstract=/tmp/dbus-x",
            "unix:dir=/tmp",
            "unix:tmpdir=/tmp",
            "autolaunch:",
            "systemd:",
            "tcp:host=localhost,port=4000",
            "unix:path=bus",
            "unix:guid=0123456789abcdef0123456789abcdef",
            "unix:path=/a/%zzbus",
        ] {
            assert!(not_explicit(&sandbox, address), "{address:?}");
        }
    }

    #[test]
    fn a_sandbox_socket_is_accepted() {
        let sandbox = sandbox("accepted");
        let run = run_dir(&sandbox);
        for address in [
            format!("unix:path={run}/bus"),
            format!("unix:path={run}/system_bus_socket,guid=0123456789abcdef0123456789abcdef"),
            format!("unix:path={run}/bus;unix:path={run}/bus2"),
            format!("unix:path={}%2fbus", run.replace('/', "%2f")),
        ] {
            assert_eq!(check_bus_address(&sandbox, &address), Ok(()), "{address}");
        }
        assert_eq!(
            check_pipewire_remote(&sandbox, &format!("{run}/pipewire-0")),
            Ok(())
        );
    }

    /// A unix address holds at most 107 bytes of path: a longer socket path is refused by
    /// name, before a daemon told to listen there fails with an exit code of its own (J-1043:
    /// PipeWire's exit 220, dbus-daemon's 1 in a worktree under `target/`).
    #[test]
    fn a_socket_path_too_long_for_a_unix_address_is_refused() {
        let sandbox = sandbox("long");
        let run = run_dir(&sandbox);
        let fits = format!("{run}/{}", "s".repeat(SOCKET_PATH_MAX - run.len() - 1));
        let over = format!("{fits}s");
        assert_eq!(fits.len(), SOCKET_PATH_MAX);

        assert_eq!(check_pipewire_remote(&sandbox, &fits), Ok(()));
        assert_eq!(
            check_bus_address(&sandbox, &format!("unix:path={fits}")),
            Ok(())
        );
        assert_eq!(
            check_pipewire_remote(&sandbox, &over),
            Err(AddressError::TooLong {
                address: over.clone(),
                path: PathBuf::from(&over),
                len: SOCKET_PATH_MAX + 1,
            })
        );
        let address = format!("unix:path={run}/bus;unix:path={over}");
        assert_eq!(
            check_bus_address(&sandbox, &address),
            Err(AddressError::TooLong {
                address: address.clone(),
                path: PathBuf::from(&over),
                len: SOCKET_PATH_MAX + 1,
            })
        );
    }

    #[test]
    fn pipewire_takes_only_a_socket_path_of_the_sandbox() {
        let sandbox = sandbox("pipewire");
        for remote in [
            "/run/user/1000/pipewire-0",
            "/run/user/1000/pipewire-0-manager",
            "/run/user/1000/../1000/pipewire-0",
        ] {
            assert!(
                matches!(
                    check_pipewire_remote(&sandbox, remote),
                    Err(AddressError::Outside { .. })
                ),
                "{remote}"
            );
        }
        for remote in ["", "pipewire-0", "./pipewire-0"] {
            assert!(
                matches!(
                    check_pipewire_remote(&sandbox, remote),
                    Err(AddressError::NotExplicit { .. })
                ),
                "{remote:?}"
            );
        }
    }
}
