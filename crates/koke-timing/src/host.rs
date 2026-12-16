// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame pacing on the frame callbacks of the host window of the nested backend.
//!
//! A frame is rendered only when something changed and no host frame callback is
//! outstanding; a configure is answered at once. Frame dones of the host drive kokeWM's
//! clients. While the window is on no host output, commits are throttled to about one per
//! `hidden_interval`; a frame callback outstanding for `starvation` counts as done.
//!
//! A present that failed is retried after a delay that doubles with each consecutive
//! failure, up to `starvation`; the retry counts as a frame done, so clients waiting for
//! frame callbacks are not starved by a failing output.
//!
//! A render targets the first refresh after it on the grid of the host's last presentation
//! ([`ClockEvent::Shown`]) and the refresh the host told with it, 1/60 s while it told none.
//! The presentation moves the targets only: the host's frame dones pace.
//!
//! Decisions that are not driven by a host frame done are reported as [`Diagnostic`]s:
//! visibility changes, work the hidden throttle holds back (once when it arrives) and its
//! release, and the starvation guard and retries counted as frame dones.

use std::time::Duration;

use koke_time::MonoTime;

use crate::FIRST_RETRY;
use crate::clock::{
    BufferlessCommit, ClockActions, ClockEvent, Diagnostic, FrameClock, PresentOutcome,
};
use crate::target::{Pace, Targets};

/// The refresh the targets assume while the host told none: the nested output's (it
/// announces 60 Hz).
const UNKNOWN_HOST_REFRESH: Duration = Duration::from_nanos(16_666_667);

/// The frame clock of the nested backend's host window.
#[derive(Debug)]
pub struct HostFrameClock {
    hidden_interval: Duration,
    starvation: Duration,
    /// Nothing is rendered before the first configure (xdg-shell).
    configured: bool,
    visible: bool,
    damaged: bool,
    /// A configure awaits its answer; renders even while a frame callback is outstanding.
    configure_pending: bool,
    /// Clients await frame callbacks.
    client_frames_requested: bool,
    /// No host buffer is free until one is released.
    exhausted: bool,
    /// When the commit whose frame callback is outstanding was sent.
    awaiting_since: Option<MonoTime>,
    /// When the last commit (with or without a buffer) was sent.
    last_commit: Option<MonoTime>,
    /// After a failed present: nothing is rendered before this time. The timer is set for
    /// it only while there is work to retry; the first event at or after it forgets it.
    retry_at: Option<MonoTime>,
    /// Presents that failed since the last commit or skipped render.
    failures: u32,
    /// The diagnostics of the event being handled.
    diagnostics: Vec<Diagnostic>,
    targets: Targets,
    /// The refresh the host told with its last presentation.
    host_refresh: Option<Duration>,
}

impl HostFrameClock {
    /// A clock that commits about every `hidden_interval` while hidden and treats
    /// `starvation` without a frame done as a frame done.
    pub fn new(hidden_interval: Duration, starvation: Duration) -> Self {
        Self {
            hidden_interval,
            starvation,
            configured: false,
            visible: false,
            damaged: false,
            configure_pending: false,
            client_frames_requested: false,
            exhausted: false,
            awaiting_since: None,
            last_commit: None,
            retry_at: None,
            failures: 0,
            diagnostics: Vec::new(),
            targets: Targets::default(),
            host_refresh: None,
        }
    }

    /// How many presents in a row failed.
    pub fn consecutive_failures(&self) -> u32 {
        self.failures
    }

    /// True while there is work for a frame: damage to draw, or clients waiting for a
    /// frame callback.
    pub fn has_work(&self) -> bool {
        self.damaged || self.client_frames_requested
    }

    /// Something was damaged.
    fn on_damage(&mut self, now: MonoTime) -> ClockActions {
        self.expire_retry(now);
        let new_work = !self.has_work();
        self.damaged = true;
        self.decide_on_work(new_work, now)
    }

    /// A client requested a frame callback.
    fn on_client_frame_request(&mut self, now: MonoTime) -> ClockActions {
        self.expire_retry(now);
        let new_work = !self.has_work();
        self.client_frames_requested = true;
        self.decide_on_work(new_work, now)
    }

    /// A buffer was committed to the host.
    fn on_committed(&mut self, now: MonoTime) {
        self.damaged = false;
        self.configure_pending = false;
        self.succeeded();
        self.sent_commit(now);
    }

    /// A present failed without committing: the pending work stays pending and is retried
    /// from the timer, after a delay that doubles with each consecutive failure (at most
    /// `starvation`).
    fn on_present_failed(&mut self, now: MonoTime) -> ClockActions {
        self.failures = self.failures.saturating_add(1);
        let doublings = self.failures.saturating_sub(1).min(16);
        let delay = FIRST_RETRY
            .saturating_mul(1 << doublings)
            .min(self.starvation);
        self.retry_at = now.checked_add(delay);
        self.decide(now, false, BufferlessCommit::None)
    }

    /// A render found nothing to draw; `pending_ack` is a state-only ack to send without a
    /// buffer. The returned commit without a buffer also requests a host frame callback.
    fn on_render_skipped(&mut self, now: MonoTime, pending_ack: Option<u32>) -> ClockActions {
        self.damaged = false;
        self.configure_pending = false;
        self.succeeded();
        let bufferless = match pending_ack {
            Some(serial) => BufferlessCommit::Ack(serial),
            None if self.client_frames_requested => BufferlessCommit::FrameOnly,
            None => BufferlessCommit::None,
        };
        if bufferless != BufferlessCommit::None {
            self.sent_commit(now);
        }
        self.decide(now, false, bufferless)
    }

    /// The frame callback of the latest commit is done, including unexpected ones.
    fn on_frame_done(&mut self, now: MonoTime) -> ClockActions {
        self.expire_retry(now);
        self.awaiting_since = None;
        self.client_frames_requested = false;
        self.decide(now, true, BufferlessCommit::None)
    }

    /// A configure arrived: render even while waiting for a frame done.
    fn on_configure(&mut self, now: MonoTime) -> ClockActions {
        self.expire_retry(now);
        self.configured = true;
        self.configure_pending = true;
        self.decide(now, false, BufferlessCommit::None)
    }

    /// The host released a buffer.
    fn on_buffer_released(&mut self, now: MonoTime) -> ClockActions {
        self.expire_retry(now);
        self.exhausted = false;
        self.decide(now, false, BufferlessCommit::None)
    }

    /// The window became visible or hidden.
    fn on_visibility(&mut self, visible: bool, now: MonoTime) -> ClockActions {
        self.expire_retry(now);
        if visible != self.visible {
            self.diagnostics
                .push(Diagnostic::VisibilityChanged { visible });
        }
        self.visible = visible;
        self.decide(now, false, BufferlessCommit::None)
    }

    /// The timer fired: hidden throttling, the starvation guard and the retry after a
    /// failed present (both count as a frame done; the retry only while its work is left).
    fn on_timer(&mut self, now: MonoTime) -> ClockActions {
        let retry = self.retry_at.is_some_and(|at| now >= at) && self.has_work_to_retry();
        self.expire_retry(now);
        let starved = self
            .starvation_deadline()
            .is_some_and(|deadline| now >= deadline);
        if retry {
            self.diagnostics.push(Diagnostic::RetriedAsFrameDone {
                failures: self.failures,
            });
        }
        if let Some(since) = self.awaiting_since.filter(|_| starved) {
            self.diagnostics.push(Diagnostic::Starved {
                waited: now.saturating_duration_since(since),
            });
        }
        if retry || starved {
            return self.on_frame_done(now);
        }
        let decision = self.decide(now, false, BufferlessCommit::None);
        if decision.render.is_some() && !self.visible {
            self.diagnostics.push(Diagnostic::ThrottlePassed);
        }
        decision
    }

    /// The decision at `now` without a new event (after a commit or an exhausted
    /// swapchain, or to re-arm the timer).
    fn poll(&mut self, now: MonoTime) -> ClockActions {
        self.decide(now, false, BufferlessCommit::None)
    }

    fn succeeded(&mut self) {
        self.failures = 0;
        self.retry_at = None;
    }

    /// Forgets a retry delay that has passed: a later wakeup is no retry.
    fn expire_retry(&mut self, now: MonoTime) {
        if self.retry_at.is_some_and(|at| now >= at) {
            self.retry_at = None;
        }
    }

    /// What a failed present leaves pending.
    fn has_work_to_retry(&self) -> bool {
        self.damaged || self.client_frames_requested || self.configure_pending
    }

    fn sent_commit(&mut self, now: MonoTime) {
        self.awaiting_since = Some(now);
        self.last_commit = Some(now);
    }

    /// The decision after work arrived; `new_work` if there was none before, so that work
    /// the hidden throttle holds back is reported once per interval, when it arrives.
    fn decide_on_work(&mut self, new_work: bool, now: MonoTime) -> ClockActions {
        let decision = self.decide(now, false, BufferlessCommit::None);
        if let Some(until) = self.throttled_until(now).filter(|_| new_work) {
            self.diagnostics.push(Diagnostic::ThrottleWait {
                wait: until.saturating_duration_since(now),
            });
        }
        decision
    }

    fn decide(
        &mut self,
        now: MonoTime,
        send_client_frames: bool,
        bufferless_commit: BufferlessCommit,
    ) -> ClockActions {
        let throttle = self.throttle_deadline().filter(|&deadline| now < deadline);
        let retrying = self.retry_at.is_some_and(|at| now < at);
        let idle_render = self.has_work() && self.awaiting_since.is_none() && throttle.is_none();
        let render = (self.configured
            && !self.exhausted
            && !retrying
            && (self.configure_pending || idle_render))
            .then(|| {
                let refresh = self.host_refresh.unwrap_or(UNKNOWN_HOST_REFRESH);
                self.targets.next(now, Pace::Fixed(refresh))
            });
        let throttle_timer = self.throttled_until(now);
        // The backoff stays, but an idle clock sets no timer for it.
        let retry_timer = self
            .retry_at
            .filter(|&at| now < at && self.has_work_to_retry());
        let timer = [self.starvation_deadline(), throttle_timer, retry_timer]
            .into_iter()
            .flatten()
            .min();
        ClockActions {
            render,
            send_client_frames,
            bufferless_commit,
            timer,
            ..ClockActions::default()
        }
    }

    /// While hidden, when the work the throttle alone holds back may be drawn.
    fn throttled_until(&self, now: MonoTime) -> Option<MonoTime> {
        self.throttle_deadline()
            .filter(|&deadline| now < deadline)
            .filter(|_| {
                self.configured
                    && !self.exhausted
                    && self.has_work()
                    && self.awaiting_since.is_none()
            })
    }

    fn starvation_deadline(&self) -> Option<MonoTime> {
        self.awaiting_since
            .and_then(|since| since.checked_add(self.starvation))
    }

    /// While hidden, the earliest time of the next commit.
    fn throttle_deadline(&self) -> Option<MonoTime> {
        if self.visible {
            return None;
        }
        self.last_commit
            .and_then(|last| last.checked_add(self.hidden_interval))
    }
}

impl FrameClock for HostFrameClock {
    /// Acts on every event but the session's and the color switch's (`Pause`, `Resume`,
    /// `Hold`, `Release`), which are polls; `Shown` is a poll that moves the targets. A
    /// `Presented(Unchanged { ack })` commits without a buffer when there is an ack to send
    /// or a client waits for a frame.
    fn handle(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions {
        let actions = match ev {
            ClockEvent::Damage | ClockEvent::CursorMoved => self.on_damage(now),
            ClockEvent::FrameRequested => self.on_client_frame_request(now),
            ClockEvent::Presented(PresentOutcome::Queued) => {
                self.on_committed(now);
                self.poll(now)
            }
            ClockEvent::Presented(PresentOutcome::Unchanged { ack }) => {
                self.on_render_skipped(now, ack)
            }
            ClockEvent::Presented(PresentOutcome::Exhausted) => {
                self.exhausted = true;
                self.poll(now)
            }
            ClockEvent::Presented(PresentOutcome::Failed) => self.on_present_failed(now),
            ClockEvent::FrameDone => self.on_frame_done(now),
            ClockEvent::Timer => self.on_timer(now),
            ClockEvent::Configure => self.on_configure(now),
            ClockEvent::Visibility(visible) => self.on_visibility(visible, now),
            ClockEvent::BufferReleased => self.on_buffer_released(now),
            ClockEvent::Shown { at, refresh } => {
                self.targets.shown(at);
                self.host_refresh = refresh.filter(|r| !r.is_zero());
                self.poll(now)
            }
            ClockEvent::Poll
            | ClockEvent::Pause
            | ClockEvent::Resume { .. }
            | ClockEvent::Hold
            | ClockEvent::Release => self.poll(now),
        };
        ClockActions {
            diagnostics: std::mem::take(&mut self.diagnostics),
            ..actions
        }
    }
}
