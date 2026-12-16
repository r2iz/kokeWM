// SPDX-License-Identifier: GPL-3.0-or-later
//! The checks that decide whether the probe may open a device at all.
//!
//! - A run (seat, commits) refuses to start inside a graphical session: it belongs on a VT
//!   login, where the seat is not the desktop's.
//! - The read-only --dry-run opens the primary node without the seat, which would make the
//!   opener the DRM master if nobody else were (drm_auth.c:317-335). So it opens only while
//!   tty2 (the desktop) is shown, and right after opening proves it is not the master:
//!   AUTH_MAGIC is master-only, so EACCES is the one acceptable answer.

use std::io;

use crate::atomic::Errno;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SafetyError {
    #[error("{0} is set: run the probe from a VT login, not inside a graphical session")]
    GraphicalSession(&'static str),
    #[error(
        "{shown} is shown, not {wanted}: the desktop may not be the DRM master, so the device stays closed"
    )]
    DesktopNotShown { shown: String, wanted: &'static str },
    #[error(
        "AUTH_MAGIC did not fail with EACCES ({0:?}): this process may be the DRM master, so the device was closed"
    )]
    MaybeMaster(Option<i32>),
}

/// The VT the desktop runs on, which must be shown while --dry-run reads the device.
pub(crate) const DESKTOP_VT: &str = "tty2";

/// Refuses a run when `var` (an environment lookup) shows a graphical session.
pub(crate) fn refuse_graphical_session(
    var: impl Fn(&str) -> Option<String>,
) -> Result<(), SafetyError> {
    for name in ["WAYLAND_DISPLAY", "DISPLAY"] {
        if var(name).is_some_and(|value| !value.is_empty()) {
            return Err(SafetyError::GraphicalSession(name));
        }
    }
    Ok(())
}

/// Accepts the contents of /sys/class/tty/tty0/active only when it is `DESKTOP_VT`.
pub(crate) fn desktop_is_shown(active: &str) -> Result<(), SafetyError> {
    let shown = active.trim();
    if shown == DESKTOP_VT {
        Ok(())
    } else {
        Err(SafetyError::DesktopNotShown {
            shown: shown.to_owned(),
            wanted: DESKTOP_VT,
        })
    }
}

/// Accepts the result of AUTH_MAGIC(0) only when it is EACCES.
pub(crate) fn not_master(auth_magic: io::Result<()>) -> Result<(), SafetyError> {
    match auth_magic {
        Err(e) if e.raw_os_error() == Some(Errno::EACCES.0) => Ok(()),
        Err(e) => Err(SafetyError::MaybeMaster(e.raw_os_error())),
        Ok(()) => Err(SafetyError::MaybeMaster(None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_refuses_a_graphical_session() {
        let env = |set: &'static [&'static str]| {
            move |name: &str| set.contains(&name).then(|| "x".to_owned())
        };
        assert!(refuse_graphical_session(env(&[])).is_ok());
        assert!(refuse_graphical_session(env(&["XDG_VTNR"])).is_ok());
        assert!(matches!(
            refuse_graphical_session(env(&["WAYLAND_DISPLAY"])),
            Err(SafetyError::GraphicalSession("WAYLAND_DISPLAY"))
        ));
        assert!(matches!(
            refuse_graphical_session(env(&["DISPLAY"])),
            Err(SafetyError::GraphicalSession("DISPLAY"))
        ));
        let empty = |name: &str| (name == "WAYLAND_DISPLAY").then(String::new);
        assert!(refuse_graphical_session(empty).is_ok());
    }

    #[test]
    fn the_dry_run_opens_only_while_the_desktop_vt_is_shown() {
        assert!(desktop_is_shown("tty2\n").is_ok());
        assert!(matches!(
            desktop_is_shown("tty3\n"),
            Err(SafetyError::DesktopNotShown { shown, wanted: "tty2" }) if shown == "tty3"
        ));
        assert!(desktop_is_shown("tty20").is_err());
        assert!(desktop_is_shown("").is_err());
    }

    #[test]
    fn only_eacces_proves_the_probe_is_not_the_master() {
        assert!(not_master(Err(io::Error::from_raw_os_error(13))).is_ok());
        assert!(matches!(
            not_master(Err(io::Error::from_raw_os_error(22))),
            Err(SafetyError::MaybeMaster(Some(22)))
        ));
        assert!(matches!(
            not_master(Ok(())),
            Err(SafetyError::MaybeMaster(None))
        ));
        assert!(matches!(
            not_master(Err(io::Error::other("x"))),
            Err(SafetyError::MaybeMaster(None))
        ));
    }
}
