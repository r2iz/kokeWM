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
use crate::vrr_limiter::signed_diff_ns;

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

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Damage {
    Cursor,
    Scene,
}

/// The vblank frame clock of one output.
#[derive(Debug)]
pub struct VblankClock {
    refresh: Duration,
    limits: FlipLimits,
    /// When the pending flip was queued.
    flip_pending_since: Option<MonoTime>,
    damage: Option<Damage>,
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
    /// Optional minimum interval between fresh renders while VRR is applied (opt-in VRR
    /// limiter or stability clamp).
    min_frame_interval: Option<Duration>,
    /// Timestamp of the latest fresh frame submitted (never overwritten by software repeats).
    last_fresh_anchor: Option<MonoTime>,
    /// Scheduled deadline while a fresh render is held by `min_frame_interval`.
    limiter_hold_at: Option<MonoTime>,
    /// Set once when a fresh render enters a new limiter hold deadline.
    limiter_hold_entered: bool,
    /// Measured wakeup error (`actual - scheduled`, in ns) captured when a held render
    /// releases.
    limiter_deadline_error_ns: Option<i64>,
    /// Scheduled deadline for an opt-in software LFC repeat flip while idle of fresh damage.
    repeat_at: Option<MonoTime>,
    /// Set once when `repeat_at` fires cleanly with no fresh work or pending flip.
    repeat_due: bool,
    /// Whether the currently pending flip is a software LFC repeat rather than a fresh frame.
    pending_is_repeat: bool,
}

impl VblankClock {
    /// A clock for an output that refreshes every `refresh`; it starts with a full frame to
    /// draw.
    pub fn new(refresh: Duration, limits: FlipLimits) -> Self {
        Self {
            refresh: refresh.max(MIN_REFRESH),
            limits,
            flip_pending_since: None,
            damage: Some(Damage::Scene),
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
            min_frame_interval: None,
            last_fresh_anchor: None,
            limiter_hold_at: None,
            limiter_hold_entered: false,
            limiter_deadline_error_ns: None,
            repeat_at: None,
            repeat_due: false,
            pending_is_repeat: false,
        }
    }

    /// VRR is applied to the output, at `variable` (its shortest interval at least
    /// [`MIN_REFRESH`]), or not (`None`): the targets from now on follow it. True if a
    /// waiting cursor, limiter hold, or software repeat changed: the caller has the clock
    /// decide again ([`ClockEvent::Poll`]). A cursor no longer throttled is damage then.
    pub fn set_variable(&mut self, variable: Option<VariableRefresh>) -> bool {
        let variable = variable.map(|v| VariableRefresh {
            shortest: v.shortest.max(MIN_REFRESH),
            ..v
        });
        if variable == self.variable {
            return false;
        }
        let was_variable = self.variable.is_some();
        self.variable = variable;
        let mut changed = false;
        if self.variable.is_none() && was_variable {
            self.last_fresh_anchor = None;
            if self.limiter_hold_at.take().is_some() {
                changed = true;
            }
            if self.repeat_at.take().is_some() || std::mem::take(&mut self.repeat_due) {
                changed = true;
            }
        }
        if self.cursor_since.is_some() {
            if self.cursor_wait().is_none() {
                self.cursor_since = None;
                self.damage.get_or_insert(Damage::Cursor);
            }
            changed = true;
        }
        changed
    }

    /// Sets the opt-in minimum interval between fresh renders while VRR is applied (from a
    /// VRR-aware FPS limiter or flicker-mitigation clamp). `None` disables holding. Returns
    /// `true` if a held render's deadline changed and the caller should poll.
    pub fn set_min_frame_interval(&mut self, interval: Option<Duration>) -> bool {
        let interval = interval.filter(|d| !d.is_zero());
        if self.min_frame_interval == interval {
            return false;
        }
        self.min_frame_interval = interval;
        let held = self.limiter_hold_at.take().is_some();
        if interval.is_none() {
            return held;
        }
        self.damage == Some(Damage::Scene) && self.variable.is_some()
    }

    /// Arms or cancels the deadline for an opt-in software LFC repeat flip. Ignored while
    /// VRR is not applied, fresh damage is pending, paused, held, or retrying. Returns `true`
    /// if the armed deadline changed.
    pub fn set_repeat_deadline(&mut self, deadline: Option<MonoTime>) -> bool {
        let effective = if self.variable.is_none()
            || self.has_redraw()
            || self.paused
            || self.held
            || self.retry_at.is_some()
        {
            None
        } else {
            deadline
        };
        if self.repeat_due && effective.is_some() {
            return false;
        }
        if effective.is_none() {
            self.repeat_due = false;
        }
        if self.repeat_at == effective {
            return false;
        }
        self.repeat_at = effective;
        true
    }

    /// Let the capped scene's flip answer an ordinary callback. If submission fails
    /// or the frame is unchanged, the fallback still wakes one refresh after release.
    pub fn request_scene_callback(&mut self, now: MonoTime) -> ClockActions {
        if let Some(at) = self
            .limiter_hold_at
            .and_then(|at| at.checked_add(self.refresh))
        {
            self.request_frame_by(now, at)
        } else {
            self.handle(ClockEvent::FrameRequested, now)
        }
    }

    /// Wake at a known callback or commit deadline while idle. A new callback or
    /// queued flip can still answer sooner, without polling each refresh.
    pub fn request_frame_by(&mut self, now: MonoTime, deadline: MonoTime) -> ClockActions {
        if !self.paused
            && (self.flip_pending_since.is_none() || self.pending_is_repeat)
            && deadline > now
        {
            self.callbacks_waiting = true;
            self.callback_at = Some(self.callback_at.map_or(deadline, |at| at.min(deadline)));
            self.handle(ClockEvent::Poll, now)
        } else {
            self.handle(ClockEvent::FrameRequested, now)
        }
    }

    /// Whether the current VRR policy limits fresh scenes on this output.
    pub fn limits_scene(&self) -> bool {
        self.variable.is_some() && self.min_frame_interval.is_some()
    }

    /// Request an unthrottled cursor redraw without turning it into scene damage.
    pub fn redraw_cursor_now(&mut self, now: MonoTime) -> ClockActions {
        self.damage.get_or_insert(Damage::Cursor);
        self.cursor_since = None;
        self.handle(ClockEvent::Poll, now)
    }

    /// Whether a fresh render is currently deferred to a limiter deadline.
    pub fn is_limiter_holding(&self) -> bool {
        self.limiter_hold_at.is_some()
    }

    /// Timestamp of the latest fresh frame submitted (never overwritten by software repeats).
    pub fn last_fresh_anchor(&self) -> Option<MonoTime> {
        self.last_fresh_anchor
    }

    /// Whether a repeat can be consumed on the current turn.
    pub fn repeat_due(&self) -> bool {
        self.repeat_due
    }

    /// Forget timing constraints tied to the previous scene.
    pub fn reset_scene(&mut self) -> bool {
        self.last_fresh_anchor = None;
        let changed = self.set_repeat_deadline(None);
        self.limiter_hold_at.take().is_some() || changed
    }

    /// Returns `true` once when a scheduled software LFC repeat deadline fired with no fresh
    /// work pending.
    pub fn take_repeat_due(&mut self) -> bool {
        std::mem::take(&mut self.repeat_due)
    }

    /// Returns `true` once when a fresh render enters a new limiter hold deadline.
    pub fn take_limiter_hold_entered(&mut self) -> bool {
        std::mem::take(&mut self.limiter_hold_entered)
    }

    /// Returns the measured limiter deadline error (`actual - scheduled`, in nanoseconds)
    /// once after a held render releases.
    pub fn take_limiter_deadline_error(&mut self) -> Option<i64> {
        self.limiter_deadline_error_ns.take()
    }

    /// Settle a render. Only a queued scene with a present-return timestamp advances
    /// the fresh cadence. Cursor and modeset-only frames carry no scene timestamp.
    pub fn handle_presentation(
        &mut self,
        outcome: PresentOutcome,
        scene_submit: Option<MonoTime>,
        now: MonoTime,
    ) -> ClockActions {
        let (answered, alarm) = self.catch_up(ClockEvent::Presented(outcome), now);
        self.presented(outcome, now);
        if outcome == PresentOutcome::Queued
            && let Some(submit) = scene_submit
        {
            self.last_fresh_anchor = Some(submit);
        }
        self.decide(now, answered, alarm)
    }

    /// Reports the outcome of presenting a software LFC repeat flip at `now`.
    /// A queued repeat flip is watched by the flip alarm without clearing fresh damage or
    /// claiming client frame callbacks. A refusal never counts as a failed scene present.
    pub fn handle_repeat_presented(
        &mut self,
        outcome: PresentOutcome,
        now: MonoTime,
    ) -> ClockActions {
        let (answered, alarm) = self.catch_up(ClockEvent::Poll, now);
        self.repeat_at = None;
        self.repeat_due = false;
        if outcome == PresentOutcome::Queued {
            debug_assert!(
                self.flip_pending_since.is_none(),
                "a repeat frame was queued while a flip is pending"
            );
            let callback_at = self.callback_at;
            self.pending_is_repeat = true;
            self.watch_flip(now);
            self.callback_at = callback_at;
        }
        self.decide(now, answered, alarm)
    }

    /// Record a known presentation time and complete its flip in one pacing decision.
    /// A due callback or watchdog alarm must be delivered with the final timer.
    pub fn complete_flip(&mut self, at: MonoTime, now: MonoTime) -> ClockActions {
        self.targets.shown(at);
        self.handle(ClockEvent::FrameDone, now)
    }

    /// Completes a pending software LFC repeat flip at `now`.
    /// Unlike [`ClockEvent::FrameDone`], this never duplicates client frame callbacks and
    /// never advances [`Self::last_fresh_anchor`]; any fresh damage that arrived meanwhile
    /// renders immediately (subject to limiter policy).
    pub fn handle_repeat_frame_done(&mut self, now: MonoTime) -> ClockActions {
        self.handle(ClockEvent::FrameDone, now)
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

    /// Since when a flip is pending, if one is.
    pub fn flip_pending_since(&self) -> Option<MonoTime> {
        self.flip_pending_since
    }

    /// Pending redraw, including a throttled cursor. Callbacks alone need no draw.
    pub fn has_redraw(&self) -> bool {
        self.damage.is_some() || self.cursor_since.is_some()
    }

    /// Whether there is anything left to render or answer.
    pub fn has_work(&self) -> bool {
        self.has_redraw() || self.callbacks_waiting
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
            self.damage.get_or_insert(Damage::Cursor);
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
            self.damage.get_or_insert(Damage::Cursor);
        }
    }

    /// Presents that failed in a row since the last queued or unchanged one, pause or
    /// resume.
    pub fn consecutive_failures(&self) -> u32 {
        self.failures
    }

    /// A render ended as `outcome`.
    fn presented(&mut self, outcome: PresentOutcome, now: MonoTime) {
        self.repeat_at = None;
        self.repeat_due = false;
        match outcome {
            PresentOutcome::Queued => {
                debug_assert!(
                    self.flip_pending_since.is_none(),
                    "a frame was queued while a flip is pending"
                );
                self.succeeded();
                self.pending_is_repeat = false;
                self.watch_flip(now);
                // The frame shows the cursor where it is now.
                self.cursor_since = None;
            }
            PresentOutcome::Unchanged { .. } => self.succeeded(),
            // With one flip pending at most a buffer is always free (the TTY ends the
            // session if none is); a report of none backs off as a failure would.
            PresentOutcome::Failed | PresentOutcome::Exhausted => {
                self.record_failure(now);
            }
        }
    }

    fn record_failure(&mut self, now: MonoTime) {
        self.limiter_hold_at = None;
        self.failures = self.failures.saturating_add(1);
        let doublings = self.failures.saturating_sub(1).min(16);
        let delay = FIRST_RETRY.saturating_mul(1 << doublings).min(MAX_RETRY);
        self.retry_at = now.checked_add(delay);
    }

    /// The session was paused. A pending flip stays watched: the timer is its next deadline,
    /// which may already have passed.
    fn pause(&mut self) -> ClockActions {
        self.paused = true;
        self.forget_failures();
        self.callback_at = None;
        // The resume redraws in full.
        self.cursor_since = None;
        self.limiter_hold_at = None;
        self.repeat_at = None;
        self.repeat_due = false;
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
        self.last_fresh_anchor = None;
        self.limiter_hold_at = None;
        self.repeat_at = None;
        self.repeat_due = false;
        self.forget_failures();
        self.damage = Some(Damage::Scene);
        if !flip_pending {
            self.flip_pending_since = None;
            self.pending_is_repeat = false;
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
        self.damage = None;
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

    /// Earliest time the next fresh render may start under the opt-in VRR limiter/clamp.
    fn limiter_release_at(&self) -> Option<MonoTime> {
        if self.damage != Some(Damage::Scene) {
            return None;
        }
        self.variable?;
        let interval = self.min_frame_interval?;
        let anchor = self.last_fresh_anchor?;
        anchor.checked_add(interval)
    }

    fn decide(
        &mut self,
        now: MonoTime,
        send_client_frames: bool,
        alarm: Option<FlipAlarm>,
    ) -> ClockActions {
        let flip_pending = self.flip_pending_since.is_some();
        if self.callbacks_waiting
            && (!flip_pending || self.pending_is_repeat)
            && !self.paused
            && self.callback_at.is_none()
        {
            self.callback_at = now.checked_add(self.refresh);
        }
        self.release_cursor(now);
        let eligible = self.damage.is_some()
            && !flip_pending
            && !self.paused
            && !self.held
            && self.retry_at.is_none();
        let render = if eligible {
            match self.limiter_release_at() {
                Some(release) if now < release => {
                    if self.limiter_hold_at != Some(release) {
                        self.limiter_hold_at = Some(release);
                        self.limiter_hold_entered = true;
                    }
                    None
                }
                _ => {
                    if let Some(scheduled) = self.limiter_hold_at.take() {
                        self.limiter_deadline_error_ns = Some(signed_diff_ns(now, scheduled));
                    }
                    Some(self.targets.next(now, self.pace()))
                }
            }
        } else {
            if self.damage.is_none() || self.paused || self.held || self.variable.is_none() {
                self.limiter_hold_at = None;
            }
            None
        };

        // Software LFC repeat deadline only runs while VRR is applied, idle of fresh damage,
        // and no flip/pause/hold/retry blocks presentation.
        if self.has_redraw()
            || self.paused
            || self.held
            || self.retry_at.is_some()
            || self.variable.is_none()
        {
            self.repeat_at = None;
            self.repeat_due = false;
        } else if !flip_pending && self.repeat_at.is_some_and(|at| now >= at) {
            self.repeat_at = None;
            self.repeat_due = true;
        }

        // A pending flip's end looks at both again.
        let limiter_timer = (!flip_pending).then_some(self.limiter_hold_at).flatten();
        let repeat_timer = (!flip_pending).then_some(self.repeat_at).flatten();
        let timer = [
            self.flip_deadline(),
            self.retry_at,
            self.callback_at,
            self.cursor_due(),
            limiter_timer,
            repeat_timer,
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
            ClockEvent::Presented(outcome) => {
                return self.handle_presentation(outcome, Some(now), now);
            }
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
            ClockEvent::Damage => {
                self.damage = Some(Damage::Scene);
                self.repeat_at = None;
                self.repeat_due = false;
            }
            ClockEvent::CursorMoved => self.cursor_moved(now),
            ClockEvent::Presented(_) => unreachable!(),
            ClockEvent::FrameDone => {
                self.flip_pending_since = None;
                let was_repeat = std::mem::take(&mut self.pending_is_repeat);
                if !was_repeat {
                    answered = !self.paused;
                    if answered {
                        self.answer_callbacks();
                    }
                }
            }
            ClockEvent::Resume { flip_pending } => self.resume(flip_pending, now),
            ClockEvent::Hold => {
                self.last_fresh_anchor = None;
                self.held = true;
                self.limiter_hold_at = None;
                self.repeat_at = None;
                self.repeat_due = false;
            }
            ClockEvent::Release => self.held = false,
            ClockEvent::Shown { at, .. } => {
                self.targets.shown(at);
            }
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
