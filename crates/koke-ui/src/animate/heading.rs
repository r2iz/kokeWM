// SPDX-License-Identifier: GPL-3.0-or-later
//! A heading: reads the direction of a 2-D quantity over time with a dead zone, and gives its
//! angle and angular rate (a live cursor's `ANGLE`; m8-plan 3.2, m8-stage5-freeze 1.4, 1.6).
//!
//! | Source | Its direction | Its dead zone | Its rate |
//! |---|---|---|---|
//! | [`BindingSource::Pointer`] | the velocity's | under [`ANGLE_DEAD_SPEED`] px/s | the difference of the angles read, the short way round, over their times |
//! | the others (a press) | the offset's from the origin | under [`ANGLE_DEAD_OFFSET`] logical px | the offset's angular speed (`(x vy - y vx) / (x² + y²)`) |
//!
//! Degrees, clockwise (y grows down), +X 0, in `(-180, 180]`. Inside the dead zone the angle
//! read before stays, its rate 0 (none before the first outside it); the first angle's rate
//! is 0. The state (the angle before and its time) advances only by [`Heading::read`], which
//! the app calls as the input comes, never as an output draws (J-8433). Unwinding the angle
//! across turns is the binding's ([`Binding::drive`](crate::Binding::drive)), after its
//! stages.
//!
//! [`ANGLE_DEAD_SPEED`]: crate::limits::ANGLE_DEAD_SPEED
//! [`ANGLE_DEAD_OFFSET`]: crate::limits::ANGLE_DEAD_OFFSET

use koke_time::MonoTime;

use super::interaction::{Input, Reading};
use crate::limits::{ANGLE_DEAD_OFFSET, ANGLE_DEAD_SPEED};
use crate::motion::BindingSource;

/// The direction of an input over time (the table of [`self`](self)).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Heading {
    /// The angle read last outside the dead zone, degrees, and when.
    last: Option<(f64, MonoTime)>,
    /// Its rate, degrees a second (0 inside the dead zone).
    rate: f64,
}

impl Heading {
    /// No angle read yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads `input` of `source` at `t` (an input's time): its angle outside the dead zone,
    /// else the angle before, still; what it reads then (none before its first angle).
    pub fn read(&mut self, source: BindingSource, input: Input, t: MonoTime) -> Option<Reading> {
        let [x, y] = match source {
            BindingSource::Pointer => input.velocity,
            _ => input.offset,
        };
        let dead = match source {
            BindingSource::Pointer => ANGLE_DEAD_SPEED,
            _ => ANGLE_DEAD_OFFSET,
        };
        let length = x.hypot(y);
        if length.is_nan() || length < dead {
            self.rate = 0.0;
            return self.reading();
        }
        let mut angle = y.atan2(x).to_degrees();
        if angle <= -180.0 {
            angle += 360.0;
        }
        self.rate = match (source, self.last) {
            (_, None) => 0.0,
            (BindingSource::Pointer, Some((before, then))) => {
                let secs = t.saturating_duration_since(then).as_secs_f64();
                if secs > 0.0 {
                    short_way(angle - before) / secs
                } else {
                    self.rate
                }
            }
            (_, Some(_)) => {
                let [vx, vy] = input.velocity;
                ((x * vy - y * vx) / (x * x + y * y)).to_degrees()
            }
        };
        self.last = Some((angle, t));
        self.reading()
    }

    /// What it read last: the angle, degrees, and its rate a second; none before its first.
    pub fn reading(&self) -> Option<Reading> {
        self.last.map(|(value, _)| Reading {
            value,
            rate: self.rate,
        })
    }
}

/// `degrees` as the turn nearest 0: in `[-180, 180]`.
fn short_way(degrees: f64) -> f64 {
    degrees - 360.0 * (degrees / 360.0).round()
}

#[cfg(test)]
mod tests;
