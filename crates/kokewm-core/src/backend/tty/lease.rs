// SPDX-License-Identifier: GPL-3.0-or-later
//! Leasing connectors of the KMS device to a client (the kernel's DRM leases; ADR-044): the
//! client gets an fd that is the DRM master of the leased objects alone, and drives them
//! itself until the lease ends.
//!
//! The kernel does not keep the lessor off what it leased: the device keeps the table of it
//! ([`LeasedOut`]), leaves those objects out of what it says it shows
//! (`DeviceTestKms::snapshot`), so that no configuration's TEST writes them, and names the
//! CRTCs no head may take ([`LeaseKms::leased_crtcs`]). What was leased stays in the table
//! until the lease is revoked and the CRTC is off again ([`LeaseKms::end_lease`]): a CRTC
//! goes on showing what the lessee showed until someone turns it off. An activation revokes
//! every lease before anything else (`KmsSession::activate`), as the lessees could go on
//! then too; each is still to be ended.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::fd::OwnedFd;

use super::atomic_plan::DeviceSnapshot;

/// A lease by the device's own count, which gives no number twice.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LeaseNumber(pub(crate) u32);

/// The kernel's id of a lease (its lessee). The kernel gives the id of a lease that is gone
/// to a later one: outside the device a lease is known by its [`LeaseNumber`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LesseeId(pub(crate) u32);

/// A connector to lease, and the CRTC the lessee is to drive it with.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeaseHead {
    pub(crate) connector: u32,
    pub(crate) crtc: u32,
}

/// A leased connector with all that was leased to drive it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeasedHead {
    pub(crate) connector: u32,
    pub(crate) crtc: u32,
    pub(crate) primary: u32,
    /// The CRTC's cursor plane, if it has one that is free.
    pub(crate) cursor: Option<u32>,
}

impl LeasedHead {
    /// The ids of the KMS objects leased.
    pub(crate) fn objects(&self) -> impl Iterator<Item = u32> + use<> {
        [self.connector, self.crtc, self.primary]
            .into_iter()
            .chain(self.cursor)
    }
}

/// A lease the kernel made.
#[derive(Debug)]
pub(crate) struct Leased {
    pub(crate) number: LeaseNumber,
    /// The lessee's fd. The lease ends when its last copy is closed.
    pub(crate) fd: OwnedFd,
    pub(crate) heads: Vec<LeasedHead>,
}

/// A lease could not be made or ended.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LeaseError {
    /// A lessee needs universal planes, which kokeWM asks for with atomic modesetting only.
    #[error("the KMS device is not atomic")]
    NotAtomic,
    #[error("CRTC {0} has no free primary plane")]
    NoPrimaryPlane(u32),
    /// The seat paused the session, or another process took the device.
    #[error("this process is not the DRM master")]
    NotMaster,
    #[error("KMS refused it: {0}")]
    Kms(#[source] io::Error),
}

impl From<io::Error> for LeaseError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::PermissionDenied => Self::NotMaster,
            _ => Self::Kms(e),
        }
    }
}

/// A KMS device that leases parts of itself.
pub(crate) trait LeaseKms {
    /// Another fd of the device, which is not the DRM master and is not authenticated: for
    /// a client to look at the connectors with. Only while the session is the DRM master:
    /// the first to open a device without one becomes it.
    fn open_viewer(&self) -> io::Result<OwnedFd>;

    /// Leases each of `heads` with its CRTC's primary plane, and the cursor plane if it is
    /// free, in one lease, all of it off and without the colors shown on it before
    /// (`atomic_plan::cleared`). Nothing is leased on an error.
    fn lease(&mut self, heads: &[LeaseHead]) -> Result<Leased, LeaseError>;

    /// The leases that live: neither revoked nor closed by their lessees.
    fn living_leases(&self) -> Result<BTreeSet<LeaseNumber>, LeaseError>;

    /// Revokes `lease` unless it is gone already, turns its CRTCs off, clears what its lessee
    /// set and takes the objects back. On an error they stay leased out: it is to be asked
    /// again; so it is while a frame of the lessee's is still to be shown, which is not waited
    /// for. A lease the device does not know is ended.
    fn end_lease(&mut self, lease: LeaseNumber) -> Result<(), LeaseError>;

    /// The CRTCs leased out.
    fn leased_crtcs(&self) -> BTreeSet<u32>;
}

/// What a device leased out, each lease with what the device holds for it (`H`).
#[derive(Debug)]
pub(crate) struct LeasedOut<H> {
    lent: BTreeMap<LeaseNumber, Lent<H>>,
    /// The number of the lease made last.
    made: u32,
}

/// One lease of [`LeasedOut`].
#[derive(Debug)]
struct Lent<H> {
    heads: Vec<LeasedHead>,
    /// Who can use them; `None` once the lease was revoked or is known to be gone.
    lessee: Option<LesseeId>,
    _held: H,
}

impl<H> Default for LeasedOut<H> {
    fn default() -> Self {
        Self {
            lent: BTreeMap::new(),
            made: 0,
        }
    }
}

impl<H> LeasedOut<H> {
    /// The kernel leased `heads` to `lessee`; `held` is let go once they are taken back.
    pub(crate) fn lend(
        &mut self,
        lessee: LesseeId,
        heads: Vec<LeasedHead>,
        held: H,
    ) -> LeaseNumber {
        // An earlier lease of this id is gone, or the kernel would not have given it again.
        for lent in self.lent.values_mut() {
            lent.lessee = lent.lessee.filter(|&earlier| earlier != lessee);
        }
        self.made += 1;
        let number = LeaseNumber(self.made);
        let lent = Lent {
            heads,
            lessee: Some(lessee),
            _held: held,
        };
        self.lent.insert(number, lent);
        number
    }

    /// The leases whose lessees are among `lessees`, those the kernel has.
    pub(crate) fn living(&self, lessees: &BTreeSet<LesseeId>) -> BTreeSet<LeaseNumber> {
        self.lent
            .iter()
            .filter(|(_, lent)| lent.lessee.is_some_and(|lessee| lessees.contains(&lessee)))
            .map(|(&number, _)| number)
            .collect()
    }

    /// Has `revoke` revoke `lease`, unless it is gone: the heads it had, which are to be
    /// cleared and [taken back](Self::take_back). None for one taken back already.
    pub(crate) fn revoke<E>(
        &mut self,
        lease: LeaseNumber,
        revoke: impl FnOnce(LesseeId) -> Result<(), E>,
    ) -> Result<Option<&[LeasedHead]>, E> {
        let Some(lent) = self.lent.get_mut(&lease) else {
            return Ok(None);
        };
        if let Some(lessee) = lent.lessee {
            revoke(lessee)?;
            lent.lessee = None;
        }
        Ok(Some(&lent.heads))
    }

    /// Has `revoke` revoke every lease that is not gone; one it fails for stays as it is.
    pub(crate) fn revoke_all<E>(&mut self, mut revoke: impl FnMut(LesseeId) -> Result<(), E>) {
        for lent in self.lent.values_mut() {
            lent.lessee = lent.lessee.filter(|&lessee| revoke(lessee).is_err());
        }
    }

    /// What was leased by `lease` is the device's again.
    pub(crate) fn take_back(&mut self, lease: LeaseNumber) {
        self.lent.remove(&lease);
    }

    pub(crate) fn heads(&self) -> impl Iterator<Item = &LeasedHead> {
        self.lent.values().flat_map(|lent| &lent.heads)
    }

    pub(crate) fn crtcs(&self) -> BTreeSet<u32> {
        self.heads().map(|head| head.crtc).collect()
    }

    /// `snapshot` without the objects leased out.
    pub(crate) fn left_of(&self, mut snapshot: DeviceSnapshot) -> DeviceSnapshot {
        for object in self.heads().flat_map(LeasedHead::objects) {
            snapshot.connectors.remove(&object);
            snapshot.crtcs.remove(&object);
            snapshot.planes.remove(&object);
        }
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: LesseeId = LesseeId(1);
    const B: LesseeId = LesseeId(2);

    fn head(connector: u32) -> LeasedHead {
        LeasedHead {
            connector,
            crtc: connector + 100,
            primary: connector + 200,
            cursor: None,
        }
    }

    fn no_revocation(lessee: LesseeId) -> Result<(), ()> {
        panic!("{lessee:?} is revoked")
    }

    #[test]
    fn a_lease_is_revoked_once_and_stays_out_until_it_is_taken_back() {
        let mut out = LeasedOut::default();
        let lease = out.lend(A, vec![head(1)], ());
        assert_eq!(out.revoke(lease, |_| Err(())), Err(()));
        assert_eq!(out.living(&[A].into()), [lease].into());

        assert_eq!(
            out.revoke(lease, |lessee| {
                assert_eq!(lessee, A);
                Ok::<(), ()>(())
            }),
            Ok(Some(&[head(1)][..]))
        );
        assert!(out.living(&[A].into()).is_empty());
        assert_eq!(out.revoke(lease, no_revocation), Ok(Some(&[head(1)][..])));
        assert_eq!(out.crtcs(), [101].into());
        out.take_back(lease);
        assert_eq!(out.revoke(lease, no_revocation), Ok(None));
        assert!(out.crtcs().is_empty());
    }

    #[test]
    fn an_id_given_again_is_the_later_leases() {
        let mut out = LeasedOut::default();
        let closed = out.lend(A, vec![head(1)], ());
        let later = out.lend(A, vec![head(2)], ());
        assert_ne!(closed, later);
        assert_eq!(out.living(&[A].into()), [later].into());
        assert_eq!(out.revoke(closed, no_revocation), Ok(Some(&[head(1)][..])));
        out.take_back(closed);
        assert_eq!(out.crtcs(), [102].into());
    }

    #[test]
    fn revoking_all_keeps_the_leases_it_fails_for() {
        let mut out = LeasedOut::default();
        let a = out.lend(A, vec![head(1)], ());
        let b = out.lend(B, vec![head(2)], ());
        out.revoke_all(|lessee| if lessee == A { Ok(()) } else { Err(()) });
        assert_eq!(out.living(&[A, B].into()), [b].into());
        assert_eq!(out.revoke(a, no_revocation), Ok(Some(&[head(1)][..])));
    }
}
