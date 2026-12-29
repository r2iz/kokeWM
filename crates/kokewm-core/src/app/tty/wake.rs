// SPDX-License-Identifier: GPL-3.0-or-later
//! Waking from a suspend in the TTY mode (m2-plan 3.27, O6; the rules are `app::wake`'s).
//!
//! The end of each loop iteration looks at the time slept since boot ([`TtyWake`]); a wake
//! starts each driven head's way back, which a timer and the heads' vblanks step:
//! - A flip pending across the suspend is waited for three refreshes; its event may come
//!   late. Then it is abandoned (`DrmPresenter::abandon_flip`): its presentation feedback is
//!   discarded, the pacing takes the flip as done (the frame callbacks and fifo barriers
//!   waiting for it are let go, and the flip watchdog no longer counts it), and a color
//!   switch or a DPMS off waiting for it goes on. A vblank stamped before the abandon is
//!   that flip's late event, and is ignored; one without a time cannot be told, and is
//!   taken (judgment-log 143.5).
//! - The head is driven again once no flip is pending and no color switch holds it: its
//!   desired connector color written (with link-status Good, which trains a link the
//!   suspend left bad again; nothing is committed if KMS shows it already), its presenter
//!   resumed (Smithay's `reset_state` reads the CRTC back, so the next commit is a modeset
//!   if the suspend changed it), its render state invalidated (`InvalidateReason::Woke`)
//!   and a frame drawn, in full.
//! - A few refreshes later what KMS shows of the head is read back (`KmsSession::head_state`):
//!   a bad link, or a CRTC off or without a mode (0x0), drives it again later.
//!
//! - The connectors are read again (`hotplug`), so that a monitor plugged or unplugged while
//!   the machine slept is driven or let go, and its windows follow.
//!
//! A head that was off as the machine woke, as every head is after a sleep logind announced
//! (`app::sleep`), is left to its power-on. That drives it in full, and its way back starts
//! there: it is read back once its frame is shown, and driven again as above if it is not
//! back.
//!
//! The wake is also a sign that the sleep is over, should logind not tell of it
//! (`State::sleep_is_over`).
//!
//! While the session is paused nothing is driven: the activation drives every head again
//! (a flip pending across the suspend is still abandoned, which takes no device) and reads
//! the connectors. While stopping, a wake is only logged.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{ClockEvent, FrameClock as _};

use super::power::HeadPower;
use super::{TtyApp, refresh_interval};
use crate::app::deadline::DeadlineTimer;
use crate::app::input;
use crate::app::input_capture::CaptureEnd;
use crate::app::wake::{HeadWake, SleepClock, Verdict, WakeDetector, WakeStep};
use crate::backend::tty::color::{ConnectorColor as _, ConnectorColors};
use crate::backend::tty::kms::{HeadState, KmsSession};
use crate::backend::tty::seat::VtSwitch;
use crate::output::InvalidateReason;
use crate::output::configure::HeadId;
use crate::output::drm::{ScanoutChain, ShownAgain};

/// The TTY's look-out for a wake, and its heads' ways back from one.
pub(super) struct TtyWake<D> {
    clock: Box<dyn SleepClock>,
    detector: WakeDetector,
    /// The heads on their way back, by head.
    heads: BTreeMap<HeadId, HeadWake>,
    /// The heads that were off as the machine woke, until they are powered on.
    off: BTreeSet<HeadId>,
    /// When each head's flip was abandoned: a vblank stamped earlier is that flip's late
    /// event.
    abandoned: BTreeMap<HeadId, MonoTime>,
    /// At the earliest step of the heads' ways back.
    timer: DeadlineTimer<D>,
}

impl<D: 'static> TtyWake<D> {
    /// Looks out for a wake with `clock` (taking the time slept so far), stepping the ways
    /// back at `timer`.
    pub(super) fn new(clock: Box<dyn SleepClock>, timer: DeadlineTimer<D>) -> Self {
        let mut detector = WakeDetector::default();
        if let Some(slept) = clock.slept() {
            detector.observe(slept);
        }
        Self {
            clock,
            detector,
            heads: BTreeMap::new(),
            off: BTreeSet::new(),
            abandoned: BTreeMap::new(),
            timer,
        }
    }

    /// How long the machine slept since the last look, if it did.
    fn look(&mut self) -> Option<Duration> {
        let slept = self.clock.slept()?;
        self.detector.observe(slept)
    }

    /// Whether a flip of `head` pending now may have been pending across a suspend: the head
    /// is on its way back from one, or the machine slept since the last look (an event of
    /// the iteration whose end sees the wake).
    pub(super) fn across_a_suspend(&self, head: HeadId) -> bool {
        self.heads.contains_key(&head)
            || self
                .clock
                .slept()
                .is_some_and(|slept| self.detector.sees_a_wake(slept))
    }

    /// Whether `head`, powered on now, was off as the machine woke last; it no longer is.
    pub(super) fn was_off_at_the_wake(&mut self, head: HeadId) -> bool {
        self.off.remove(&head)
    }

    /// When the next step of a way back is due.
    fn deadline(&self) -> Option<MonoTime> {
        self.heads.values().map(HeadWake::deadline).min()
    }

    /// Whether a head is on its way back from a suspend.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn is_waking(&self) -> bool {
        !self.heads.is_empty()
    }
}

/// Whether a head was driven again.
enum Driving {
    Driven,
    /// Not yet: a flip is pending, or a color switch holds the head.
    NotYet,
    /// Not by the way back: the session is paused or stopping, or the head is off.
    LeftAlone,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// After each iteration: whether the machine woke from a suspend since the last look.
    pub(super) fn look_for_wake(&mut self) {
        let Some(slept) = self.suspend.look() else {
            return;
        };
        tracing::info!(
            slept_ms = u64::try_from(slept.as_millis()).unwrap_or(u64::MAX),
            "woke from a suspend"
        );
        // The simulation jumps at its next advance (ADR-006 decision 5).
        self.runtime.state_mut().animations_woke();
        // logind may not have told of the sleep.
        let state = self.runtime.state_mut();
        state.end_capture(CaptureEnd::Interrupted);
        input::forget_contacts(state);
        if self.stop.is_stopping() {
            return;
        }
        self.runtime.state_mut().sleep_is_over("the time slept");
        let now = self.runtime.now();
        self.suspend.off.clear();
        for head in self.heads.ids() {
            let Some((pacing, _, h)) = self.heads.pacing_of(head) else {
                continue;
            };
            if h.power != HeadPower::On {
                self.suspend.off.insert(head);
            }
            h.recent.reset_timing(now);
            let flip_pending = h.output.presenter_mut().flip_pending();
            let refresh = refresh_interval(h.output.output());
            self.suspend
                .heads
                .insert(head, HeadWake::new(flip_pending, refresh, now));
            let decision = pacing.woke(&mut h.clock, now);
            self.apply(head, decision);
        }
        self.follow_wakes();
        // Monitors may have come or gone while the machine slept (O4's hotplug; while the
        // session is paused, its activation reads the connectors).
        if self.session.is_active() {
            self.scan_heads();
        }
    }

    /// The ways back's timer fired.
    pub(super) fn on_wake_timer(&mut self) {
        self.suspend.timer.fired();
        self.follow_wakes();
    }

    /// The vblank of `head` with the monotonic `stamp` is the late event of a flip abandoned
    /// after a wake: it is ignored. A later vblank, or one without a stamp, ends the watch.
    pub(super) fn stale_after_wake(&mut self, head: HeadId, stamp: Option<MonoTime>) -> bool {
        let Some(&abandoned) = self.suspend.abandoned.get(&head) else {
            return false;
        };
        if stamp.is_some_and(|t| t < abandoned) {
            tracing::debug!(
                head = head.0,
                "the late event of a flip abandoned after a wake"
            );
            return true;
        }
        self.suspend.abandoned.remove(&head);
        false
    }

    /// The pending flip of `head` happened: a head waiting for it after a wake goes on.
    pub(super) fn flipped_after_wake(&mut self, head: HeadId) {
        let now = self.runtime.now();
        if let Some(wake) = self.suspend.heads.get_mut(&head) {
            wake.flipped(now);
            self.follow_wakes();
        }
    }

    /// `head`, off as the machine woke, was powered on, which drives it in full: its way back
    /// starts at the read-back. One on its way back already (its flip pending across the
    /// suspend) goes on.
    pub(super) fn follow_lit_head(&mut self, head: HeadId) {
        let Some(h) = self.heads.get(head) else {
            return;
        };
        let wake = HeadWake::powered_on(refresh_interval(h.output.output()), self.runtime.now());
        self.suspend.heads.entry(head).or_insert(wake);
        let deadline = self.suspend.deadline();
        self.arm(|app| &mut app.suspend.timer, deadline);
    }

    /// Carries out the steps of the heads' ways back that are due, and arms the timer for
    /// the next. A head that went is forgotten.
    fn follow_wakes(&mut self) {
        if self.stop.is_stopping() {
            self.suspend.heads.clear();
        }
        let now = self.runtime.now();
        let heads: Vec<HeadId> = self.suspend.heads.keys().copied().collect();
        for head in heads {
            let Some(mut wake) = self.suspend.heads.remove(&head) else {
                continue;
            };
            if self.step_wake(head, &mut wake, now) {
                self.suspend.heads.insert(head, wake);
            }
        }
        let deadline = self.suspend.deadline();
        self.arm(|app| &mut app.suspend.timer, deadline);
    }

    /// Carries out the steps of `head`'s way back due at `now`; whether it goes on.
    fn step_wake(&mut self, head: HeadId, wake: &mut HeadWake, now: MonoTime) -> bool {
        while let Some(step) = wake.due(now) {
            if self.heads.get(head).is_none() {
                return false;
            }
            match step {
                WakeStep::AbandonFlip => self.abandon_flip(head),
                WakeStep::Drive => match self.drive_again(head) {
                    Driving::Driven => {}
                    Driving::NotYet => wake.not_driven(now),
                    Driving::LeftAlone => return false,
                },
                WakeStep::ReadBack => {
                    let Some(back) = self.read_back(head) else {
                        return false;
                    };
                    let Some(h) = self.heads.get(head) else {
                        return false;
                    };
                    match wake.read_back(is_back(&back), now) {
                        Verdict::Back { retries } => {
                            tracing::info!(connector = %h.name, retries, "the head is back from the suspend");
                            return false;
                        }
                        Verdict::Retry { retry, at } => tracing::warn!(
                            connector = %h.name,
                            link_good = ?back.link_good,
                            mode = ?back.mode,
                            retry,
                            in_ms = u64::try_from(at.saturating_duration_since(now).as_millis())
                                .unwrap_or(u64::MAX),
                            "the head is not back from the suspend; driving it again"
                        ),
                        Verdict::GaveUp => {
                            tracing::warn!(
                                connector = %h.name,
                                link_good = ?back.link_good,
                                mode = ?back.mode,
                                "the head did not come back from the suspend; leaving it as it is"
                            );
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// The flip pending across the suspend did not come in time: it is given up as if it
    /// had come without being shown (see the module documentation).
    fn abandon_flip(&mut self, head: HeadId) {
        let now = self.runtime.now();
        let Some(h) = self.heads.get_mut(head) else {
            return;
        };
        let again = h.output.presenter().shows_again();
        let frame = match h.output.presenter_mut().abandon_flip() {
            Ok(Some(frame)) => frame,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(%e, connector = %h.name, "the flip pending across the suspend cannot be abandoned");
                return;
            }
        };
        if again.is_none() {
            h.planes.flip_abandoned();
        }
        tracing::warn!(
            connector = %h.name,
            frame = frame.frame.id.0,
            "the flip pending across the suspend did not complete; abandoning it"
        );
        self.suspend.abandoned.insert(head, now);
        // Also across a pause: the device's order keeps a flip pending until it is told.
        self.kms_order.flip_done(h.crtc);
        let id = h.id;
        match again {
            Some(ShownAgain::Repeat) => self.vrr_present_failed(head),
            Some(ShownAgain::Ramp) => {}
            None => self.runtime.state_mut().frame_discarded(id, frame.frame.id),
        }
        let Some(h) = self.heads.get_mut(head) else {
            return;
        };
        // The pacing's flip is done, shown or not: what waited for it goes on.
        let decision = h.clock.handle(ClockEvent::FrameDone, now);
        let held = h.hdr.held();
        self.apply(head, decision);
        if held {
            let driven = self.drive(head, |hdr, t| hdr.flipped(t));
            self.carry_out(head, driven);
        }
        self.turn_off_at_flip(head);
        self.run_kms_order();
        self.step_vrr(head);
    }

    /// Drives `head` again (see the module documentation).
    fn drive_again(&mut self, head: HeadId) -> Driving {
        if !self.session.is_active() || self.stop.is_stopping() {
            return Driving::LeftAlone;
        }
        let Some(h) = self.heads.get_mut(head) else {
            return Driving::LeftAlone;
        };
        if h.power != HeadPower::On {
            return Driving::LeftAlone;
        }
        if h.output.presenter_mut().flip_pending() || h.hdr.held() {
            return Driving::NotYet;
        }
        let (connector, desired) = (h.connector, *h.hdr.desired().connector());
        let kms = &mut self.kms;
        let written = h
            .output
            .presenter_mut()
            .when_idle(|| (**kms).on(connector).apply(&desired));
        if let Ok(Err(e)) = written {
            tracing::warn!(%e, connector = %h.name, "the head's color cannot be written after the suspend");
        }
        if let Err(e) = h.output.presenter_mut().resume() {
            tracing::warn!(%e, connector = %h.name, "the head's CRTC cannot be read back after the suspend");
        }
        h.output.invalidate_render_state(InvalidateReason::Woke);
        let now = self.runtime.now();
        let decision = h.clock.handle(ClockEvent::Damage, now);
        self.apply(head, decision);
        Driving::Driven
    }

    /// What KMS shows of `head` now (nothing it cannot read); `None` once the session is
    /// paused or stopping, or the head went or was powered off (the way back ends).
    fn read_back(&self, head: HeadId) -> Option<HeadState> {
        if !self.session.is_active() || self.stop.is_stopping() {
            return None;
        }
        let h = self.heads.get(head).filter(|h| h.power == HeadPower::On)?;
        let state = self
            .kms
            .head_state(h.connector, h.crtc)
            .unwrap_or_else(|e| {
                tracing::warn!(%e, connector = %h.name, "what KMS shows of the head cannot be read");
                HeadState {
                    link_good: None,
                    mode: None,
                }
            });
        Some(state)
    }
}

/// Whether `state` shows a head back from a suspend: a link that is not bad, and a CRTC
/// with a mode.
fn is_back(state: &HeadState) -> bool {
    state.link_good != Some(false) && state.mode.is_some()
}
