// SPDX-License-Identifier: GPL-3.0-or-later
//! Where kokeWM listens (m2-plan 3.38): `$XDG_RUNTIME_DIR/kokewm-<WAYLAND_DISPLAY>.sock`, so
//! that a client of a kokeWM finds its socket from its own environment. There is no fallback
//! to `/run/user/<uid>`: without a runtime directory there is no socket.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The variable that names kokeWM's socket for a client, overriding the runtime directory
/// and the display.
pub const SOCKET_ENV: &str = "KOKEWM_SOCKET";
/// The variable of the runtime directory.
pub const RUNTIME_DIR_ENV: &str = "XDG_RUNTIME_DIR";
/// The variable of the Wayland display.
pub const DISPLAY_ENV: &str = "WAYLAND_DISPLAY";

/// The socket's address cannot be worked out.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AddressError {
    /// `XDG_RUNTIME_DIR` is not set, or empty.
    #[error("XDG_RUNTIME_DIR is not set")]
    NoRuntimeDir,
    /// `XDG_RUNTIME_DIR` is not an absolute path.
    #[error("XDG_RUNTIME_DIR is not an absolute path: {0:?}")]
    RelativeRuntimeDir(PathBuf),
    /// `WAYLAND_DISPLAY` is not set, or empty (a client only).
    #[error("WAYLAND_DISPLAY is not set, and neither is KOKEWM_SOCKET")]
    NoDisplay,
    /// The display has no name to put in the socket's (it ends in `/`, or is `..`).
    #[error("the Wayland display {0:?} has no socket name")]
    BadDisplay(OsString),
}

/// The socket of the kokeWM that serves the Wayland display `display` (the name of its
/// socket, or a path to it; only the last component counts) in `runtime_dir`
/// (`XDG_RUNTIME_DIR`).
pub fn socket_path(runtime_dir: Option<&OsStr>, display: &OsStr) -> Result<PathBuf, AddressError> {
    let runtime_dir = Path::new(
        runtime_dir
            .filter(|dir| !dir.is_empty())
            .ok_or(AddressError::NoRuntimeDir)?,
    );
    if !runtime_dir.is_absolute() {
        return Err(AddressError::RelativeRuntimeDir(runtime_dir.into()));
    }
    let display_name = Path::new(display)
        .file_name()
        .ok_or_else(|| AddressError::BadDisplay(display.into()))?;
    let mut name = OsString::from("kokewm-");
    name.push(display_name);
    name.push(".sock");
    Ok(runtime_dir.join(name))
}

/// The socket a client connects to: `socket` (`KOKEWM_SOCKET`) if set, otherwise the
/// [`socket_path`] of `display` (`WAYLAND_DISPLAY`) in `runtime_dir` (`XDG_RUNTIME_DIR`).
/// Empty values count as unset.
pub fn client_socket_path(
    socket: Option<&OsStr>,
    runtime_dir: Option<&OsStr>,
    display: Option<&OsStr>,
) -> Result<PathBuf, AddressError> {
    if let Some(socket) = socket.filter(|s| !s.is_empty()) {
        return Ok(socket.into());
    }
    let display = display
        .filter(|d| !d.is_empty())
        .ok_or(AddressError::NoDisplay)?;
    socket_path(runtime_dir, display)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use super::{AddressError, client_socket_path, socket_path};

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    #[test]
    fn the_socket_is_named_after_the_display_in_the_runtime_dir() {
        let table: [(Option<&str>, &str, Result<PathBuf, AddressError>); 8] = [
            (
                Some("/run/user/1000"),
                "wayland-1",
                Ok("/run/user/1000/kokewm-wayland-1.sock".into()),
            ),
            (
                Some("/run/user/1000/"),
                "kokewm-0",
                Ok("/run/user/1000/kokewm-kokewm-0.sock".into()),
            ),
            (
                Some("/run/user/1000"),
                "/elsewhere/wayland-9",
                Ok("/run/user/1000/kokewm-wayland-9.sock".into()),
            ),
            (None, "wayland-1", Err(AddressError::NoRuntimeDir)),
            (Some(""), "wayland-1", Err(AddressError::NoRuntimeDir)),
            (
                Some("run/user"),
                "wayland-1",
                Err(AddressError::RelativeRuntimeDir("run/user".into())),
            ),
            (
                Some("/run/user/1000"),
                "",
                Err(AddressError::BadDisplay("".into())),
            ),
            (
                Some("/run/user/1000"),
                "..",
                Err(AddressError::BadDisplay("..".into())),
            ),
        ];
        for (runtime_dir, display, expected) in table {
            assert_eq!(
                socket_path(runtime_dir.map(os), os(display)),
                expected,
                "{runtime_dir:?} {display:?}"
            );
        }
    }

    #[test]
    fn a_client_takes_kokewm_socket_first_then_its_display() {
        let run = Some(os("/run/user/1000"));
        let display = Some(os("wayland-1"));
        assert_eq!(
            client_socket_path(Some(os("/tmp/x/k.sock")), None, None),
            Ok("/tmp/x/k.sock".into())
        );
        assert_eq!(
            client_socket_path(Some(os("/tmp/x/k.sock")), run, display),
            Ok("/tmp/x/k.sock".into())
        );
        assert_eq!(
            client_socket_path(None, run, display),
            Ok("/run/user/1000/kokewm-wayland-1.sock".into())
        );
        assert_eq!(
            client_socket_path(Some(os("")), run, display),
            Ok("/run/user/1000/kokewm-wayland-1.sock".into())
        );
        assert_eq!(
            client_socket_path(None, run, None),
            Err(AddressError::NoDisplay)
        );
        assert_eq!(
            client_socket_path(None, run, Some(os(""))),
            Err(AddressError::NoDisplay)
        );
        assert_eq!(
            client_socket_path(None, None, display),
            Err(AddressError::NoRuntimeDir)
        );
    }
}
