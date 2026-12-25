// SPDX-License-Identifier: GPL-3.0-or-later
//! The state's side of drm-lease-v1 (ADR-044): the lease device's global, listed only to the
//! clients that hold [`ClientCaps::DRM_LEASE`]. Which connectors are on offer and what
//! becomes of the leases asked for is the TTY mode's (`app::tty::leases`), which alone has a
//! KMS device; the other backends never list the global.

use std::io;
use std::os::fd::OwnedFd;

use smithay::reexports::wayland_server::backend::GlobalId;

use super::State;
use super::client::ClientCaps;
use crate::protocols::drm_lease::{DrmLeaseHandler, DrmLeases, Offer};

impl DrmLeaseHandler for State {
    fn drm_leases(&mut self) -> &mut DrmLeases {
        &mut self.drm_leases
    }
}

impl State {
    /// Lists the lease device's global (`listed`), or lists it no longer: then the global,
    /// if it was listed, which is to be destroyed later.
    pub(crate) fn list_lease_device(&mut self, listed: bool) -> Option<GlobalId> {
        if listed {
            self.drm_leases
                .list::<Self>(&self.display, ClientCaps::filter(ClientCaps::DRM_LEASE));
            None
        } else {
            self.drm_leases.unlist::<Self>(&self.display)
        }
    }

    /// The connectors clients may lease from now on.
    pub(crate) fn offer_leases(&mut self, offers: Vec<Offer>) {
        self.drm_leases.offer::<Self>(&self.display, offers);
    }

    /// Sends the clients that bound the lease device an fd each from `open`
    /// ([`DrmLeases::greet`]).
    pub(crate) fn greet_lease_clients(
        &mut self,
        open: impl FnMut() -> io::Result<OwnedFd>,
    ) -> io::Result<()> {
        self.drm_leases.greet::<Self>(&self.display, open)
    }
}
