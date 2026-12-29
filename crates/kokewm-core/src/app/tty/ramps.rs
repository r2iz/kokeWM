// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs' gamma ramps on the heads' CRTCs (ADR-046): what a client wants of an output
//! ([`State::gamma_ramp`](crate::app::State::gamma_ramp)) goes to the KMS
//! device after each iteration, and is put on the CRTC as soon as that disturbs nothing.
//!
//! While a head's color stays, its ramp goes in a flip of its own, without a modeset and
//! without drawing: the planes keep their buffers, so a client's buffer scanned out stays
//! there. That flip takes the place of a frame's, so [`RampPacing`] keeps the flips apart
//! ([`INTERVAL`]; of the ramps set meanwhile only the last is shown) and lets the output's
//! frames go first for a while ([`YIELDS_FOR`]). It waits for a pending flip, tearing ones
//! too, and stays away from color switches, configurations and recoveries. The ramp of a
//! head that is off is written at once, so that the head lights with it; the one set last
//! goes before the head lights, however soon after another
//! ([`TtyApp::write_ramp_before_lighting`]). What the CRTC holds
//! while the output shows HDR, and across a session's pause, is the color writes' matter
//! (`backend::tty::color::writer`). A mirror shows no ramp.
//!
//! Another DRM master would show what is left on the CRTCs: before kokeWM itself switches
//! the VT, the ramps are taken off ([`TtyApp::leave_for_vt`]). They come back with the
//! activation, or [`LEAVING`] later if the session was never paused.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::PresentOutcome;

use super::TtyApp;
use super::power::HeadPower;
use crate::backend::tty::color::{ConnectorColors, RampCommit};
use crate::backend::tty::error::TtyError;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::lease::LeaseKms as _;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::HeadId;
use crate::output::drm::ScanoutChain;

/// The least time between two ramps of a head: a fade of a night light still looks smooth.
const INTERVAL: Duration = Duration::from_millis(50);

/// How long a ramp lets the output's frames go first.
const YIELDS_FOR: Duration = Duration::from_millis(100);

/// When a ramp that KMS did not take for the moment is tried again.
const RETRY: Duration = Duration::from_millis(100);

/// How long the pause of a VT switch may take to come; kokeWM is staying if none came.
const LEAVING: Duration = Duration::from_secs(1);

/// A flip pending for this long may never complete (the GPU hangs), and a blocking commit
/// would wait for it: the VT switch, the way out of a hang, goes on without one.
const STUCK: Duration = Duration::from_millis(200);

/// What a commit of the ramp alone would meet on a head's CRTC.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    /// The CRTC is off.
    Off,
    /// It is lit, and nothing is due on it.
    Free,
    /// It is lit, and a frame is to be drawn for it.
    FrameDue,
    /// Something else has the CRTC, whose end wakes the loop.
    Busy,
}

/// What to do about a head's ramp now.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// Nothing, until something else wakes the loop.
    Rest,
    /// Nothing before this time.
    At(MonoTime),
    /// Write it.
    Write(RampCommit),
}

/// When a head's ramp may be written.
#[derive(Debug, Default)]
pub(super) struct RampPacing {
    /// Since when a ramp waits for the CRTC.
    waiting_since: Option<MonoTime>,
    /// No ramp is written before.
    not_before: Option<MonoTime>,
}

impl RampPacing {
    /// What to do at `now` about the ramp that waits for `slot`, or with none due (`None`).
    pub(super) fn turn(&mut self, slot: Option<Slot>, now: MonoTime) -> Turn {
        let Some(slot) = slot else {
            self.waiting_since = None;
            return Turn::Rest;
        };
        let since = *self.waiting_since.get_or_insert(now);
        let (commit, yields_until) = match slot {
            Slot::Busy => return Turn::Rest,
            Slot::Off => (RampCommit::AtOnce, None),
            Slot::Free => (RampCommit::Flip, None),
            Slot::FrameDue => (RampCommit::Flip, since.checked_add(YIELDS_FOR)),
        };
        match self.not_before.max(yields_until) {
            Some(at) if at > now => Turn::At(at),
            _ => Turn::Write(commit),
        }
    }

    /// The ramp was written at `now`.
    pub(super) fn written(&mut self, now: MonoTime) {
        self.waiting_since = None;
        self.not_before = now.checked_add(INTERVAL);
    }

    /// KMS did not take the ramp at `now`: when to try again.
    pub(super) fn refused(&mut self, now: MonoTime) -> Option<MonoTime> {
        self.not_before = now.checked_add(RETRY);
        self.not_before
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// The end of an iteration, before the renders: each head's ramp is wanted as its output's
    /// client set it, and written if it is its turn; the timer waits for the next turn.
    pub(super) fn follow_ramps(&mut self) {
        if self.stop.is_stopping() {
            return;
        }
        let now = self.runtime.now();
        if self.leaving_until.is_some_and(|until| until <= now) {
            tracing::debug!("the VT switch did not pause the session; the gamma ramps go on");
            self.stay_on_vt();
        }
        let mut next = self.leaving_until;
        for head in self.heads.ids() {
            let turn = self.follow_ramp(head, now);
            next = [next, turn].into_iter().flatten().min();
        }
        self.arm(|app| &mut app.ramp_timer, next);
    }

    /// Follows the ramp of `head`'s output. Returns when its next turn is, if the loop is to
    /// be woken for it.
    fn follow_ramp(&mut self, head: HeadId, now: MonoTime) -> Option<MonoTime> {
        let h = self.heads.get(head).filter(|h| h.mirror.is_none())?;
        let (id, connector) = (h.id, h.connector);
        let steps = self.kms.ramp_steps(connector);
        self.runtime.state_mut().set_gamma_steps(id, steps);
        let ramp = self.correction(head).ramp;
        self.kms.want_ramp(connector, ramp);
        self.tell_ramp_refusal(head);
        let slot = self
            .kms
            .ramp_due(connector)
            .then(|| self.ramp_slot(head))
            .flatten();
        match self.heads.get_mut(head)?.ramp.turn(slot, now) {
            Turn::Rest => None,
            Turn::At(at) => Some(at),
            Turn::Write(commit) => self.write_ramp(head, commit, now),
        }
    }

    /// `head`, whose CRTC is still off, is about to light: the ramp its output shows by now
    /// goes on the CRTC first, although another was written a moment ago.
    pub(super) fn write_ramp_before_lighting(&mut self, head: HeadId) {
        let Some(h) = self.heads.get(head).filter(|h| h.mirror.is_none()) else {
            return;
        };
        let connector = h.connector;
        let ramp = self.correction(head).ramp;
        self.kms.want_ramp(connector, ramp);
        if self.kms.ramp_due(connector) && self.ramp_slot(head) == Some(Slot::Off) {
            self.write_ramp(head, RampCommit::AtOnce, self.runtime.now());
        }
    }

    /// What a commit of `head`'s ramp would meet now; `None` for a head that is not driven.
    fn ramp_slot(&self, head: HeadId) -> Option<Slot> {
        let h = self.heads.get(head)?;
        if !self.session.is_active()
            || self.recovery.blocks_rendering()
            || !self.kms_order.repeat_allowed(h.crtc)
        {
            return Some(Slot::Busy);
        }
        let busy = h.hdr.held() || h.hdr.switching() || h.output.presenter().flip_pending();
        Some(match h.power {
            HeadPower::Off => Slot::Off,
            HeadPower::TurningOff => Slot::Busy,
            HeadPower::On if busy => Slot::Busy,
            HeadPower::On if h.render_target.is_some() || h.clock.has_redraw() => Slot::FrameDue,
            HeadPower::On => Slot::Free,
        })
    }

    /// Writes `head`'s ramp in a commit of its own, made as `commit` says. Returns when to try
    /// again if KMS did not take it.
    fn write_ramp(&mut self, head: HeadId, commit: RampCommit, now: MonoTime) -> Option<MonoTime> {
        let h = self.heads.get_mut(head)?;
        let (connector, crtc) = (h.connector, h.crtc);
        let mut write = || self.kms.write_ramp(connector, commit);
        let written = match commit {
            RampCommit::AtOnce => write(),
            RampCommit::Flip => h.output.presenter_mut().flip_ramp(write)?,
        };
        if let Err(e) = written {
            tracing::debug!(%e, connector = %h.name, "the gamma ramp was not written");
            let again = h.ramp.refused(now);
            self.tell_ramp_refusal(head);
            return again;
        }
        h.ramp.written(now);
        tracing::debug!(connector = %h.name, ?commit, "gamma ramp written");
        if commit == RampCommit::Flip {
            self.kms_order.flip_queued(crtc);
            // The clock waits for the flip as for a repeat's: no frame was drawn, and nobody
            // is answered for it.
            let decision = h.clock.handle_repeat_presented(PresentOutcome::Queued, now);
            self.apply(head, decision);
        }
        None
    }

    /// The client whose ramp KMS refused on `head`, if it did, is told so, and its ramp goes.
    fn tell_ramp_refusal(&mut self, head: HeadId) {
        let Some(h) = self.heads.get(head) else {
            return;
        };
        if self.kms.take_ramp_refusal(h.connector) {
            tracing::warn!(connector = %h.name, "KMS does not take the client's gamma ramp");
            self.runtime.state_mut().gamma_ramp_refused(h.id);
            self.kms.want_ramp(h.connector, None);
        }
    }

    /// The ramps' timer fired: the iteration it ends follows them.
    pub(super) fn on_ramp_timer(&mut self) {
        self.ramp_timer.fired();
    }

    /// Switches to VT `vt` with no ramp left on the CRTCs, nor on one whose head went before KMS
    /// took its ramp off: the seat takes the DRM master away before it tells of the pause, so
    /// this is the last chance (a switch from outside gives none). A head whose flip is stuck
    /// keeps its ramp.
    pub(super) fn leave_for_vt(&mut self, vt: u32) -> Result<(), TtyError> {
        let now = self.runtime.now();
        for (_, h) in self.heads.iter() {
            let stuck = h
                .clock
                .flip_pending_since()
                .is_some_and(|since| now.saturating_duration_since(since) >= STUCK);
            if stuck {
                tracing::warn!(connector = %h.name, "a flip is stuck; a gamma ramp stays on the CRTC");
            } else if let Err(e) = self.kms.withdraw_ramp(h.connector) {
                tracing::warn!(%e, connector = %h.name, "the gamma ramp cannot be taken off the CRTC");
            }
        }
        // A CRTC that a lessee has is as little kokeWM's to write as another head's.
        let mut taken = self.kms.leased_crtcs();
        taken.extend(self.heads.iter().map(|(_, h)| h.crtc));
        for connector in self.kms.colored() {
            let on = self.kms.ramp_crtc(connector);
            if on.is_some_and(|crtc| !taken.contains(&crtc))
                && let Err(e) = self.kms.withdraw_ramp(connector)
            {
                tracing::warn!(%e, connector, "the gamma ramp of a head let go stays on its CRTC");
            }
        }
        self.leaving_until = now.checked_add(LEAVING);
        self.vt.switch_vt(vt).inspect_err(|_| self.stay_on_vt())
    }

    /// kokeWM keeps the VT after all: the ramps are due again.
    fn stay_on_vt(&mut self) {
        self.leaving_until = None;
        self.kms.let_ramps_back();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    #[test]
    fn a_ramp_is_flipped_at_once_on_a_free_crtc_and_written_on_one_that_is_off() {
        let mut pacing = RampPacing::default();
        assert_eq!(pacing.turn(None, at(1000)), Turn::Rest);
        assert_eq!(
            pacing.turn(Some(Slot::Free), at(1000)),
            Turn::Write(RampCommit::Flip)
        );
        assert_eq!(
            pacing.turn(Some(Slot::Off), at(1000)),
            Turn::Write(RampCommit::AtOnce)
        );
        assert_eq!(pacing.turn(Some(Slot::Busy), at(1000)), Turn::Rest);
    }

    /// A client that sets ramps much faster than the output needs them costs 20 flips a
    /// second at most.
    #[test]
    fn ramps_keep_their_distance() {
        let mut pacing = RampPacing::default();
        let mut written = 0;
        for ms in 1000..2000 {
            match pacing.turn(Some(Slot::Free), at(ms)) {
                Turn::Write(_) => {
                    written += 1;
                    pacing.written(at(ms));
                }
                Turn::At(next) => assert!(next > at(ms) && next <= at(ms + 50), "{ms}"),
                Turn::Rest => panic!("a ramp waits at {ms}"),
            }
        }
        assert_eq!(written, 20);
    }

    #[test]
    fn a_ramp_lets_frames_go_first_for_a_while() {
        let mut pacing = RampPacing::default();
        for ms in [1000, 1016, 1099] {
            assert_eq!(
                pacing.turn(Some(Slot::FrameDue), at(ms)),
                Turn::At(at(1100))
            );
        }
        assert_eq!(pacing.turn(Some(Slot::Busy), at(1100)), Turn::Rest);
        assert_eq!(
            pacing.turn(Some(Slot::FrameDue), at(1101)),
            Turn::Write(RampCommit::Flip)
        );
        pacing.written(at(1101));
        assert_eq!(
            pacing.turn(Some(Slot::FrameDue), at(1160)),
            Turn::At(at(1260)),
            "the next ramp waits anew"
        );
    }

    /// The ramp set last, once its forerunner is no longer due, waits from its own time.
    #[test]
    fn a_ramp_no_longer_due_does_not_count_for_the_next() {
        let mut pacing = RampPacing::default();
        pacing.turn(Some(Slot::FrameDue), at(1000));
        pacing.turn(None, at(1050));

        assert_eq!(
            pacing.turn(Some(Slot::FrameDue), at(1200)),
            Turn::At(at(1300))
        );
    }

    #[test]
    fn a_ramp_kms_did_not_take_is_tried_again_later() {
        let mut pacing = RampPacing::default();
        assert_eq!(pacing.refused(at(1000)), Some(at(1100)));
        assert_eq!(pacing.turn(Some(Slot::Free), at(1050)), Turn::At(at(1100)));
        assert_eq!(
            pacing.turn(Some(Slot::Free), at(1100)),
            Turn::Write(RampCommit::Flip)
        );
    }
}
