// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's DRM leases on the KMS device. Runs on real hardware only.

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::thread;
use std::time::Duration;

use rustix::io::Errno;
use smithay::backend::drm::{DrmDeviceFd, PlaneClaim};
use smithay::reexports::drm::control::{
    self, AtomicCommitFlags, Device as _, LeaseId, RawResourceHandle, crtc,
};

use super::super::atomic_plan::{AtomicPlan, cleared, cleared_after_lease, planes_off};
use super::super::card::primary_plane;
use super::super::device_test::read_snapshot;
use super::super::lease::{
    LeaseError, LeaseHead, LeaseKms, LeaseNumber, Leased, LeasedHead, LesseeId,
};
use super::{KmsDevice, atomic_request};

/// How often, and how far apart, the end of a lease asks whether the lessee's last frame is
/// shown: for some refreshes.
const LAST_FRAME_ASKS: u32 = 10;
const LAST_FRAME_ASK: Duration = Duration::from_millis(4);

/// Revokes the kernel's lease of `lessee`, or finds it gone with its lessee's fd.
fn revoke(fd: &DrmDeviceFd, LesseeId(lessee): LesseeId) -> io::Result<()> {
    match LeaseId::new(lessee).map_or(Ok(()), |id| fd.revoke_lease(id)) {
        Err(e) if Errno::from_io_error(&e) == Some(Errno::NOENT) => Ok(()),
        revoked => revoked,
    }
}

/// Commits `plan`, a modeset, once what was committed to its CRTCs before is done.
fn modeset(fd: &DrmDeviceFd, plan: Option<AtomicPlan>) -> io::Result<()> {
    let Some(plan) = plan else {
        return Ok(());
    };
    let request = atomic_request(plan.writes())?;
    fd.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)
}

/// Commits `plan`, planes to take off, once the lessee's last frame is shown: with EBUSY it
/// fails when that is not soon. A frame whose GPU work hangs is not shown before the kernel
/// resets the GPU, and a [`modeset`] would hold the session up until then.
fn take_off(fd: &DrmDeviceFd, plan: Option<AtomicPlan>) -> io::Result<()> {
    let Some(plan) = plan else {
        return Ok(());
    };
    let request = atomic_request(plan.writes())?;
    for _ in 0..LAST_FRAME_ASKS {
        match fd.atomic_commit(AtomicCommitFlags::NONBLOCK, request.clone()) {
            Err(e) if Errno::from_io_error(&e) == Some(Errno::BUSY) => {
                thread::sleep(LAST_FRAME_ASK);
            }
            // A driver may refuse a CRTC without its primary plane: the modeset tells whether
            // the CRTC goes off.
            _ => return Ok(()),
        }
    }
    Err(Errno::BUSY.into())
}

impl KmsDevice {
    /// Revokes every lease, for an activation: the session ended them all for their clients as
    /// it was paused. One that cannot be is left for [`end_lease`](LeaseKms::end_lease).
    pub(super) fn revoke_leases(&mut self) {
        let fd = self.drm.device_fd();
        self.leases.revoke_all(|lessee| {
            revoke(fd, lessee).inspect_err(
                |e| tracing::debug!(lessee = lessee.0, %e, "a DRM lease is not revoked yet"),
            )
        });
    }

    /// The planes of `crtc` a lease hands over, kept from kokeWM's surfaces while the claims
    /// live.
    fn claim_planes(
        &self,
        LeaseHead { connector, crtc }: LeaseHead,
    ) -> Result<(LeasedHead, Vec<PlaneClaim>), LeaseError> {
        let handle: crtc::Handle =
            control::from_u32(crtc).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let primary = primary_plane(&self.drm, handle)?
            .and_then(|plane| self.drm.claim_plane(plane, handle))
            .ok_or(LeaseError::NoPrimaryPlane(crtc))?;
        let cursor = self
            .drm
            .planes(&handle)
            .map_err(io::Error::other)?
            .cursor
            .first()
            .and_then(|plane| self.drm.claim_plane(plane.handle, handle));
        let head = LeasedHead {
            connector,
            crtc,
            primary: primary.plane().into(),
            cursor: cursor.as_ref().map(|claim| claim.plane().into()),
        };
        Ok((head, [primary].into_iter().chain(cursor).collect()))
    }
}

impl LeaseKms for KmsDevice {
    fn open_viewer(&self) -> io::Result<OwnedFd> {
        use std::os::unix::fs::OpenOptionsExt as _;

        let viewer = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(rustix::fs::OFlags::CLOEXEC.bits().cast_signed())
            .open(&self.path)?;
        // Refused for an fd that is not the master, as this one should be: only one that
        // became the master of a device without any has something to release.
        let _ = drm_ffi::auth::release_master(viewer.as_fd());
        Ok(viewer.into())
    }

    fn lease(&mut self, heads: &[LeaseHead]) -> Result<Leased, LeaseError> {
        if !self.drm.is_atomic() {
            return Err(LeaseError::NotAtomic);
        }
        let mut leased = Vec::new();
        let mut held = Vec::new();
        for &head in heads {
            let (head, claims) = self.claim_planes(head)?;
            leased.push(head);
            held.extend(claims);
        }
        let fd = self.device_fd();
        modeset(fd, cleared(&leased, &read_snapshot(fd)?))?;
        let objects: Vec<RawResourceHandle> = leased
            .iter()
            .flat_map(LeasedHead::objects)
            .filter_map(control::from_u32)
            .collect();
        let (lessee, fd) = self
            .device_fd()
            .create_lease(&objects, rustix::fs::OFlags::CLOEXEC.bits())?;
        let number = self
            .leases
            .lend(LesseeId(lessee.get()), leased.clone(), held);
        Ok(Leased {
            number,
            fd,
            heads: leased,
        })
    }

    fn living_leases(&self) -> Result<BTreeSet<LeaseNumber>, LeaseError> {
        let lessees = self.device_fd().list_lessees()?;
        let lessees = lessees.into_iter().map(|id| LesseeId(id.get())).collect();
        Ok(self.leases.living(&lessees))
    }

    fn end_lease(&mut self, lease: LeaseNumber) -> Result<(), LeaseError> {
        let fd = self.drm.device_fd();
        let Some(heads) = self.leases.revoke(lease, |lessee| revoke(fd, lessee))? else {
            return Ok(());
        };
        let now = read_snapshot(fd)?;
        take_off(fd, planes_off(heads, &now))?;
        modeset(fd, cleared_after_lease(heads, &now))?;
        self.leases.take_back(lease);
        Ok(())
    }

    fn leased_crtcs(&self) -> BTreeSet<u32> {
        self.leases.crtcs()
    }
}
