// SPDX-License-Identifier: GPL-3.0-or-later
//! The primary node opened read-only without the seat, for --dry-run (plan 4): opened only
//! while the desktop VT is shown, proven not to be the DRM master right after opening
//! (`safety`), then given the universal-planes and atomic client capabilities (which need no
//! master) so that every property shows. It never commits: ATOMIC is master-only anyway.

use std::fs::{self, File};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use drm::ClientCapability;
use drm::Device as _;

use super::DeviceError;
use crate::safety::{desktop_is_shown, not_master};

/// Which VT the kernel shows.
const ACTIVE_VT: &str = "/sys/class/tty/tty0/active";

/// A primary node opened read-only, not the DRM master.
pub(crate) struct ReadOnlyCard(File);

impl AsFd for ReadOnlyCard {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl drm::Device for ReadOnlyCard {}

impl drm::control::Device for ReadOnlyCard {}

/// Opens `path` for reading its facts; see the module documentation for the guards.
pub(crate) fn open_read_only(path: &Path) -> Result<ReadOnlyCard, DeviceError> {
    let shown = fs::read_to_string(ACTIVE_VT).map_err(|source| DeviceError::Read {
        path: ACTIVE_VT.into(),
        source,
    })?;
    desktop_is_shown(&shown)?;
    let file = File::open(path).map_err(|source| DeviceError::Read {
        path: path.to_owned(),
        source,
    })?;
    not_master(drm_ffi::auth::auth_magic_token(file.as_fd(), 0).map(drop))?;
    let card = ReadOnlyCard(file);
    for (capability, name) in [
        (ClientCapability::UniversalPlanes, "UNIVERSAL_PLANES"),
        (ClientCapability::Atomic, "ATOMIC"),
    ] {
        card.set_client_capability(capability, true)
            .map_err(|source| DeviceError::ClientCapability {
                capability: name,
                source,
            })?;
    }
    Ok(card)
}
