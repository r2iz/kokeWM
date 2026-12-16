// SPDX-License-Identifier: GPL-3.0-or-later
//! The one simulation clock of all outputs (ADR-006 decision 5).

use std::time::Duration;

use koke_time::MonoTime;

/// The longest gap the simulation steps through: 60 steps of the 1/240 s grid. A longer
/// gap is a stop (a pause, the outputs off, a sleep, a blocking commit), not animation, and
/// is jumped.
pub const MAX_SIM_ADVANCE: Duration = Duration::from_millis(250);

/// How the simulation moves to a time it is advanced to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SimAdvance {
    /// The time is not after the simulation's: nothing moves (it is sampled as it is).
    Stay,
    /// The simulation steps from `from` to `to`, at most [`MAX_SIM_ADVANCE`].
    Step {
        /// The simulation's time before.
        from: MonoTime,
        /// The simulation's time after.
        to: MonoTime,
    },
    /// The simulation jumps to `to`, every animation to its end state: the first advance, a
    /// gap longer than [`MAX_SIM_ADVANCE`], or the first advance after a wake.
    Jump {
        /// The simulation's time after.
        to: MonoTime,
    },
}

/// The time the simulation has reached, which only moves forward: an output advances it to
/// the target of the frame it renders, a change to the time of the change.
#[derive(Debug, Default)]
pub struct SimClock {
    now: Option<MonoTime>,
    /// A wake was told and no advance moved since.
    interrupted: bool,
}

impl SimClock {
    /// The time the simulation has reached; `None` before the first advance.
    pub fn now(&self) -> Option<MonoTime> {
        self.now
    }

    /// Advances the simulation to `to`, and says how.
    pub fn advance(&mut self, to: MonoTime) -> SimAdvance {
        let Some(from) = self.now else {
            self.interrupted = false;
            self.now = Some(to);
            return SimAdvance::Jump { to };
        };
        let Some(gap) = to.checked_duration_since(from).filter(|gap| !gap.is_zero()) else {
            return SimAdvance::Stay;
        };
        self.now = Some(to);
        if std::mem::take(&mut self.interrupted) || gap > MAX_SIM_ADVANCE {
            SimAdvance::Jump { to }
        } else {
            SimAdvance::Step { from, to }
        }
    }

    /// The system woke from a sleep, which the monotonic clock does not count: the next
    /// advance that moves jumps, however short its gap.
    pub fn interrupt(&mut self) {
        self.interrupted = true;
    }
}
