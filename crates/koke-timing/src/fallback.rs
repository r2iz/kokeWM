// SPDX-License-Identifier: GPL-3.0-or-later
//! The clock of what no output's frames answer: surfaces that no output shows or that
//! have no primary output, outputs that are off, a paused session, and the barriers
//! (fifo, commit-timing) of those surfaces.

use std::time::Duration;

use koke_time::MonoTime;

use crate::clock::{ClockActions, ClockEvent, FrameClock};

/// How often the fallback ticks while something waits for it: about 1 Hz.
pub const FALLBACK_INTERVAL: Duration = Duration::from_secs(1);

/// The least time between two frame callbacks of a surface that no output shows. A little
/// shorter than [`FALLBACK_INTERVAL`], so that a surface answered at a tick, or a few
/// milliseconds after it (by an output it then left), is due again at the next tick.
const HIDDEN_CALLBACK_GAP: Duration = Duration::from_millis(995);

/// Ticks at most once per interval while something waits for it, and not at all while
/// nothing does. A tick answers the frame callbacks and releases the barriers that wait for
/// it ([`ClockActions::send_client_frames`]); a wait that comes an interval or more after
/// the last tick is answered at once. It never renders.
#[derive(Debug)]
pub struct FallbackTimer {
    interval: Duration,
    /// Something waits for the next tick.
    waiting: bool,
    last_tick: Option<MonoTime>,
}

impl FallbackTimer {
    /// A fallback that ticks at most once per `interval`.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            waiting: false,
            last_tick: None,
        }
    }

    /// Whether something waits for the next tick.
    pub fn has_work(&self) -> bool {
        self.waiting
    }

    fn next_tick(&self) -> Option<MonoTime> {
        match self.last_tick {
            Some(last) => last.checked_add(self.interval),
            None => Some(MonoTime::ORIGIN),
        }
    }
}

impl Default for FallbackTimer {
    /// A fallback that ticks at most once per [`FALLBACK_INTERVAL`].
    fn default() -> Self {
        Self::new(FALLBACK_INTERVAL)
    }
}

impl FrameClock for FallbackTimer {
    /// A `FrameRequested` waits for the next tick; every event, that one included, ticks if
    /// something waits and the tick is due.
    fn handle(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions {
        if ev == ClockEvent::FrameRequested {
            self.waiting = true;
        }
        let next = self.next_tick();
        let tick = self.waiting && next.is_some_and(|t| now >= t);
        if tick {
            self.waiting = false;
            self.last_tick = Some(now);
        }
        ClockActions {
            send_client_frames: tick,
            timer: next.filter(|_| self.waiting),
            ..ClockActions::default()
        }
    }
}

/// When the next frame callback of a surface whose last one was sent at `last` is due: at
/// most one per refresh of its primary output while it is `visible` there (half a `refresh`
/// apart, so that early and late frames of the output each answer one), else about once per
/// [`FALLBACK_INTERVAL`]. Never before `now`: `Some(now)` means due now. `None` if the time
/// is past the end of the clock.
pub fn callback_due(
    last: MonoTime,
    visible: bool,
    refresh: Duration,
    now: MonoTime,
) -> Option<MonoTime> {
    let gap = if visible {
        refresh / 2
    } else {
        HIDDEN_CALLBACK_GAP
    };
    last.checked_add(gap).map(|due| due.max(now))
}
