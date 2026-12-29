// SPDX-License-Identifier: GPL-3.0-or-later
//! One ordered record of the calls made to the TTY fakes (`FakeScanout`, `FakeKms`,
//! `FakeVt`), so that a test can check their order across the fakes, and the state of the
//! fake KMS device that `FakeKms` and `FakeScanout` share.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use smithay::reexports::rustix::io::Errno;

use crate::backend::tty::color::{ConnectorColorState, RampCommit};
use crate::output::drm::ScanoutDepth;
use crate::output::vrr::{ModesetVrr, VrrTry};

/// A call made to a TTY fake. The fakes record a call as it is made, also when it then
/// fails; [`Flip`](Self::Flip) only for a flip that happened.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TtyEntry {
    /// `KmsSession::pause`.
    KmsPause,
    /// `KmsSession::activate`.
    KmsActivate,
    /// `KmsSession::reset`.
    KmsReset,
    /// `ConnectorColor::apply` of this state (also through `restore_default`).
    ColorApply(ConnectorColorState),
    /// `ConnectorRamps::write_ramp` of `connector`.
    Ramp { connector: u32, commit: RampCommit },
    /// `ConnectorRamps::withdraw_ramp` of `connector`, which had a ramp on its CRTC.
    RampWithdrawn { connector: u32 },
    /// `ScanoutChain::resume`.
    ChainResume,
    /// `ScanoutChain::turn_off` (DPMS).
    TurnOff,
    /// `ScanoutChain::abandon_flip` (the flip pending across a suspend).
    AbandonFlip,
    /// `ScanoutChain::set_format`.
    SetFormat(ScanoutDepth),
    /// `ScanoutChain::draw`; `full` if the whole output was drawn.
    Draw { full: bool },
    /// `ScanoutChain::queue`; `modeset` if the commit is a modeset (`Queued::modeset`).
    Queue { modeset: bool },
    /// `ScanoutChain::flipped` found the queued flip done.
    Flip,
    /// `ScanoutChain::try_vrr` of `on`; its outcome, none for an error.
    TryVrr { on: bool, outcome: Option<VrrTry> },
    /// `ScanoutChain::vrr_in_modeset` of `on` while the next commit is a modeset (a call on
    /// a lit CRTC, which sets nothing, is not recorded); its outcome, none for an error.
    ModesetVrr {
        on: bool,
        outcome: Option<ModesetVrr>,
    },
    /// `VtSwitch::switch_vt` to this VT.
    SwitchVt(u32),
    /// `HeadKms::create_chain` of `connector` on `crtc`, with implicit modifiers or not.
    CreateChain {
        connector: u32,
        crtc: u32,
        implicit: bool,
    },
    /// A chain of `HeadKms::create_chain` was dropped while the device is active: its CRTC
    /// is turned off.
    CrtcOff(u32),
    /// `FakeKms::test_configuration`: a TEST_ONLY commit of a whole configuration; the
    /// errno KMS refused it with, none if it passed.
    TestConfiguration { refused: Option<Errno> },
    /// `LeaseKms::lease` leased `connector` with `crtc` (one entry per connector).
    Lease { connector: u32, crtc: u32 },
    /// An activation revoked the kernel's lease of `lessee`.
    RevokeLease { lessee: u32 },
    /// `LeaseKms::end_lease` of the device's lease `number`.
    EndLease { number: u32, refused: bool },
}

/// More entries than any test makes (a full session makes a few hundred): a loop that no
/// longer ends then fails instead of filling the memory.
const MAX_ENTRIES: usize = 100_000;

/// The shared record: every clone appends to and reads the same entries.
#[derive(Clone, Debug, Default)]
pub(crate) struct TtyJournal(Rc<RefCell<Vec<TtyEntry>>>);

impl TtyJournal {
    /// An empty journal.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Appends `entry`.
    ///
    /// # Panics
    /// When the journal already holds [`MAX_ENTRIES`] entries: the test runs away.
    pub(crate) fn record(&self, entry: TtyEntry) {
        let mut entries = self.0.borrow_mut();
        assert!(
            entries.len() < MAX_ENTRIES,
            "runaway: the TTY fakes were called {MAX_ENTRIES} times without the test ending"
        );
        entries.push(entry);
    }

    /// The entries so far, oldest first.
    pub(crate) fn entries(&self) -> Vec<TtyEntry> {
        self.0.borrow().clone()
    }

    /// The entries so far, oldest first; the journal is then empty.
    pub(crate) fn take(&self) -> Vec<TtyEntry> {
        self.0.take()
    }
}

/// The state of the fake KMS device that the KMS fake and the scanout fakes share, as
/// Smithay's device and its surfaces share it: whether the device is active (the KMS fake
/// sets it on pause and activation), and which CRTCs the kernel has lit as the scanout
/// fakes' last commits left them. Opening the device, an activation after a pause and a
/// reset turn the outputs off (`DrmDevice::new(fd, true)`; `DrmDevice::activate(true)`,
/// which resets only a device that was inactive, `device/mod.rs:437`; and
/// `DrmDevice::reset_state`); a surface dropped while the device is active turns its CRTC
/// off. While its CRTC is off, a scanout fake's next commit is a modeset. Each CRTC's
/// VRR_ENABLED is recorded as the commits that wrote it changed it (none: never written,
/// off); turning outputs off leaves it, as KMS keeps the property's value.
#[derive(Clone, Debug)]
pub(crate) struct DeviceState {
    active: Rc<Cell<bool>>,
    lit: Rc<RefCell<BTreeSet<u32>>>,
    vrr: Rc<RefCell<BTreeMap<u32, Vec<bool>>>>,
}

impl DeviceState {
    /// An active device whose outputs are off, as opening it leaves them.
    pub(crate) fn new() -> Self {
        Self {
            active: Rc::new(Cell::new(true)),
            lit: Rc::new(RefCell::new(BTreeSet::new())),
            vrr: Rc::new(RefCell::new(BTreeMap::new())),
        }
    }

    /// Whether the device is active.
    pub(crate) fn is_active(&self) -> bool {
        self.active.get()
    }

    /// Makes the device active or inactive for every clone.
    pub(crate) fn set_active(&self, active: bool) {
        self.active.set(active);
    }

    /// Whether the kernel has `crtc` lit, as a commit of a scanout fake left it.
    pub(crate) fn crtc_lit(&self, crtc: u32) -> bool {
        self.lit.borrow().contains(&crtc)
    }

    /// A commit of a scanout fake lit `crtc`.
    pub(crate) fn light_crtc(&self, crtc: u32) {
        self.lit.borrow_mut().insert(crtc);
    }

    /// `crtc` is turned off, as dropping its surface turns it off.
    pub(crate) fn turn_crtc_off(&self, crtc: u32) {
        self.lit.borrow_mut().remove(&crtc);
    }

    /// Every output is turned off, as an activation after a pause or a reset turns them off.
    pub(crate) fn turn_outputs_off(&self) {
        self.lit.borrow_mut().clear();
    }

    /// A commit that succeeded wrote `on` to `crtc`'s VRR_ENABLED (a scanout fake's flip, as
    /// Smithay's `page_flip` writes it on every commit): recorded where it changes the value.
    pub(crate) fn write_vrr(&self, crtc: u32, on: bool) {
        let mut vrr = self.vrr.borrow_mut();
        let changes = vrr.entry(crtc).or_default();
        if changes.last() != Some(&on) {
            assert!(
                changes.len() < MAX_ENTRIES,
                "runaway: {MAX_ENTRIES} VRR changes without the test ending"
            );
            changes.push(on);
        }
    }

    /// `crtc`'s VRR_ENABLED now; `None` if no commit wrote it.
    pub(crate) fn vrr_enabled(&self, crtc: u32) -> Option<bool> {
        self.vrr
            .borrow()
            .get(&crtc)
            .and_then(|changes| changes.last().copied())
    }

    /// The values `crtc`'s VRR_ENABLED took, oldest first: one entry per change.
    pub(crate) fn vrr_changes(&self, crtc: u32) -> Vec<bool> {
        self.vrr.borrow().get(&crtc).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceState, MAX_ENTRIES, TtyEntry, TtyJournal};

    /// The KMS fake and the scanout fake see one device state, as Smithay's device and its
    /// surfaces share one flag.
    #[test]
    fn clones_share_whether_the_device_is_active() {
        let device = DeviceState::new();
        let surface = device.clone();
        assert!(surface.is_active(), "a new device is active");

        device.set_active(false);
        assert!(!surface.is_active(), "a pause reaches every clone");
        surface.set_active(true);
        assert!(device.is_active());
    }

    /// A scanout fake's commit lights the CRTC that opening the device left off, and the
    /// KMS fake's activation after a pause turns them all off again, for every clone; each
    /// CRTC is lit on its own, and a dropped surface turns its own off.
    #[test]
    fn clones_share_which_crtcs_are_lit() {
        let device = DeviceState::new();
        let surface = device.clone();
        assert!(
            !surface.crtc_lit(151),
            "opening the device turns the outputs off"
        );

        surface.light_crtc(151);
        surface.light_crtc(269);
        assert!(device.crtc_lit(151), "a commit reaches every clone");
        assert!(!device.crtc_lit(387), "each CRTC on its own");
        device.turn_crtc_off(269);
        assert!(!surface.crtc_lit(269));
        assert!(surface.crtc_lit(151));
        device.turn_outputs_off();
        assert!(!surface.crtc_lit(151), "an activation reaches every clone");
    }

    /// Each CRTC's VRR_ENABLED as the commits changed it, for every clone: a write of the
    /// value it has is no change, and turning the outputs off keeps it.
    #[test]
    fn clones_share_each_crtcs_vrr_changes() {
        let device = DeviceState::new();
        let surface = device.clone();
        assert_eq!(device.vrr_enabled(151), None, "never written");

        surface.write_vrr(151, false);
        surface.write_vrr(151, true);
        surface.write_vrr(151, true);
        surface.write_vrr(269, true);
        surface.write_vrr(151, false);
        device.turn_outputs_off();

        assert_eq!(device.vrr_changes(151), [false, true, false]);
        assert_eq!(device.vrr_changes(269), [true]);
        assert_eq!(device.vrr_enabled(151), Some(false));
        assert_eq!(device.vrr_enabled(269), Some(true));
        assert!(device.vrr_changes(387).is_empty());
    }

    /// A test whose loop no longer ends fails at once instead of filling the memory.
    #[test]
    #[should_panic(expected = "runaway")]
    fn a_runaway_test_fails_instead_of_growing_without_bound() {
        let journal = TtyJournal::new();
        for _ in 0..=MAX_ENTRIES {
            journal.record(TtyEntry::Flip);
        }
    }

    #[test]
    fn clones_share_one_ordered_record_and_take_empties_it() {
        let journal = TtyJournal::new();
        let kms = journal.clone();
        let chain = journal.clone();

        let expected = [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::KmsReset,
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip,
        ];
        let (by_kms, by_chain) = expected.split_at(3);
        by_kms.iter().for_each(|&e| kms.record(e));
        by_chain.iter().for_each(|&e| chain.record(e));

        assert_eq!(journal.entries(), expected);
        assert_eq!(journal.entries(), expected, "reading keeps the entries");
        assert_eq!(journal.take(), expected);
        assert!(chain.entries().is_empty(), "take empties every clone");
        kms.record(TtyEntry::SwitchVt(2));
        assert_eq!(journal.entries(), [TtyEntry::SwitchVt(2)]);
    }
}
