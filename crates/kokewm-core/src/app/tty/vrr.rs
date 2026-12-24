// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR applied to the TTY heads (m5a-plan V2: 3 の 14, 4.6, 4.11; m5a-tables 4.1 and 4.4):
//! the value wanted of each head reaches its CRTC without a modeset of its own.
//!
//! What is wanted of a head (`D`) is asked from above ([`TtyApp::set_head_vrr`]; the VRR
//! policy, `app::vrr`, asks it at the end of each loop iteration: `policy`) and holds only where the head can run at a
//! variable refresh in its mode ([`VrrCapability`]: vrr_capable, and a range its EDID states
//! that the mode's refresh lies in). Each head's [`HeadVrr`] keeps it, across the head's
//! adoptions, and applies it to the head's presenter in two ways:
//! - every modeset of the CRTC (the head lit, powered on, or after the session's
//!   activation) carries it (`DrmPresenter::want_vrr`; m5a-tables V-E11, V-E12, V-E14);
//! - otherwise a try without a modeset (`DrmPresenter::try_vrr`), asked of the device's
//!   [`KmsOrder`] so that it never touches a CRTC whose flip is pending and comes after a
//!   color switch asked before it, is made before the head's next frame is drawn, and the
//!   head is then drawn (a frame that carries the value also when nothing changed).
//!
//! The head's value follows its presenter (`DrmPresenter::vrr`): what the next commit
//! writes, what the pending flip wrote, and what the last flip applied, which alone tells
//! the clock and the cursor (m5a-plan V4). A try is made while the value the next commit
//! writes is not the one wanted: after the wish changed, after each flip of the head (a try
//! that was busy, a value a failed queue put back), after the session's activation and after
//! a color switch. KMS refusing a value without a modeset tells that the head's monitor
//! needs a modeset to switch it ([`VrrToggle::NeedsModeset`]): no try is made on it again,
//! and its value changes only with the modesets made anyway (m5a-plan 12 の 4: the policy
//! then treats it as `always`). KMS refusing the frames that carry a prepared value twice in
//! a row (the value together with what those frames change, cp-m5a-p-review P3-1) rests
//! the head's tries until the wish changes or the head is adopted again. A try that fails
//! for another reason (a TEST_ONLY commit's ENOMEM) asks for a composited frame, after whose
//! flip it is made again; two such failures in a row rest the tries until the wish changes,
//! the head is adopted again or the device's configuration generation goes on (the session's
//! activation, a hotplug, a color switch, a configuration: cp-m5a-2-review B3-1).

use std::collections::BTreeMap;

use koke_timing::{ClockEvent, FrameClock as _};

use super::TtyApp;
use super::kms_order::{Admission, ConfigGeneration, KmsOp, KmsOrder, Ready};
use super::outputs::HeadFacts;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeError};
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::{HeadId, HeadIdentity};
use crate::output::drm::{DrmPresenter, ScanoutChain, ScanoutError};
use crate::output::vrr::VrrTry;
use crate::output::{FrameId, OutputPresenter as _};

/// The refused carries, or the failed tries, in a row after which a head rests its tries
/// (cp-m5a-p-review P3-1, cp-m5a-2-review B3-1).
const REST_AFTER: u32 = 2;

/// Whether a head can run at a variable refresh in its mode (m5a-tables 4.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrCapability {
    /// KMS can drive it with VRR, up to `max_mhz` in the mode.
    Capable { range: VrrRange, max_mhz: u32 },
    /// Its connector has no vrr_capable property (HDMI on i915), or it reads 0.
    NotCapable,
    /// vrr_capable, but its EDID states no range kokeWM reads (`None`), or one refused for
    /// itself or for the mode's refresh.
    NoRange(Option<VrrRangeError>),
}

impl VrrCapability {
    /// The capability of a connector whose vrr_capable property reads `vrr_capable` (`None`:
    /// it has none), whose EDID states `range`, in a mode of `refresh_mhz`.
    pub(crate) fn of(
        vrr_capable: Option<bool>,
        range: &Result<Option<VrrRange>, VrrRangeError>,
        refresh_mhz: u32,
    ) -> Self {
        if vrr_capable != Some(true) {
            return Self::NotCapable;
        }
        match range {
            Ok(Some(range)) => match range.effective_max_mhz(refresh_mhz) {
                Ok(max_mhz) => Self::Capable {
                    range: *range,
                    max_mhz,
                },
                Err(e) => Self::NoRange(Some(e)),
            },
            Ok(None) => Self::NoRange(None),
            Err(e) => Self::NoRange(Some(*e)),
        }
    }

    pub(crate) fn is_capable(&self) -> bool {
        matches!(self, Self::Capable { .. })
    }
}

/// Whether a head's monitor switches VRR without a modeset, as KMS answered its tries.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrToggle {
    /// No try was answered yet.
    Unknown,
    /// KMS took a value without a modeset.
    WithoutModeset,
    /// KMS refused a value without a modeset: it changes only with the modesets made anyway.
    NeedsModeset,
}

/// The VRR a configuration asks of heads where it is not what the VRR policy asks of them
/// now: an output-management change's candidate, or kokectl's change, that changes their
/// monitors' VRR modes (CP-M6-2 E1-3, J-4050). For each such head, the value its TEST and first modeset carry, and the
/// one asked of it before, which the configuration's own rollback asks again. None: every head
/// as asked now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VrrAsks {
    /// By head: the value asked before, and the value asked.
    heads: BTreeMap<HeadId, (bool, bool)>,
}

impl VrrAsks {
    /// Asks `on` of `head`, of which `before` was asked.
    pub(crate) fn ask(&mut self, head: HeadId, before: bool, on: bool) {
        self.heads.insert(head, (before, on));
    }

    /// The value asked of `head`, or while the configuration is `rolling_back` the one asked
    /// before; `None` for a head asked as now.
    pub(crate) fn of(&self, head: HeadId, rolling_back: bool) -> Option<bool> {
        let &(before, on) = self.heads.get(&head)?;
        Some(if rolling_back { before } else { on })
    }

    /// The asks that put these back: each head asked what was asked of it before (a put-back
    /// of the configuration; its own rollback asks these again).
    pub(crate) fn undone(&self) -> Self {
        let heads = self
            .heads
            .iter()
            .map(|(&head, &(before, on))| (head, (on, before)))
            .collect();
        Self { heads }
    }
}

/// What a head needs after a VRR step.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrNeed {
    Nothing,
    /// A frame, to carry the value prepared.
    Frame,
}

/// The VRR of one head (see the module documentation): what is wanted of it, whether it can
/// run at a variable refresh, and how KMS switches it. Kept across the head's adoptions.
#[derive(Debug)]
pub(crate) struct HeadVrr {
    /// The connector it was last adopted on, for the log.
    connector: String,
    /// The monitor whose toggle is known.
    identity: Option<HeadIdentity>,
    capability: VrrCapability,
    /// The capability logged last (each change is logged once).
    logged: Option<VrrCapability>,
    /// VRR is asked of the head.
    asked: bool,
    /// It mirrors another head (ADR-041): it runs at a fixed refresh, whatever is asked of it.
    mirrors: bool,
    toggle: VrrToggle,
    /// The presenter's refused carries when the head last started trying.
    refusals_base: u32,
    /// The tries rest (logged once).
    resting: bool,
    /// The tries that failed in a row for another reason than a refusal, and the device's
    /// configuration generation they failed in (B3-1): another generation forgets them.
    failed: Option<(ConfigGeneration, u32)>,
    /// A try was busy (the next commit is a modeset, which carries the value) after the
    /// frame queued last then (`None`: none was): no try until another frame is queued.
    busy_after: Option<Option<FrameId>>,
    /// The presenter's queued frame and applied value told in the log last.
    told: (Option<FrameId>, Option<bool>),
}

impl Default for HeadVrr {
    fn default() -> Self {
        Self::new()
    }
}

impl HeadVrr {
    /// A head never adopted: nothing asked, not capable.
    pub(crate) fn new() -> Self {
        Self {
            connector: String::new(),
            identity: None,
            capability: VrrCapability::NotCapable,
            logged: None,
            asked: false,
            mirrors: false,
            toggle: VrrToggle::Unknown,
            refusals_base: 0,
            resting: false,
            failed: None,
            busy_after: None,
            told: (None, None),
        }
    }

    /// The head was adopted (its new presenter not yet drawn) showing the monitor of
    /// `facts` in a mode of `refresh_mhz`: its capability is read again, the toggle known of
    /// another monitor is forgotten, and its tries start again. Returns the value its first
    /// modeset is to carry.
    pub(crate) fn adopted(&mut self, facts: &HeadFacts, refresh_mhz: u32) -> bool {
        self.connector.clone_from(&facts.connector.name);
        self.told = (None, None);
        if self.identity.as_ref() != Some(&facts.identity) {
            self.identity = Some(facts.identity.clone());
            self.toggle = VrrToggle::Unknown;
        }
        let capability = VrrCapability::of(facts.vrr_capable, &facts.vrr_range, refresh_mhz);
        if self.logged != Some(capability) {
            self.logged = Some(capability);
            let connector = facts.connector.name.as_str();
            match capability {
                VrrCapability::Capable { range, max_mhz } => tracing::info!(
                    connector,
                    %range,
                    max_mhz,
                    "the head can run at a variable refresh"
                ),
                VrrCapability::NotCapable => {
                    tracing::info!(connector, "the head is not vrr_capable; no VRR");
                }
                VrrCapability::NoRange(e) => tracing::warn!(
                    connector,
                    error = ?e,
                    "the head is vrr_capable but no VRR range of its EDID holds for the mode; no VRR"
                ),
            }
        }
        self.capability = capability;
        self.refusals_base = 0;
        self.resting = false;
        self.failed = None;
        self.busy_after = None;
        self.wanted()
    }

    /// The value [`adopted`](Self::adopted) would have the first modeset carry were the head
    /// adopted, as one that mirrors none, showing the monitor of `facts` in a mode of `refresh_mhz`, VRR asked of it as
    /// `asked` says (`None`: as now; a configuration's own ask, [`VrrAsks`]): what a
    /// configuration's TEST tests of it (m5a-plan 4.8). Nothing changes.
    pub(crate) fn wanted_on(
        &self,
        facts: &HeadFacts,
        refresh_mhz: u32,
        asked: Option<bool>,
    ) -> bool {
        asked.unwrap_or(self.asked)
            && VrrCapability::of(facts.vrr_capable, &facts.vrr_range, refresh_mhz).is_capable()
    }

    /// Whether VRR is asked of the head (the policy's value, before its capability).
    pub(crate) fn asked(&self) -> bool {
        self.asked
    }

    /// A configuration asks VRR `on` of the head it is about to adopt ([`VrrAsks`]): the
    /// adoption's first modeset carries it, and the policy asks it again after.
    pub(crate) fn ask_at_adoption(&mut self, on: bool) {
        self.asked = on;
    }

    /// The head is about to be adopted as one that `mirrors` another, or not. What is asked of
    /// it is kept meanwhile, for the modeset that ends the mirroring.
    pub(crate) fn mirrors_at_adoption(&mut self, mirrors: bool) {
        self.mirrors = mirrors;
    }

    /// The value wanted of the head (`D`): asked, where the head can run at a variable
    /// refresh and mirrors none.
    pub(crate) fn wanted(&self) -> bool {
        self.asked && self.capability.is_capable() && !self.mirrors
    }

    pub(crate) fn capability(&self) -> VrrCapability {
        self.capability
    }

    /// How KMS switches the head's VRR, as its tries told.
    pub(crate) fn toggle(&self) -> VrrToggle {
        self.toggle
    }

    /// Asks VRR `on` of the head, whose presenter is `presenter`; returns whether the value
    /// wanted changed (its modesets then carry it, and its tries start again).
    pub(crate) fn want<C: ScanoutChain>(
        &mut self,
        on: bool,
        presenter: &mut DrmPresenter<C>,
    ) -> bool {
        let before = self.wanted();
        self.asked = on;
        let changed = self.wanted() != before;
        if changed {
            self.refusals_base = presenter.vrr_carry_refusals();
            self.resting = false;
            self.failed = None;
            self.busy_after = None;
        }
        presenter.want_vrr(self.wanted());
        changed
    }

    /// Asks `order` for a try of the head on `crtc` if one is due, and makes it if the order
    /// admits it now; a try the order keeps comes back through [`KmsOrder::next_ready`]
    /// ([`HeadVrr::run`]).
    pub(crate) fn step<C: ScanoutChain>(
        &mut self,
        crtc: u32,
        presenter: &mut DrmPresenter<C>,
        order: &mut KmsOrder,
    ) -> VrrNeed {
        presenter.want_vrr(self.wanted());
        self.observe(presenter);
        let generation = order.generation();
        let Some(on) = self.due(presenter, generation) else {
            return VrrNeed::Nothing;
        };
        let op = KmsOp::TryVrr {
            crtc,
            on,
            generation,
        };
        match order.request(op) {
            Admission::Run => self.run(presenter, generation),
            Admission::Deferred
            | Admission::FlipPending
            | Admission::Inactive
            | Admission::Stale => VrrNeed::Nothing,
        }
    }

    /// Makes the try the order admitted in its configuration generation `generation`, of the
    /// value due now (a newer wish may have come since it was asked); nothing if none is due.
    pub(crate) fn run<C: ScanoutChain>(
        &mut self,
        presenter: &mut DrmPresenter<C>,
        generation: ConfigGeneration,
    ) -> VrrNeed {
        let Some(on) = self.due(presenter, generation) else {
            return VrrNeed::Nothing;
        };
        let tried = presenter.try_vrr(on);
        if tried.is_ok() {
            self.failed = None;
        }
        match tried {
            Ok(VrrTry::Prepared) => {
                if self.toggle == VrrToggle::Unknown {
                    self.toggle = VrrToggle::WithoutModeset;
                }
                tracing::info!(output = %self.connector, value = %on_off(on), "vrr prepared");
                VrrNeed::Frame
            }
            // KMS needs a modeset to switch the head's VRR: it changes only with the modesets
            // made anyway, and the policy runs the head as always (m5a-plan 12 の 4).
            Ok(VrrTry::Refused) => {
                self.toggle = VrrToggle::NeedsModeset;
                tracing::warn!(
                    output = %self.connector,
                    value = %on_off(on),
                    fallback = %"always",
                    "vrr refused"
                );
                VrrNeed::Nothing
            }
            // The next commit is a modeset: it carries the value wanted.
            Ok(VrrTry::Busy) => {
                self.busy_after = Some(last_frame(presenter));
                VrrNeed::Nothing
            }
            // The activation steps the heads again.
            Err(ScanoutError::Inactive | ScanoutError::NotMaster) => VrrNeed::Nothing,
            // Another failure (B3-1): a composited frame, after whose flip the try is made
            // again, until two in a row rest the tries.
            Err(e) => {
                let failed = match self.failed {
                    Some((at, failed)) if at == generation => failed + 1,
                    _ => 1,
                };
                self.failed = Some((generation, failed));
                if failed < REST_AFTER {
                    tracing::warn!(
                        output = %self.connector,
                        %e,
                        on,
                        "the head's VRR try failed; it is made again after the next flip"
                    );
                    presenter.composite_next();
                    VrrNeed::Frame
                } else {
                    tracing::warn!(
                        output = %self.connector,
                        %e,
                        on,
                        failed,
                        "the head's VRR tries failed in a row; they rest until the wish or the \
                         configuration changes"
                    );
                    VrrNeed::Nothing
                }
            }
        }
    }

    /// A color switch of the head ended; its last color commit read the CRTC's VRR_ENABLED
    /// back as `read_back` (m5a-tables V-E13). The color commit does not write it, and each
    /// page flip writes the value Smithay holds, so a value that differs from the one
    /// applied is put right by the next frame, which the head then needs: composited in
    /// full, as nothing else may have changed.
    pub(crate) fn color_switched<C: ScanoutChain>(
        &mut self,
        read_back: Option<bool>,
        presenter: &mut DrmPresenter<C>,
    ) -> VrrNeed {
        let applied = presenter.vrr().applied;
        match (read_back, applied) {
            (Some(read), Some(applied)) if read != applied => {
                tracing::warn!(
                    read,
                    applied,
                    "the CRTC's VRR_ENABLED after the color commit is not the one applied; \
                     the next flip writes it again"
                );
                presenter.composite_next();
                VrrNeed::Frame
            }
            _ => VrrNeed::Nothing,
        }
    }

    /// Tells the log what the presenter did with the head's VRR since it was told last: a
    /// frame queued that carries another value than the one applied (`vrr queued`), and a
    /// flip that changed the value applied (`vrr applied`; m5a-s9 3.3).
    pub(crate) fn observe<C: ScanoutChain>(&mut self, presenter: &DrmPresenter<C>) {
        let state = presenter.vrr();
        let (told_frame, told_applied) = self.told;
        if let Some((value, frame)) = state.queued
            && told_frame != Some(frame)
            && Some(value) != state.applied
        {
            tracing::info!(
                output = %self.connector,
                value = %on_off(value),
                frame = frame.0,
                "vrr queued"
            );
        }
        if state.applied.is_some() && state.applied != told_applied {
            tracing::info!(
                output = %self.connector,
                value = %on_off(state.applied == Some(true)),
                "vrr applied"
            );
        }
        self.told = (state.queued.map(|(_, frame)| frame), state.applied);
    }

    /// The value to try without a modeset now, in the device's configuration generation
    /// `generation`, if any: the one wanted, where the next commit writes another and the
    /// head's tries do not rest.
    fn due<C: ScanoutChain>(
        &mut self,
        presenter: &DrmPresenter<C>,
        generation: ConfigGeneration,
    ) -> Option<bool> {
        let on = self.wanted();
        if on == presenter.vrr().prepared
            || self.toggle == VrrToggle::NeedsModeset
            || self.busy_after == Some(last_frame(presenter))
        {
            return None;
        }
        match self.failed {
            Some((at, _)) if at != generation => self.failed = None,
            Some((_, failed)) if failed >= REST_AFTER => return None,
            _ => {}
        }
        let refused = presenter
            .vrr_carry_refusals()
            .saturating_sub(self.refusals_base);
        if refused >= REST_AFTER {
            if !self.resting {
                self.resting = true;
                tracing::warn!(
                    refused,
                    on,
                    "KMS refused the frames carrying the head's VRR; its tries rest"
                );
            }
            return None;
        }
        Some(on)
    }
}

/// A VRR value as the log tells it.
pub(crate) fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The frame `presenter` queued last.
fn last_frame<C: ScanoutChain>(presenter: &DrmPresenter<C>) -> Option<FrameId> {
    presenter.last_queued().map(|q| q.frame.id)
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Asks VRR `on` of `head` (the on-demand policy's wish, m5a-plan V3): its modesets
    /// carry it from now on, and it is tried without a modeset at once if it can be.
    /// Nothing for a head that is not driven.
    pub(crate) fn set_head_vrr(&mut self, head: HeadId, on: bool) {
        let Some((vrr, h)) = self.heads.vrr_of(head) else {
            return;
        };
        if vrr.want(on, h.output.presenter_mut()) {
            tracing::debug!(connector = %h.name, on, "VRR asked of the head");
            self.step_vrr(head);
        }
    }

    /// Tells the log what `head`'s presenter did with its VRR (`HeadVrr::observe`).
    pub(super) fn observe_vrr(&mut self, head: HeadId) {
        if let Some((vrr, h)) = self.heads.vrr_of(head) {
            vrr.observe(h.output.presenter_mut());
        }
    }

    /// Tries `head`'s VRR through the device's order if a try is due (see the module
    /// documentation), while the session is active and the head is on.
    pub(super) fn step_vrr(&mut self, head: HeadId) {
        if !self.session.is_active() || !self.head_on(head) {
            self.observe_vrr(head);
            return;
        }
        let Some((vrr, h)) = self.heads.vrr_of(head) else {
            return;
        };
        let need = vrr.step(h.crtc, h.output.presenter_mut(), &mut self.kms_order);
        self.vrr_need(head, need);
    }

    /// Steps every driven head's VRR.
    pub(super) fn step_every_vrr(&mut self) {
        for head in self.heads.ids() {
            self.step_vrr(head);
        }
    }

    /// Runs what the device's order hands back now: the tries it kept until a flip or the
    /// activation, and the ones prepared in a generation gone, which are asked again; the
    /// presents a configuration's turn kept, and the DPMS offs kept until their CRTC's flip.
    pub(super) fn run_kms_order(&mut self) {
        while let Some(ready) = self.kms_order.next_ready() {
            match ready {
                // Admitted: it runs now, not behind what was asked after it (E3-2).
                Ready::Run(KmsOp::Present { crtc }) => {
                    if let Some(head) = self.heads.on_crtc(crtc)
                        && self.render_asked(head)
                    {
                        self.render_admitted(head);
                    }
                }
                Ready::Run(KmsOp::TurnOff { crtc }) => {
                    if let Some(head) = self.heads.on_crtc(crtc) {
                        self.turn_off_at_flip(head);
                    }
                }
                Ready::Run(KmsOp::SwitchColor { crtc }) => {
                    if let Some(head) = self.heads.on_crtc(crtc) {
                        let driven = self.drive(head, |hdr, t| hdr.admitted(t));
                        self.carry_out(head, driven);
                    }
                }
                Ready::Run(KmsOp::TryVrr {
                    crtc, generation, ..
                }) => {
                    let Some(head) = self.heads.on_crtc(crtc) else {
                        continue;
                    };
                    if !self.session.is_active() || !self.head_on(head) {
                        continue;
                    }
                    let Some((vrr, h)) = self.heads.vrr_of(head) else {
                        continue;
                    };
                    let need = vrr.run(h.output.presenter_mut(), generation);
                    self.vrr_need(head, need);
                }
                Ready::Stale(KmsOp::TryVrr { crtc, .. }) => {
                    if let Some(head) = self.heads.on_crtc(crtc) {
                        self.step_vrr(head);
                    }
                }
                Ready::Run(op) | Ready::Stale(op) => {
                    tracing::debug!(?op, "an operation of the KMS order no one asked here");
                }
            }
        }
    }

    /// A color switch of `head` ended (its connector's color state may have changed): the
    /// device's configuration generation goes on, and the head's VRR is checked against what
    /// the color commit read back.
    pub(super) fn vrr_after_color_switch(&mut self, head: HeadId) {
        self.kms_order.color_changed();
        if let Some((vrr, h)) = self.heads.vrr_of(head) {
            let read_back = h.hdr.take_read_back_vrr();
            let need = vrr.color_switched(read_back, h.output.presenter_mut());
            self.vrr_need(head, need);
        }
        self.run_kms_order();
        self.step_vrr(head);
    }

    /// Asks `head`'s clock for a frame if its VRR needs one.
    fn vrr_need(&mut self, head: HeadId, need: VrrNeed) {
        if need != VrrNeed::Frame {
            return;
        }
        let now = self.runtime.now();
        if let Some(h) = self.heads.get_mut(head) {
            let decision = h.clock.handle(ClockEvent::Damage, now);
            self.apply(head, decision);
        }
    }
}

mod policy;
#[cfg(test)]
mod tests;

pub(crate) use policy::HeadPolicies;
