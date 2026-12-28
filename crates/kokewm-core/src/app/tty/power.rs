// SPDX-License-Identifier: GPL-3.0-or-later
//! DPMS of the TTY heads (m2-plan 3.26, O5): `BackendControl::set_power`, and the state's
//! asks (the DPMS timeout, input; `app::power`) carried out as kokectl's are
//! (`changes::power_monitors`): through what the app wants of the monitors and the outputs'
//! configuration, so that what the app wants of each head keeps its power.
//!
//! A head powered off stops as it does while the session is paused: its clock is paused
//! (nothing is drawn; a pending flip is still watched), its output is neither lit nor paced
//! (the fallback answers its clients), and its CRTC is turned off (`DrmPresenter::turn_off`)
//! once no flip is pending: at once, or at that flip's vblank, so that the blocking modeset
//! never races a flip (the device's `KmsOrder` admits it, or defers it to the flip and hands
//! it back there). KMS refusing it leaves the head as it was (ADR-019 decision 2): at
//! once the power off is refused, and at the flip the head is powered on again (its CRTC
//! still shows its frame) and its power off is no longer wanted. A lost DRM master or a
//! paused device at the flip is left to the activation. While the session is paused it is
//! only marked off: the activation turns every CRTC off, and leaves a head that is off as
//! it is. Powering a head on resumes it as an activation does (its presenter reads its CRTC
//! back, its CRTC gets the gamma ramp set last while it is still off, it is drawn in full in a
//! modeset, its color driver resumes); while the session is
//! paused, the activation does. One that was off as the machine woke is then read back, as
//! the heads that were on through the suspend are (`wake`). A head is not powered off while a
//! color switch holds it, and is given no color while it is off.

use koke_timing::{ClockEvent, FrameClock as _, GenerationChange};

use super::TtyApp;
use super::kms_order::{Admission, KmsOp};
use crate::app::control::ControlError;
use crate::app::output_config::Step;
use crate::app::power::{PowerAnswer, PowerAsk};
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::InvalidateReason;
use crate::output::configure::{ConfigureError, Head, HeadId, HeadIdentity, Power};
use crate::output::drm::{ScanoutChain, ScanoutError};

/// The INFO line of each power ask the loop carries out (s11-power reads it: the connector,
/// the reason, on or off).
pub(crate) const POWER_ASKED: &str = "the output's power is asked";

/// Whether a driven head shows anything.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HeadPower {
    On,
    /// Off; its CRTC is turned off at the vblank of the flip pending when it was powered off.
    TurningOff,
    Off,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Powers the heads as the state asks (the DPMS timeout, input, logind's sleep,
    /// output-power clients), each ask with its reason: their monitors are wanted powered
    /// so (`power_monitors`), and only their power changes. A power the backend refuses is
    /// not wanted, so the next activation does not ask it again, and the state is told
    /// (`power_answered`): the output-power clients learn the mode the head kept.
    ///
    /// The idleness and the sleep are followed as such too ([`OutputWishes::follow_rest`]), and end
    /// for every monitor at once ([`OutputWishes::asks_of_the_session`]).
    ///
    /// [`OutputWishes::follow_rest`]: crate::app::profiles::OutputWishes::follow_rest
    /// [`OutputWishes::asks_of_the_session`]: crate::app::profiles::OutputWishes::asks_of_the_session
    pub(super) fn carry_out_power(&mut self) {
        let state = self.runtime.state_mut();
        let (asked, resting) = (state.take_power_requests(), state.resting());
        let is_called = state.take_call();
        let wakes = state.config().power.wake_on_input;
        if is_called {
            self.retry.called();
        }
        let changed = (self.wishes).follow_rest(resting, self.configured.heads(), &self.shown);
        if asked.is_empty() && changed.is_none() {
            if is_called {
                self.follow_lid();
            }
            return;
        }
        let mut ended = changed.unwrap_or_default();
        ended.retain(|end| *end != PowerAsk::Wake || wakes);
        ended.extend((asked.iter().map(|(_, ask)| *ask)).filter(|ask| ask.is_way_back()));
        let is_explicit = asked.iter().any(|(_, ask)| *ask == PowerAsk::ExplicitOn);
        if is_explicit || ended.contains(&PowerAsk::Resume) {
            self.retry.anew();
        }
        let asked = asked.into_iter();
        let asked = asked.filter_map(|(head, ask)| Some((self.identity_of(head)?, ask)));
        let asks = (self.wishes).asks_of_the_session(asked.collect(), &ended);
        self.desired = self.wanted(&self.wishes, &self.shown);
        for (monitor, ask) in &asks {
            tracing::info!(
                connector = %monitor.connector,
                reason = ask.reason(),
                power = ?ask.power(),
                "{POWER_ASKED}"
            );
        }
        if !asks.is_empty() {
            self.power_and_answer(&asks);
        }
        self.follow_lid();
    }

    /// Asks `asks` of the monitors ([`Self::power_monitors`]), and tells the state of the heads
    /// that kept their power.
    pub(super) fn power_and_answer(&mut self, asks: &[(HeadIdentity, PowerAsk)]) {
        // A client is told of no output but those that show something, and asks each by itself: it
        // cannot say that it puts off them all.
        let refused = self.power_monitors(asks, true);
        if let Err(e) = &refused {
            tracing::warn!(%e, "the heads cannot be powered as asked");
        }
        // A mirror has no ask of its own, and may refuse the power it follows.
        let kept_its_power = |head: &&Head| match &refused {
            Ok(steps) => steps.iter().any(|step| {
                matches!(step.step, Step::Power(_)) && step.output == head.identity.connector
            }),
            Err(_) => asks.iter().any(|(monitor, _)| *monitor == head.identity),
        };
        let heads = self.configured.heads().iter();
        let answered: Vec<HeadId> = heads.filter(kept_its_power).map(|head| head.id).collect();
        for head in answered {
            self.runtime
                .state_mut()
                .power_answered(head, PowerAnswer::Refused);
        }
    }

    /// `BackendControl::set_power`: powers `head` on or off (nothing if it already is).
    pub(super) fn set_head_power(
        &mut self,
        head: HeadId,
        power: Power,
    ) -> Result<(), ControlError> {
        let now = self
            .heads
            .get(head)
            .ok_or(ConfigureError::UnknownHead(head))?
            .power;
        match (power, now) {
            (Power::Off, HeadPower::On) => self.power_off(head),
            (Power::On, HeadPower::TurningOff | HeadPower::Off) => self.power_on(head),
            (Power::Off, HeadPower::TurningOff | HeadPower::Off) | (Power::On, HeadPower::On) => {
                Ok(())
            }
        }
    }

    /// Whether the heads are ready for the machine's sleep (`app::sleep`): none is still
    /// turning off, and none that is on has a flip pending.
    pub(super) fn flips_settled(&mut self) -> bool {
        self.heads.iter_mut().all(|(_, h)| match h.power {
            HeadPower::Off => true,
            HeadPower::TurningOff => false,
            HeadPower::On => !h.output.presenter_mut().flip_pending(),
        })
    }

    /// Whether `head` is driven and on.
    pub(super) fn head_on(&self, head: HeadId) -> bool {
        self.heads
            .get(head)
            .is_some_and(|h| h.power == HeadPower::On)
    }

    /// The flip of `head` that was pending when it was powered off happened: its CRTC is
    /// turned off now (while the session is active; the activation turns it off otherwise).
    /// KMS refusing it powers the head on again, and its power off is no longer wanted
    /// (`unwish_power_off`); a lost DRM master or a paused device leaves it off, for the
    /// activation turns every CRTC off.
    pub(super) fn turn_off_at_flip(&mut self, head: HeadId) {
        let active = self.session.is_active();
        let Some(h) = self.heads.get_mut(head) else {
            return;
        };
        if h.power != HeadPower::TurningOff {
            return;
        }
        let turned_off = if active {
            h.output.presenter_mut().turn_off()
        } else {
            Ok(())
        };
        let id = h.id;
        match turned_off {
            Ok(()) if active => {
                h.power = HeadPower::Off;
                h.turned_off();
            }
            Ok(()) => h.power = HeadPower::Off,
            Err(e @ (ScanoutError::NotMaster | ScanoutError::Inactive)) => {
                tracing::info!(
                    %e,
                    connector = %h.name,
                    "the head's CRTC is left for the activation to turn off"
                );
                h.power = HeadPower::Off;
            }
            Err(e) => {
                tracing::warn!(
                    %e,
                    connector = %h.name,
                    "KMS refused to turn the head's CRTC off at its flip; it stays on"
                );
                if let Err(e) = self.power_on(head) {
                    tracing::warn!(%e, "the head cannot be powered on again");
                }
                self.unwish_power_off(head);
                self.runtime
                    .state_mut()
                    .power_answered(head, PowerAnswer::Refused);
                return;
            }
        }
        self.runtime.state_mut().set_output_powered(id, false);
    }

    /// Powers `head` off (see the module documentation). Refused while a color switch holds
    /// it, or when KMS refuses to turn its CRTC off: nothing changed then.
    fn power_off(&mut self, head: HeadId) -> Result<(), ControlError> {
        let active = self.session.is_active();
        let Some(h) = self.heads.get_mut(head) else {
            return Ok(());
        };
        if h.hdr.held() {
            return Err(ControlError::Refused(
                "a color switch holds the head; it can be powered off once that ends".into(),
            ));
        }
        // The device's order defers the CRTC's turning off to after its pending flip
        // (m5a-plan 4.11), as the presenter refuses it then; it hands it back at that flip.
        let admitted =
            active && self.kms_order.request(KmsOp::TurnOff { crtc: h.crtc }) == Admission::Run;
        h.power = if !active {
            HeadPower::Off
        } else if !admitted {
            HeadPower::TurningOff
        } else {
            match h.output.presenter_mut().turn_off() {
                Ok(()) => {
                    h.turned_off();
                    HeadPower::Off
                }
                Err(ScanoutError::FlipPending) => HeadPower::TurningOff,
                Err(e) => return Err(ControlError::Refused(Box::new(e))),
            }
        };
        h.render_target = None;
        tracing::info!(connector = %h.name, "the head is powered off");
        let id = h.id;
        let off = h.power == HeadPower::Off;
        let state = self.runtime.state_mut();
        if off {
            state.set_output_powered(id, false);
        }
        h.tell_lit(state, false);
        h.tell_paced(state, false);
        self.vrr_transition(head, koke_timing::LfcCancelReason::PausedOrHeld);
        let now = self.runtime.now();
        if let Some(h) = self.heads.get_mut(head) {
            h.recent.reset_timing(now);
            h.starts.change(GenerationChange::Pause);
            let decision = h.clock.handle(ClockEvent::Pause, now);
            self.apply(head, decision);
        }
        Ok(())
    }

    /// Powers `head` on (see the module documentation). Refused when its presenter cannot
    /// read its CRTC back: it stays off then.
    fn power_on(&mut self, head: HeadId) -> Result<(), ControlError> {
        let active = self.session.is_active();
        let Some(h) = self.heads.get_mut(head) else {
            return Ok(());
        };
        let turned_off = h.power == HeadPower::Off;
        if active && turned_off {
            h.output
                .presenter_mut()
                .resume()
                .map_err(|e| ControlError::Refused(Box::new(e)))?;
            h.output.invalidate_render_state(InvalidateReason::PowerOn);
            self.write_ramp_before_lighting(head);
        }
        let Some(h) = self.heads.get_mut(head) else {
            return Ok(());
        };
        h.power = HeadPower::On;
        tracing::info!(connector = %h.name, "the head is powered on");
        let id = h.id;
        self.runtime.state_mut().set_output_powered(id, true);
        let off_at_the_wake = self.suspend.was_off_at_the_wake(head);
        if !active {
            return Ok(());
        }
        self.flips_can_come();
        if let Some(h) = self.heads.get_mut(head) {
            let state = self.runtime.state_mut();
            h.tell_paced(state, true);
            h.tell_lit(state, true);
        }
        // A head turned off missed the color driver's resume of an activation it was off
        // through; within the session the resume changes nothing.
        let driven = turned_off
            .then(|| self.drive(head, |hdr, t| hdr.resumed(t)))
            .flatten();
        let now = self.runtime.now();
        if let Some(h) = self.heads.get_mut(head) {
            let flip_pending = h.output.presenter_mut().flip_pending();
            h.recent.reset_timing(now);
            h.starts.change(GenerationChange::Resume);
            let decision = h.clock.handle(ClockEvent::Resume { flip_pending }, now);
            self.apply(head, decision);
        }
        self.carry_out(head, driven);
        if turned_off && off_at_the_wake {
            self.follow_lit_head(head);
        }
        Ok(())
    }
}
