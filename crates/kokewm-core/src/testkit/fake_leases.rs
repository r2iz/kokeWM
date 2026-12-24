// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's DRM leases on a [`FakeKms`]: a lease lives until it is revoked or the last
//! copy of its lessee's fd is closed, needs the DRM master to be made, listed and revoked,
//! and has the lowest id no living lease has. What a lessee lights
//! ([`FakeKms::lessee_lights`]) stays lit after its lease ended until a commit turns it off,
//! as on a real device, and so do the colors it set.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use smithay::reexports::rustix::io::Errno;

use super::fake_color_kms::dp2;
use super::fake_tty::{CRTCS, CURSOR_PLANES, FakeKms, PRIMARY_PLANES};
use super::tty_journal::TtyEntry;
use crate::backend::tty::atomic_plan::{AtomicPlan, DeviceSnapshot, cleared, cleared_after_lease};
use crate::backend::tty::color::writer::{ColorKms as _, CommitMode};
use crate::backend::tty::lease::{
    LeaseError, LeaseHead, LeaseKms, LeaseNumber, Leased, LeasedHead, LeasedOut, LesseeId,
};

/// The leases of a fake device: the kernel's, and the table the device keeps.
#[derive(Debug, Default)]
pub(crate) struct FakeLeases {
    /// The kernel's leases that are not revoked, each with the other end of its fd.
    kernel: BTreeMap<LesseeId, UnixStream>,
    pub(super) out: LeasedOut<()>,
    /// The heads lessees lit, by CRTC.
    lit: BTreeMap<u32, LeasedHead>,
    /// The errno the next lease is refused with.
    refuse_next: Option<Errno>,
    /// The errno the next end of a lease is refused with.
    refuse_next_end: Option<Errno>,
    /// Opening the device for a client and listing its leases fail.
    refuse_looks: bool,
}

impl FakeLeases {
    /// Every output of the device was turned off.
    pub(super) fn outputs_off(&mut self) {
        self.lit.clear();
    }

    /// `snapshot` with what the lessees lit on.
    pub(super) fn shown_on(&self, mut snapshot: DeviceSnapshot) -> DeviceSnapshot {
        const LESSEES_FB: u64 = 40_000;
        for head in self.lit.values() {
            let crtc = u64::from(head.crtc);
            let mut set = |object: u32, name: &str, value: u64| {
                let properties = if let Some(c) = snapshot.connectors.get_mut(&object) {
                    &mut c.properties
                } else if let Some(p) = snapshot.planes.get_mut(&object) {
                    &mut p.properties
                } else {
                    snapshot.crtcs.get_mut(&object).expect("an object leased")
                };
                let id = properties.get(name).expect("a property").id;
                assert!(properties.set(id, value));
            };
            set(head.connector, "CRTC_ID", crtc);
            set(head.crtc, "ACTIVE", 1);
            set(head.crtc, "MODE_ID", LESSEES_FB);
            set(head.primary, "CRTC_ID", crtc);
            set(head.primary, "FB_ID", LESSEES_FB);
        }
        snapshot
    }

    /// The lessees that still hold their fds.
    fn living(&self) -> BTreeSet<LesseeId> {
        let is_open = |ours: &UnixStream| {
            ours.set_nonblocking(true).expect("a socket");
            let mut byte = [0];
            // End of file: the other end is closed.
            !matches!(io::Read::read(&mut &*ours, &mut byte), Ok(0))
        };
        self.kernel
            .iter()
            .filter(|(_, ours)| is_open(ours))
            .map(|(&lessee, _)| lessee)
            .collect()
    }
}

impl FakeKms {
    /// The next lease is refused with `errno`.
    pub(crate) fn refuse_next_lease(&mut self, errno: Errno) {
        self.leases.refuse_next = Some(errno);
    }

    /// The next end of a lease is refused with `errno`.
    pub(crate) fn refuse_next_end_of_lease(&mut self, errno: Errno) {
        self.leases.refuse_next_end = Some(errno);
    }

    /// Opening the device for a client and listing its leases fail from now on, or no longer.
    pub(crate) fn refuse_looks(&mut self, refuse: bool) {
        self.leases.refuse_looks = refuse;
    }

    /// The lessees light what they leased, in HDR.
    pub(crate) fn lessee_lights(&mut self) {
        const LESSEES_METADATA: u64 = 40_001;
        let color = self.color_kms();
        let mut color = color.borrow_mut();
        for &head in self.leases.out.heads() {
            self.leases.lit.insert(head.crtc, head);
            color.set_value(head.connector, dp2::COLORSPACE, dp2::BT2020_RGB);
            color.set_value(head.connector, dp2::HDR_OUTPUT_METADATA, LESSEES_METADATA);
        }
    }

    /// The device made this process the DRM master again, as it is activated.
    pub(super) fn revoke_leases(&mut self) {
        let mut revoked = Vec::new();
        self.leases.out.revoke_all(|lessee| {
            revoked.push(lessee);
            Ok::<(), LeaseError>(())
        });
        for lessee in revoked {
            self.leases.kernel.remove(&lessee);
            self.record(TtyEntry::RevokeLease { lessee: lessee.0 });
        }
    }

    /// What `end_lease` does: a refusal told ([`refuse_next_end_of_lease`]) comes at the commit
    /// that clears what the lessee left, once the lease is revoked.
    ///
    /// [`refuse_next_end_of_lease`]: Self::refuse_next_end_of_lease
    fn revoke_and_clear(&mut self, lease: LeaseNumber) -> Result<(), LeaseError> {
        self.lease_master()?;
        let FakeLeases { kernel, out, .. } = &mut self.leases;
        let revoked = out.revoke(lease, |lessee| {
            kernel.remove(&lessee);
            Ok::<(), LeaseError>(())
        })?;
        let Some(heads) = revoked.map(<[LeasedHead]>::to_vec) else {
            return Ok(());
        };
        if let Some(errno) = self.leases.refuse_next_end.take() {
            return Err(io::Error::from(errno).into());
        }
        self.clear(&heads, cleared_after_lease)?;
        self.leases.out.take_back(lease);
        Ok(())
    }

    /// Commits what `plan` clears of `heads`: nothing of anyone else is written.
    fn clear(
        &mut self,
        heads: &[LeasedHead],
        plan: fn(&[LeasedHead], &DeviceSnapshot) -> Option<AtomicPlan>,
    ) -> io::Result<()> {
        let Some(plan) = plan(heads, &self.snapshot()) else {
            return Ok(());
        };
        let theirs: Vec<u32> = heads.iter().flat_map(LeasedHead::objects).collect();
        assert!(plan.writes().iter().all(|w| theirs.contains(&w.object)));
        self.color_kms()
            .borrow_mut()
            .commit(plan.writes(), CommitMode::Blocking)?;
        for head in heads {
            self.leases.lit.remove(&head.crtc);
        }
        Ok(())
    }

    /// The CRTCs lessees lit that no one turned off.
    pub(crate) fn lit_by_lessees(&self) -> Vec<u32> {
        self.leases.lit.keys().copied().collect()
    }

    fn lease_master(&self) -> Result<(), LeaseError> {
        self.is_master().then_some(()).ok_or(LeaseError::NotMaster)
    }
}

impl LeaseKms for FakeKms {
    /// One end of a socket pair: a file of its own at each call.
    fn open_viewer(&self) -> io::Result<OwnedFd> {
        assert!(
            self.is_master(),
            "the first to open a device without a DRM master becomes it"
        );
        if self.leases.refuse_looks {
            return Err(Errno::MFILE.into());
        }
        UnixStream::pair().map(|(viewer, _)| viewer.into())
    }

    fn lease(&mut self, heads: &[LeaseHead]) -> Result<Leased, LeaseError> {
        self.lease_master()?;
        if let Some(errno) = self.leases.refuse_next.take() {
            return Err(io::Error::from(errno).into());
        }
        let leased: Vec<LeasedHead> = heads
            .iter()
            .map(|&LeaseHead { connector, crtc }| {
                let index = CRTCS.iter().position(|&c| c == crtc).expect("a CRTC");
                if self.driven().contains_key(&crtc) {
                    return Err(LeaseError::NoPrimaryPlane(crtc));
                }
                Ok(LeasedHead {
                    connector,
                    crtc,
                    primary: PRIMARY_PLANES[index],
                    cursor: Some(CURSOR_PLANES[index]),
                })
            })
            .collect::<Result<_, _>>()?;
        let out: BTreeSet<u32> = (self.leases.out.heads())
            .flat_map(LeasedHead::objects)
            .collect();
        if leased
            .iter()
            .flat_map(LeasedHead::objects)
            .any(|o| out.contains(&o))
        {
            return Err(io::Error::from(Errno::BUSY).into());
        }
        self.clear(&leased, cleared)?;
        let (ours, theirs) = UnixStream::pair()?;
        let living = self.leases.living();
        let lessee = (1..)
            .map(LesseeId)
            .find(|id| !living.contains(id))
            .expect("a few leases");
        self.leases.kernel.insert(lessee, ours);
        let number = self.leases.out.lend(lessee, leased.clone(), ());
        for head in &leased {
            self.record(TtyEntry::Lease {
                connector: head.connector,
                crtc: head.crtc,
            });
        }
        Ok(Leased {
            number,
            fd: theirs.into(),
            heads: leased,
        })
    }

    fn living_leases(&self) -> Result<BTreeSet<LeaseNumber>, LeaseError> {
        self.lease_master()?;
        if self.leases.refuse_looks {
            return Err(io::Error::from(Errno::NOMEM).into());
        }
        Ok(self.leases.out.living(&self.leases.living()))
    }

    fn end_lease(&mut self, lease: LeaseNumber) -> Result<(), LeaseError> {
        let ended = self.revoke_and_clear(lease);
        self.record(TtyEntry::EndLease {
            number: lease.0,
            refused: ended.is_err(),
        });
        ended
    }

    fn leased_crtcs(&self) -> BTreeSet<u32> {
        self.leases.out.crtcs()
    }
}
