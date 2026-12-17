// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame pacing on the vblanks of one CRTC; the TTY counterpart of [`HostFrameClock`].
//!
//! [`HostFrameClock`]: crate::HostFrameClock
//!
//! One flip is pending at most: nothing is rendered while a flip is pending or while the
//! session is paused. A vblank that completes the pending flip answers the clients waiting
//! for frame callbacks and renders the damage left. Callbacks that no pending flip will
//! answer (there is no damage, the frame turned out unchanged, or the present failed) are
//! answered one refresh after they started waiting, together with any request that comes
//! once they are due. A failed present is retried after 16 ms, doubling up to 1 s, only
//! while there is damage; a pause and a resume forget the failures. A pending flip is late
//! after `FlipLimits::late` and lost after `FlipLimits::lost`, also while paused (flip
//! events queued before the pause still arrive). While paused nothing is rendered or
//! answered. A resume redraws in full, after the pending flip if there is one. While a color
//! switch holds the output nothing is rendered either (the switch presents its own frames),
//! and the callbacks are answered as usual; its release renders the damage left. A held
//! output's retry delay is taken by the timer (or the release, or a pause) only: the
//! switch's driver presents its frame again when the timer fires past it.
//!
//! A render targets the first vblank after it on the grid of the last vblank seen
//! ([`ClockEvent::Shown`]) and the mode's refresh, or one refresh after it before the first
//! vblank seen and after a resume, which forgets the grid (another desktop or a rebuild may
//! have moved the CRTC's phase).
//!
//! While VRR is applied to the output ([`VblankClock::set_variable`]; m5a-plan 3 の 19,
//! ADR-006's M5a addendum, 8) there is no grid: a frame is seen once it is ready, no sooner
//! than the shortest interval of the range after the frame before, and a render targets the
//! shortest interval after the later of it and the last frame seen. A switch takes no target
//! back. While the output's cursor is throttled ([`VariableRefresh::cursor_wait`]; ADR-028
//! decision 17), a cursor-only update ([`ClockEvent::CursorMoved`]) renders nothing until the
//! content's next frame, which takes the cursor along once queued, or until the wait after
//! the last frame seen (after the update while none was seen; a frame seen meanwhile moves
//! that end on), whichever comes first. While it waits the clock holds the cursor
//! ([`VblankClock::holds_cursor`]: a frame that changes only the cursor is dropped, Smithay's
//! SKIP_CURSOR_ONLY_UPDATES, and leaves it waiting); the frame at the wait's end does not.
//! Without a wait, a cursor-only update is damage.

use std::time::Duration;

use koke_time::MonoTime;

use crate::FIRST_RETRY;
use crate::clock::{ClockActions, ClockEvent, FrameClock, PresentOutcome};
use crate::start::Grid;
use crate::target::{Pace, Targets};

/// The longest delay before retrying a failed present.
const MAX_RETRY: Duration = Duration::from_secs(1);
/// The shortest refresh the clock paces with, so that a callback timer is never due at
/// once.
const MIN_REFRESH: Duration = Duration::from_millis(1);

/// A pending flip that has not completed in time.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FlipAlarm {
    /// Pending for [`FlipLimits::late`] (reported once per flip).
    Late,
    /// Pending for [`FlipLimits::lost`]: the session ends (exit code 4). Reported once.
    Lost,
}

/// When a pending flip is late (WARN) and when it counts as lost (the session ends with
/// exit code 4). The TTY mode uses 1 s and 12 s: longer than i915's 10 s wait for an
/// IN_FENCE.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FlipLimits {
    /// Pending this long, a flip is late.
    pub late: Duration,
    /// Pending this long, a flip is lost.
    pub lost: Duration,
}

/// The variable refresh of an output while VRR is applied to it (m5a-plan 3 の 16 and
/// 3 の 19).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VariableRefresh {
    /// The shortest interval between its frames: the highest rate of its range in its mode
    /// (not zero).
    pub shortest: Duration,
    /// How long after the last frame seen a cursor-only update may wait for the content's
    /// next frame; `None`: it does not wait.
    pub cursor_wait: Option<Duration>,
}

/// The vblank frame clock of one output.
#[derive(Debug)]
pub struct VblankClock {
    refresh: Duration,
    limits: FlipLimits,
    /// When the pending flip was queued.
    flip_pending_since: Option<MonoTime>,
    damage: bool,
    /// Clients await frame callbacks.
    callbacks_waiting: bool,
    paused: bool,
    /// A color switch holds the output.
    held: bool,
    /// Presents that failed since the last queued or unchanged one, pause or resume.
    failures: u32,
    /// After a failed present: nothing is rendered before this time. The first event at or
    /// after it forgets it; while held, only the timer or the release does (a pause and a
    /// resume forget it at any time).
    retry_at: Option<MonoTime>,
    /// When the waiting callbacks are answered; only while no flip is pending (its vblank
    /// answers them) and the session is active.
    callback_at: Option<MonoTime>,
    late_reported: bool,
    lost_reported: bool,
    targets: Targets,
    /// VRR applied: the variable refresh the clock paces with.
    variable: Option<VariableRefresh>,
    /// A cursor-only update waits for the content's next frame, since this time; only while
    /// the cursor is throttled.
    cursor_since: Option<MonoTime>,
}

impl VblankClock {
    /// A clock for an output that refreshes every `refresh`; it starts with a full frame to
    /// draw.
    pub fn new(refresh: Duration, limits: FlipLimits) -> Self {
        Self {
            refresh: refresh.max(MIN_REFRESH),
            limits,
            flip_pending_since: None,
            damage: true,
            callbacks_waiting: false,
            paused: false,
            held: false,
            failures: 0,
            retry_at: None,
            callback_at: None,
            late_reported: false,
            lost_reported: false,
            targets: Targets::default(),
            variable: None,
            cursor_since: None,
        }
    }

    /// VRR is applied to the output, at `variable` (its shortest interval at least
    /// [`MIN_REFRESH`]), or not (`None`): the targets from now on follow it. True if a
    /// cursor-only update waits, whose wait this changed: the caller has the clock decide
    /// again ([`ClockEvent::Poll`]). A cursor no longer throttled is damage then.
    pub fn set_variable(&mut self, variable: Option<VariableRefresh>) -> bool {
        let variable = variable.map(|v| VariableRefresh {
            shortest: v.shortest.max(MIN_REFRESH),
            ..v
        });
        if variable == self.variable {
            return false;
        }
        self.variable = variable;
        if self.cursor_since.is_none() {
            return false;
        }
        if self.cursor_wait().is_none() {
            self.cursor_since = None;
            self.damage = true;
        }
        true
    }

    /// Wake at a known callback or commit deadline while idle. A new callback or
    /// queued flip can still answer sooner, without polling each refresh.
    pub fn request_frame_by(&mut self, now: MonoTime, deadline: MonoTime) -> ClockActions {
        if !self.paused && self.flip_pending_since.is_none() && deadline > now {
            self.callbacks_waiting = true;
            self.callback_at = Some(self.callback_at.map_or(deadline, |at| at.min(deadline)));
            self.handle(ClockEvent::Poll, now)
        } else {
            self.handle(ClockEvent::FrameRequested, now)
        }
    }

    /// When the output's frames can be seen: from the last frame seen, at the mode's refresh,
    /// or, while VRR is applied, no closer than its shortest interval.
    pub fn grid(&self) -> Grid {
        let shown = self.targets.last_shown();
        match self.variable {
            Some(v) => Grid::Variable {
                shown,
                shortest: v.shortest,
            },
            None => Grid::Fixed {
                shown,
                refresh: self.refresh,
            },
        }
    }

    /// The target a render decided at `now` would carry (none is decided): when the frame
    /// after now is expected to be seen.
    pub fn next_target(&self, now: MonoTime) -> MonoTime {
        self.targets.peek(now, self.pace())
    }

    /// Whether a cursor-only update waits for the content's next frame: a frame that changes
    /// only the cursor is to be dropped (Smithay's SKIP_CURSOR_ONLY_UPDATES).
    pub fn holds_cursor(&self) -> bool {
        self.cursor_since.is_some()
    }

    /// Whether a color switch holds the output.
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Whether a failed present waits for its retry delay: nothing is rendered before it
    /// passes. A held output's own frames (a color switch's) are retried by their driver once
    /// it passed: the delay stays the timer until a [`ClockEvent::Timer`] at or after it.
    pub fn retrying(&self) -> bool {
        self.retry_at.is_some()
    }

    /// Whether there is anything left to render or answer.
    pub fn has_work(&self) -> bool {
        self.damage || self.callbacks_waiting || self.cursor_since.is_some()
    }

    /// How frames are seen: at the mode's refresh, or at VRR's.
    fn pace(&self) -> Pace {
        match self.variable {
            Some(v) => Pace::Variable(v.shortest),
            None => Pace::Fixed(self.refresh),
        }
    }

    /// How long a cursor-only update may wait, while the cursor is throttled.
    fn cursor_wait(&self) -> Option<Duration> {
        self.variable.and_then(|v| v.cursor_wait)
    }

    /// A cursor-only update at `now`: it waits while the cursor is throttled, else it is
    /// damage.
    fn cursor_moved(&mut self, now: MonoTime) {
        if self.cursor_wait().is_some() {
            self.cursor_since.get_or_insert(now);
        } else {
            self.damage = true;
        }
    }

    /// When the waiting cursor-only update is drawn without the content: the wait after the
    /// last frame seen (after the update, while none is known).
    fn cursor_due(&self) -> Option<MonoTime> {
        let since = self.cursor_since?;
        let base = self.targets.last_shown().unwrap_or(since);
        Some(base.checked_add(self.cursor_wait()?).unwrap_or(base))
    }

    /// A waiting cursor-only update whose wait ended by `now` is damage: the frame that
    /// draws it shows it.
    fn release_cursor(&mut self, now: MonoTime) {
        if self.cursor_due().is_some_and(|due| now >= due) {
            self.cursor_since = None;
            self.damage = true;
        }
    }

    /// Presents that failed in a row since the last queued or unchanged one, pause or
    /// resume.
    pub fn consecutive_failures(&self) -> u32 {
        self.failures
    }

    /// A render ended as `outcome`.
    fn presented(&mut self, outcome: PresentOutcome, now: MonoTime) {
        match outcome {
            PresentOutcome::Queued => {
                debug_assert!(
                    self.flip_pending_since.is_none(),
                    "a frame was queued while a flip is pending"
                );
                self.succeeded();
                self.watch_flip(now);
                // The frame shows the cursor where it is now.
                self.cursor_since = None;
            }
            PresentOutcome::Unchanged { .. } => self.succeeded(),
            // With one flip pending at most a buffer is always free (the TTY ends the
            // session if none is); a report of none backs off as a failure would.
            PresentOutcome::Failed | PresentOutcome::Exhausted => {
                self.failures = self.failures.saturating_add(1);
                let doublings = self.failures.saturating_sub(1).min(16);
                let delay = FIRST_RETRY.saturating_mul(1 << doublings).min(MAX_RETRY);
                self.retry_at = now.checked_add(delay);
            }
        }
    }

    /// The session was paused. A pending flip stays watched: the timer is its next deadline,
    /// which may already have passed.
    fn pause(&mut self) -> ClockActions {
        self.paused = true;
        self.forget_failures();
        self.callback_at = None;
        // The resume redraws in full.
        self.cursor_since = None;
        ClockActions {
            timer: self.flip_deadline(),
            ..ClockActions::default()
        }
    }

    /// The session is active again; `flip_pending` if a flip queued before the pause has
    /// not completed yet.
    fn resume(&mut self, flip_pending: bool, now: MonoTime) {
        self.paused = false;
        self.targets.forget_phase();
        self.forget_failures();
        self.damage = true;
        if !flip_pending {
            self.flip_pending_since = None;
        } else if self.flip_pending_since.is_none() {
            self.watch_flip(now);
        }
    }

    /// What is due at `now` before `ev` itself: a passed retry delay is forgotten (while
    /// held, by the timer or the release only), callbacks due are answered (whether they
    /// were), and an overdue flip is reported.
    fn catch_up(&mut self, ev: ClockEvent, now: MonoTime) -> (bool, Option<FlipAlarm>) {
        let takes_retry = !self.held || matches!(ev, ClockEvent::Timer | ClockEvent::Release);
        if takes_retry && self.retry_at.is_some_and(|at| now >= at) {
            self.retry_at = None;
        }
        let answered = !self.paused && self.callback_at.is_some_and(|at| now >= at);
        if answered {
            self.answer_callbacks();
        }
        (answered, self.overdue_flip(now))
    }

    /// The alarm a pending flip raises at `now`, once each.
    fn overdue_flip(&mut self, now: MonoTime) -> Option<FlipAlarm> {
        let since = self.flip_pending_since?;
        let passed = |limit| since.checked_add(limit).is_some_and(|at| now >= at);
        if !self.lost_reported && passed(self.limits.lost) {
            self.lost_reported = true;
            self.late_reported = true;
            return Some(FlipAlarm::Lost);
        }
        if !self.late_reported && passed(self.limits.late) {
            self.late_reported = true;
            return Some(FlipAlarm::Late);
        }
        None
    }

    /// A flip is pending from `now`: its limits count from here, and its vblank answers the
    /// callbacks.
    fn watch_flip(&mut self, now: MonoTime) {
        self.flip_pending_since = Some(now);
        self.late_reported = false;
        self.lost_reported = false;
        self.callback_at = None;
    }

    fn answer_callbacks(&mut self) {
        self.callbacks_waiting = false;
        self.callback_at = None;
    }

    fn succeeded(&mut self) {
        self.damage = false;
        self.forget_failures();
    }

    fn forget_failures(&mut self) {
        self.failures = 0;
        self.retry_at = None;
    }

    /// The next limit of the pending flip that has not been reported.
    fn flip_deadline(&self) -> Option<MonoTime> {
        let since = self.flip_pending_since?;
        let limit = if !self.late_reported && self.limits.late < self.limits.lost {
            self.limits.late
        } else if !self.lost_reported {
            self.limits.lost
        } else {
            return None;
        };
        since.checked_add(limit)
    }

    fn decide(
        &mut self,
        now: MonoTime,
        send_client_frames: bool,
        alarm: Option<FlipAlarm>,
    ) -> ClockActions {
        let flip_pending = self.flip_pending_since.is_some();
        if self.callbacks_waiting && !flip_pending && !self.paused && self.callback_at.is_none() {
            self.callback_at = now.checked_add(self.refresh);
        }
        self.release_cursor(now);
        // `catch_up` forgot the retry delays and answered the callbacks due by `now` (a held
        // output keeps a passed delay as its timer until the timer fires); a failed present
        // leaves its damage, so a retry always has work.
        let render =
            (self.damage && !flip_pending && !self.paused && !self.held && self.retry_at.is_none())
                .then(|| self.targets.next(now, self.pace()));
        let timer = [
            self.flip_deadline(),
            self.retry_at,
            self.callback_at,
            self.cursor_due(),
        ]
        .into_iter()
        .flatten()
        .min();
        ClockActions {
            render,
            send_client_frames,
            timer,
            alarm,
            ..ClockActions::default()
        }
    }
}

impl FrameClock for VblankClock {
    /// Acts on every event but the host window's (`Configure`, `Visibility`,
    /// `BufferReleased`), which are polls. `FrameDone` is the vblank that the presenter
    /// recognised as the pending flip's; `Shown` is its time (its refresh is not looked at:
    /// the mode's is), and otherwise a poll.
    fn handle(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions {
        match ev {
            ClockEvent::Pause => return self.pause(),
            // Before the catch-up: the app's answer to callbacks that are due reaches this one.
            ClockEvent::FrameRequested => {
                self.callbacks_waiting = true;
                // A new request need not wait for a distant commit deadline.
                if let Some(at) = &mut self.callback_at
                    && let Some(normal) = now.checked_add(self.refresh)
                {
                    *at = (*at).min(normal);
                }
            }
            _ => {}
        }
        let (mut answered, alarm) = self.catch_up(ev, now);
        match ev {
            ClockEvent::Damage => self.damage = true,
            ClockEvent::CursorMoved => self.cursor_moved(now),
            ClockEvent::Presented(outcome) => self.presented(outcome, now),
            ClockEvent::FrameDone => {
                self.flip_pending_since = None;
                answered = !self.paused;
                if answered {
                    self.answer_callbacks();
                }
            }
            ClockEvent::Resume { flip_pending } => self.resume(flip_pending, now),
            ClockEvent::Hold => self.held = true,
            ClockEvent::Release => self.held = false,
            ClockEvent::Shown { at, .. } => self.targets.shown(at),
            ClockEvent::FrameRequested
            | ClockEvent::Timer
            | ClockEvent::Poll
            | ClockEvent::Configure
            | ClockEvent::Visibility(_)
            | ClockEvent::BufferReleased
            | ClockEvent::Pause => {}
        }
        self.decide(now, answered, alarm)
    }
}
