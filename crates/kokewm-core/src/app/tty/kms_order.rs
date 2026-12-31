// SPDX-License-Identifier: GPL-3.0-or-later
//! One KMS device's operations in one order (m5a-plan 3 の 28 and 4.11, ADR-028 決定 18,
//! m5a-tables 5.3 (1)): the flips, the VRR tries, the color switches, DPMS off and the
//! configuration's TEST and apply of one device are admitted here, so that none touches a
//! CRTC whose flip is pending, and the configuration's TEST and apply see no flip and no
//! other operation between them.
//!
//! [`KmsOrder::request`] admits an operation ([`Admission::Run`]: the caller runs it now),
//! keeps it ([`Admission::Deferred`]: [`KmsOrder::next_ready`] hands it back once it may
//! run), or turns it away. The caller tells the order what changes the device: a flip
//! queued and done (or abandoned) on a CRTC, the session's pause and activation, a hotplug,
//! a color switch done, and the end of a configuration's turn.
//!
//! | operation | its CRTC's flip pending | device inactive | prepared in an older generation |
//! |---|---|---|---|
//! | [`KmsOp::Present`] | [`Admission::FlipPending`] (the frame clock waits for the flip) | [`Admission::Inactive`] | — |
//! | [`KmsOp::TryVrr`] | deferred to after the flip (Busy, m5a-tables V-E2) | deferred to after the activation | [`Admission::Stale`] |
//! | [`KmsOp::SwitchColor`] | deferred to after the flip ([`OrderedColor`]; the presenter's `when_idle` too) | [`Admission::Inactive`] (the activation writes the color, ADR-008) | — |
//! | [`KmsOp::TurnOff`] | deferred to after the flip | [`Admission::Inactive`] | — |
//! | [`KmsOp::Configure`] | deferred until no CRTC has a flip pending | [`Admission::Inactive`] (X1's `Unavailable`) | [`Admission::Stale`] |
//!
//! A configuration's turn ([`KmsOp::Configure`]: the TEST, then the apply if the TEST
//! passed) holds the whole device: from its request until [`KmsOrder::configured`] ends it,
//! every other operation is deferred (presents too, so that the pending flips drain), and
//! handed back after it in the order asked. On one CRTC the operations run in the order
//! asked: a present waits behind those deferred before it.
//!
//! The configuration generation goes on with each hotplug, pause, activation, color switch
//! done and configuration applied; a VRR try or a configuration prepared in an older one is
//! [`Admission::Stale`] (or handed back as [`Ready::Stale`]) and is prepared again, also
//! between a configuration's TEST and its apply ([`KmsOrder::before_apply`]).
//!
//! An asker that cannot wait for the flips pending (the synchronous configuration of the
//! outputs, whose answer kokectl waits for) takes its turn at once
//! ([`KmsOrder::configure_now`]): its TEST and apply run while those flips are pending, which
//! the kernel orders (a blocking modeset waits for the pending commit of its CRTCs; a
//! TEST_ONLY commit waits for none), and the rest of the turn's rule holds.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the VRR tries, the presents, DPMS, the color switches' commits and the \
                  configuration's turn run through it (V2, X1, X2); a turn that waits for its \
                  flips (`request` of a `Configure`) comes with M6's asynchronous apply"
    )
)]

use std::collections::{BTreeSet, VecDeque};

use crate::backend::tty::color::{ColorApplyError, ConnectorColor, ConnectorColorState, ReadBack};

/// A configuration generation of one device (see the module documentation).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ConfigGeneration(u64);

/// An operation on a KMS device.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum KmsOp {
    /// Queue a frame on the CRTC.
    Present { crtc: u32 },
    /// Try VRR on or off on the CRTC (`ScanoutChain::try_vrr`), decided in `generation`.
    TryVrr {
        crtc: u32,
        on: bool,
        generation: ConfigGeneration,
    },
    /// Write the CRTC's head's connector color state (a blocking modeset).
    SwitchColor { crtc: u32 },
    /// Turn the CRTC off (DPMS).
    TurnOff { crtc: u32 },
    /// TEST a configuration prepared in `generation` on the whole device, then apply it if
    /// it passed: one turn, ended by [`KmsOrder::configured`].
    Configure { generation: ConfigGeneration },
}

impl KmsOp {
    /// The CRTC the operation touches; `None` for the whole device.
    fn crtc(&self) -> Option<u32> {
        match *self {
            Self::Present { crtc }
            | Self::TryVrr { crtc, .. }
            | Self::SwitchColor { crtc }
            | Self::TurnOff { crtc } => Some(crtc),
            Self::Configure { .. } => None,
        }
    }

    /// The generation the operation was prepared in, for those prepared ahead.
    fn generation(&self) -> Option<ConfigGeneration> {
        match *self {
            Self::TryVrr { generation, .. } | Self::Configure { generation } => Some(generation),
            _ => None,
        }
    }
}

/// What [`KmsOrder::request`] decided.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    /// Run it now.
    Run,
    /// Kept: [`KmsOrder::next_ready`] hands it back once it may run.
    Deferred,
    /// Not run: a flip is pending on the CRTC (a present only).
    FlipPending,
    /// Not run: the device is inactive.
    Inactive,
    /// Not run: prepared in an older configuration generation; prepare it again.
    Stale,
}

/// An operation [`KmsOrder::next_ready`] hands back.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ready {
    /// Run it now.
    Run(KmsOp),
    /// It was prepared in a generation that has gone: prepare it again and request it anew.
    Stale(KmsOp),
}

/// The order of one KMS device's operations (see the module documentation).
#[derive(Debug)]
pub(crate) struct KmsOrder {
    generation: ConfigGeneration,
    active: bool,
    /// The CRTCs with a flip pending.
    flips: BTreeSet<u32>,
    /// The operations deferred, in the order asked.
    waiting: VecDeque<KmsOp>,
    /// The configuration whose turn holds the device.
    turn: Option<ConfigGeneration>,
}

impl Default for KmsOrder {
    fn default() -> Self {
        Self::new()
    }
}

impl KmsOrder {
    /// The order of an active device with no flip pending, in its first generation.
    pub(crate) fn new() -> Self {
        Self {
            generation: ConfigGeneration(0),
            active: true,
            flips: BTreeSet::new(),
            waiting: VecDeque::new(),
            turn: None,
        }
    }

    /// The configuration generation now.
    pub(crate) fn generation(&self) -> ConfigGeneration {
        self.generation
    }

    /// Admits, defers or turns away `op` (see the module documentation).
    pub(crate) fn request(&mut self, op: KmsOp) -> Admission {
        if op.generation().is_some_and(|g| g != self.generation) {
            return Admission::Stale;
        }
        if !self.active {
            return match op {
                KmsOp::TryVrr { .. } => self.defer(op),
                _ => Admission::Inactive,
            };
        }
        if self.held() {
            return self.defer(op);
        }
        match op.crtc() {
            None if self.flips.is_empty() && self.waiting.is_empty() => {
                self.turn = op.generation();
                Admission::Run
            }
            None => self.defer(op),
            Some(crtc) if self.flips.contains(&crtc) => match op {
                KmsOp::Present { .. } => Admission::FlipPending,
                _ => self.defer(op),
            },
            Some(crtc) if self.waiting.iter().any(|w| w.crtc() == Some(crtc)) => self.defer(op),
            Some(_) => Admission::Run,
        }
    }

    /// Optional repeats yield to device-wide work and queued operations on their CRTC.
    pub(crate) fn repeat_allowed(&self, crtc: u32) -> bool {
        self.active
            && !self.held()
            && !self.flips.contains(&crtc)
            && !self.waiting.iter().any(|op| op.crtc() == Some(crtc))
    }

    /// A frame was queued on `crtc`: its flip is pending.
    pub(crate) fn flip_queued(&mut self, crtc: u32) {
        self.flips.insert(crtc);
    }

    /// `crtc`'s pending flip happened, or was given up.
    pub(crate) fn flip_done(&mut self, crtc: u32) {
        self.flips.remove(&crtc);
    }

    /// The seat paused the session: the device is inactive; the generation goes on.
    pub(crate) fn paused(&mut self) {
        self.active = false;
        self.next_generation();
    }

    /// The session was activated again: the device is active; the generation goes on.
    pub(crate) fn activated(&mut self) {
        self.active = true;
        self.next_generation();
    }

    /// A connector was plugged in or unplugged: the generation goes on.
    pub(crate) fn hotplugged(&mut self) {
        self.next_generation();
    }

    /// A color switch changed a head's color state: the generation goes on.
    pub(crate) fn color_changed(&mut self) {
        self.next_generation();
    }

    /// The configuration's turn ended: `applied` (the generation goes on) or not (its TEST
    /// was refused, or it was only tested).
    pub(crate) fn configured(&mut self, applied: bool) {
        self.turn = None;
        if applied {
            self.next_generation();
        }
    }

    /// Begins the turn of a configuration prepared in `generation` now, for an asker that
    /// cannot wait for it (the synchronous configuration of the outputs,
    /// `BackendControl::configure_outputs`): [`Admission::Run`] whatever flips are pending,
    /// unless the device is inactive or the generation went on. The turn's TEST and apply
    /// then run while those flips are pending (the kernel orders a blocking modeset after a
    /// CRTC's pending commit; a TEST_ONLY commit waits for none), and the operations
    /// deferred before stay deferred until [`configured`](Self::configured) ends the turn.
    pub(crate) fn configure_now(&mut self, generation: ConfigGeneration) -> Admission {
        match self.before_apply(generation) {
            Admission::Run => {
                self.turn = Some(generation);
                Admission::Run
            }
            refused => refused,
        }
    }

    /// Whether the apply of a configuration prepared in `generation` may begin now, in its
    /// turn after its TEST passed: [`Admission::Stale`] if the generation went on since (a
    /// hotplug, a pause or a color switch between the TEST and the apply; C4-1 of
    /// cp-m5a-1-review), [`Admission::Inactive`] while the device is, else
    /// [`Admission::Run`].
    pub(crate) fn before_apply(&self, generation: ConfigGeneration) -> Admission {
        if !self.active {
            Admission::Inactive
        } else if generation != self.generation {
            Admission::Stale
        } else {
            Admission::Run
        }
    }

    /// The next deferred operation that may run now, or that has gone stale; `None` while
    /// none may (and during a configuration's turn).
    pub(crate) fn next_ready(&mut self) -> Option<Ready> {
        if self.turn.is_some() {
            return None;
        }
        let mut blocked = BTreeSet::new();
        for (at, op) in self.waiting.iter().enumerate() {
            if op.generation().is_some_and(|g| g != self.generation) {
                let op = self.waiting.remove(at)?;
                return Some(Ready::Stale(op));
            }
            if !self.active {
                continue;
            }
            match op.crtc() {
                None => {
                    if at > 0 || !self.flips.is_empty() {
                        return None;
                    }
                    self.turn = op.generation();
                    let op = self.waiting.remove(at)?;
                    return Some(Ready::Run(op));
                }
                Some(crtc) => {
                    if !self.flips.contains(&crtc) && !blocked.contains(&crtc) {
                        let op = self.waiting.remove(at)?;
                        return Some(Ready::Run(op));
                    }
                    // What waits behind it on its CRTC waits too.
                    blocked.insert(crtc);
                }
            }
        }
        None
    }

    /// Whether a configuration holds the device: its turn, or its request waiting.
    fn held(&self) -> bool {
        self.turn.is_some() || self.waiting.iter().any(|op| op.crtc().is_none())
    }

    /// Keeps `op` to hand it back later. A CRTC's operation is kept once (a newer VRR try on
    /// a CRTC replaces the one waiting there, in its place); each configuration is its own
    /// turn, as each asker holds its own prepared configuration.
    fn defer(&mut self, op: KmsOp) -> Admission {
        let same = |waiting: &KmsOp| match (*waiting, op) {
            (_, KmsOp::Configure { .. }) => false,
            (KmsOp::TryVrr { crtc: a, .. }, KmsOp::TryVrr { crtc: b, .. }) => a == b,
            (waiting, op) => waiting == op,
        };
        match self.waiting.iter_mut().find(|waiting| same(waiting)) {
            Some(waiting) => *waiting = op,
            None => self.waiting.push_back(op),
        }
        Admission::Deferred
    }

    fn next_generation(&mut self) {
        self.generation = ConfigGeneration(self.generation.0 + 1);
    }
}

/// A head's connector color whose switch commits go in the device's order (m5a-plan 4.11):
/// each asks for [`KmsOp::SwitchColor`] on the head's CRTC ([`ConnectorColor::may_commit`]),
/// and waits while the order defers it; the order hands it back ([`KmsOrder::next_ready`])
/// once it may run, and the color driver makes it then.
pub(crate) struct OrderedColor<'a, C> {
    color: &'a mut C,
    order: &'a mut KmsOrder,
    crtc: u32,
}

impl<'a, C: ConnectorColor> OrderedColor<'a, C> {
    /// `color`, of the head on `crtc`, in `order`.
    pub(crate) fn new(color: &'a mut C, order: &'a mut KmsOrder, crtc: u32) -> Self {
        Self { color, order, crtc }
    }
}

impl<C: ConnectorColor> ConnectorColor for OrderedColor<'_, C> {
    fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError> {
        self.color.apply(state)
    }

    fn written(&self) -> &ConnectorColorState {
        self.color.written()
    }

    fn has_ramp(&self) -> bool {
        self.color.has_ramp()
    }

    /// Kept ([`Admission::Deferred`]) behind an operation waiting on the CRTC or a
    /// configuration's turn; otherwise made now (while the device is inactive the commit
    /// answers that itself).
    fn may_commit(&mut self) -> bool {
        self.order.request(KmsOp::SwitchColor { crtc: self.crtc }) != Admission::Deferred
    }
}

#[cfg(test)]
mod l2_tests;
#[cfg(test)]
mod tests;
