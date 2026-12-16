// SPDX-License-Identifier: GPL-3.0-or-later
//! How fast the pointer takes a window it moves or resizes (m7-plan 4.4's Interaction): the
//! velocity handed to the effects that follow a move (fx), held, at the release, or none for
//! a cancel (the policy's, the window gone, the lock, a VT switch, an overview mode), as plain
//! data. The samples are the pointer's input times (libinput's monotonic clock), so a thread
//! held off between events does not change the speed.

use std::time::Duration;

use koke_geom::{GlobalLogical, Point};
use koke_time::MonoTime;
use koke_ui::animate::Velocity;

use crate::wm::WindowId;

/// What an effect that follows a move or resize learns of it: plain data (no fx type).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Following {
    /// The window moved or resized.
    pub(crate) window: WindowId,
    /// How far the move went.
    pub(crate) phase: FollowPhase,
    /// Logical px a second, across and down: the pointer's as it moves, at the release, and
    /// none for a cancel.
    pub(crate) velocity: [f64; 2],
}

/// How far a move or resize went.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FollowPhase {
    /// The pointer holds the window.
    Held,
    /// The user let go.
    Released,
    /// It was cancelled: what follows it goes back with no velocity.
    Cancelled,
}

/// The pointer's samples during one move or resize.
#[derive(Debug)]
pub(super) struct Tracked {
    window: WindowId,
    samples: Velocity,
    latest: Option<MonoTime>,
}

impl Tracked {
    /// No samples yet of the move or resize of `window`.
    pub(super) fn new(window: WindowId) -> Self {
        Self {
            window,
            samples: Velocity::new(),
            latest: None,
        }
    }

    /// The pointer was at `at` at input time `time_us`.
    pub(super) fn moved(&mut self, time_us: u64, at: Point<f64, GlobalLogical>) {
        let t = input_time(time_us);
        self.samples.push(t, [at.x(), at.y()]);
        self.latest = Some(self.latest.map_or(t, |latest| latest.max(t)));
    }

    /// The window it tracks.
    pub(super) fn window(&self) -> WindowId {
        self.window
    }

    /// The move as it is held: the velocity at the latest sample.
    pub(super) fn held(&self) -> Following {
        self.following(FollowPhase::Held, self.latest)
    }

    /// The user let go at input time `time_us` (`None`: not known, the latest sample's).
    pub(super) fn released(&self, time_us: Option<u64>) -> Following {
        let at = time_us.map(input_time).or(self.latest);
        self.following(FollowPhase::Released, at)
    }

    /// The move was cancelled.
    pub(super) fn cancelled(&self) -> Following {
        Following {
            window: self.window,
            phase: FollowPhase::Cancelled,
            velocity: [0.0, 0.0],
        }
    }

    fn following(&self, phase: FollowPhase, at: Option<MonoTime>) -> Following {
        Following {
            window: self.window,
            phase,
            velocity: at.map_or([0.0, 0.0], |at| self.samples.at(at)),
        }
    }
}

/// An input time (µs on the input's clock) as a time the samples compare.
fn input_time(time_us: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_micros(time_us))
}

#[cfg(test)]
mod tests {
    use koke_geom::Point;

    use super::{FollowPhase, Tracked};
    use crate::wm::WindowId;

    /// 10 px across a millisecond: 10,000 px/s held and at the release; none for a cancel.
    #[test]
    fn the_pointer_velocity_of_a_move() {
        let window = WindowId::from_parts(1, 1);
        let mut tracked = Tracked::new(window);
        for i in 0..5_u32 {
            tracked.moved(1_000 * u64::from(i), Point::new(10.0 * f64::from(i), 5.0));
        }
        let held = tracked.held();
        assert_eq!(held.phase, FollowPhase::Held);
        assert!((held.velocity[0] - 10_000.0).abs() < 1e-6, "{held:?}");
        assert!(held.velocity[1].abs() < 1e-6, "{held:?}");
        let released = tracked.released(Some(5_000));
        assert_eq!(released.phase, FollowPhase::Released);
        assert!(
            (released.velocity[0] - 10_000.0).abs() < 1e-6,
            "{released:?}"
        );
        let late = tracked.released(Some(1_000_000));
        assert_eq!(
            late.velocity,
            [0.0, 0.0],
            "a release long after the last move"
        );
        let cancelled = tracked.cancelled();
        assert_eq!(
            (cancelled.phase, cancelled.velocity),
            (FollowPhase::Cancelled, [0.0, 0.0])
        );
    }
}
