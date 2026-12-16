// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;

use koke_time::MonoTime;

use crate::vblank::FlipAlarm;

/// A frame clock: decides, event by event, when its output renders, when the frame
/// callbacks of the clients it paces are answered and when the event loop must wake.
///
/// The clocks share one vocabulary. Each documents the events it acts on; the others are a
/// [`ClockEvent::Poll`] to it.
pub trait FrameClock {
    /// Takes `ev`, which happened at `now`, and says what to do now.
    fn handle(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions;
}

/// What happened to a frame clock.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ClockEvent {
    /// Something on the output changed.
    Damage,
    /// The pointer's cursor moved, and nothing else changed (the cursor alone: no drag icon
    /// with it). A clock that does not throttle the cursor takes it as [`ClockEvent::Damage`].
    CursorMoved,
    /// A client waits for the next frame: it asked for a frame callback (or, for the
    /// fallback, waits on a barrier that its tick releases).
    FrameRequested,
    /// A render the clock asked for ended so.
    Presented(PresentOutcome),
    /// The frame in flight completed: the vblank of the pending flip, or the host's frame
    /// done (also an unexpected one).
    FrameDone,
    /// The timer of the latest actions fired.
    Timer,
    /// Nothing happened: the actions at `now`, to re-arm the timer.
    Poll,
    /// The host configured kokeWM's window (host windows): it is answered at once.
    Configure,
    /// kokeWM's window became visible or hidden on the host (host windows).
    Visibility(bool),
    /// The host released a buffer (host windows).
    BufferReleased,
    /// A frame of the output was seen at `at`: the time presentation-time reports for it (a
    /// flip's vblank, the host's presentation). `refresh` is the output's refresh as the
    /// host told it with that frame, if it did (host windows; a zero refresh is none). It
    /// moves the targets of the next renders and nothing else: it neither renders nor
    /// answers, as a [`ClockEvent::Poll`] would not.
    Shown {
        /// When the frame was seen.
        at: MonoTime,
        /// The refresh the host told with it.
        refresh: Option<Duration>,
    },
    /// The session was paused, or the output powered off (vblank clocks). The time is not
    /// looked at: the pause may be dispatched after a deadline, and the timer then fires at
    /// once.
    Pause,
    /// The session is active again, or the output powered on (vblank clocks);
    /// `flip_pending` if a flip queued before the pause has not completed yet.
    Resume {
        /// A flip queued before the pause is still pending.
        flip_pending: bool,
    },
    /// A color switch holds the output (vblank clocks): nothing is rendered until the
    /// release, while frame callbacks are answered as usual. The switch presents its own
    /// frames and reports those it queued with [`ClockEvent::Presented`].
    Hold,
    /// The color switch released the output: the damage left is rendered.
    Release,
}

/// How a render ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    /// A frame was queued (a flip is pending) or committed to the host (its frame callback
    /// is outstanding).
    Queued,
    /// Nothing had changed, so nothing was queued. `ack` is the serial of a state-only
    /// configure of the host window to acknowledge without a buffer (host windows).
    Unchanged {
        /// The state-only configure to acknowledge, if any.
        ack: Option<u32>,
    },
    /// No buffer was free (host windows): nothing is rendered until one is released. A
    /// vblank clock counts it as a failure.
    Exhausted,
    /// The present failed: it is retried after a delay that doubles with each failure in a
    /// row.
    Failed,
}

/// What to do now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockActions {
    /// Render a frame now, which is expected to be seen at this time: its target
    /// presentation time, which is what the time-dependent drawing of the frame samples
    /// (ADR-006). Later than the time of the decision (unless that is the end of time),
    /// never earlier than a target the clock gave before, and at most one refresh after the
    /// later of the decision and the last frame seen (or the earlier target). `None`:
    /// render nothing.
    pub render: Option<MonoTime>,
    /// Answer the frame callbacks of the clients the clock paces.
    pub send_client_frames: bool,
    /// The commit without a buffer to send to the host (host windows).
    pub bufferless_commit: BufferlessCommit,
    /// When to send [`ClockEvent::Timer`] next; `None` cancels the timer. Never due already,
    /// except after [`ClockEvent::Pause`].
    pub timer: Option<MonoTime>,
    /// A pending flip is overdue (vblank clocks).
    pub alarm: Option<FlipAlarm>,
    /// What the log should tell; nothing to act on.
    pub diagnostics: Vec<Diagnostic>,
}

/// A commit without a buffer: none, a frame callback request only, or also the ack of a
/// state-only configure.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BufferlessCommit {
    /// No commit.
    #[default]
    None,
    /// A commit that only requests a host frame callback.
    FrameOnly,
    /// A commit that also acknowledges the state-only configure with this serial.
    Ack(u32),
}

/// A decision of a clock that no event of the output drove, for the log.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Diagnostic {
    /// The host window became visible or hidden.
    VisibilityChanged {
        /// Whether it is visible now.
        visible: bool,
    },
    /// Work arrived while the window is hidden: it waits `wait` for the throttle interval.
    /// Reported once per interval, when the work arrives.
    ThrottleWait {
        /// How long the work waits.
        wait: Duration,
    },
    /// The throttle interval of the hidden window passed: the work it held back is drawn.
    ThrottlePassed,
    /// No frame done came for `waited`: one is counted.
    Starved {
        /// How long the frame callback was outstanding.
        waited: Duration,
    },
    /// A failed present is retried as a frame done.
    RetriedAsFrameDone {
        /// The presents that failed in a row.
        failures: u32,
    },
}
