// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;

use koke_time::MonoTime;

use crate::curve::Curve;
use crate::time::seconds_since;
use crate::vector::VectorSpace;

/// A value moving from one point to another over a fixed duration along an easing curve.
///
/// Sampling is a pure function of the time: a frame samples at its target presentation
/// time. Completion is judged on the simulation clock's time (ADR-006 decision 7).
///
/// With `u` the elapsed fraction of the duration `D` and `e` the curve, the value is
/// `from + (to − from)·e(u) + carry_value·(2u³ − 3u² + 1) + carry_velocity·D·u(1 − u)²`.
/// A new animation carries nothing; a retarget sets the two carries so that the value and
/// the velocity go on unbroken, and both fade out by the end.
#[derive(Debug, Clone, PartialEq)]
pub struct Anim<T> {
    from: T,
    to: T,
    start: MonoTime,
    duration: Duration,
    curve: Curve,
    carry_value: T,
    carry_velocity: T,
    jumped: bool,
}

impl<T: VectorSpace> Anim<T> {
    /// An animation from `from` at `start` to `to` after `duration`, along `curve`.
    pub fn new(from: T, to: T, start: MonoTime, duration: Duration, curve: Curve) -> Self {
        Anim {
            from,
            to,
            start,
            duration,
            curve,
            carry_value: T::ZERO,
            carry_velocity: T::ZERO,
            jumped: false,
        }
    }

    /// The value at `t`: `from` before the start, exactly `to` from the end on.
    pub fn sample(&self, t: MonoTime) -> T {
        match self.progress(t) {
            Progress::Before => self.from,
            Progress::After => self.to,
            Progress::At(u) => {
                let length = self.duration.as_secs_f64();
                self.from
                    .add(self.to.sub(self.from).scale(self.curve.value(u)))
                    .add(self.carry_value.scale(fade(u)))
                    .add(self.carry_velocity.scale(length * kick(u)))
            }
        }
    }

    /// The velocity at `t`, per second: zero before the start and from the end on, infinite
    /// at the start of a curve that starts vertical.
    pub fn velocity(&self, t: MonoTime) -> T {
        match self.progress(t) {
            Progress::Before | Progress::After => T::ZERO,
            Progress::At(u) => {
                let length = self.duration.as_secs_f64();
                let delta = self.to.sub(self.from);
                let along = if delta == T::ZERO {
                    T::ZERO
                } else {
                    delta.scale(self.curve.slope(u) / length)
                };
                along
                    .add(self.carry_value.scale(fade_slope(u) / length))
                    .add(self.carry_velocity.scale(kick_slope(u)))
            }
        }
    }

    /// An animation that takes over a motion at `start`: from `value` moving at `velocity`
    /// (per second) to `to` after `duration`, along `curve`. Where the curve starts vertical
    /// (Wayfire's circle), its start is infinitely fast anyway: the value is kept and the
    /// velocity starts over with the curve.
    pub fn continuing(
        value: T,
        velocity: T,
        to: T,
        start: MonoTime,
        duration: Duration,
        curve: Curve,
    ) -> Self {
        let delta = to.sub(value);
        let length = duration.as_secs_f64();
        let start_slope = curve.slope(0.0);
        let carry_value = delta.scale(-curve.value(0.0));
        let carry_velocity = if start_slope.is_finite() && length > 0.0 {
            velocity.sub(delta.scale(start_slope / length))
        } else {
            T::ZERO
        };
        Anim {
            from: value,
            to,
            start,
            duration,
            curve,
            carry_value,
            carry_velocity,
            jumped: false,
        }
    }

    /// Heads for `to` from `t` on, over the same duration and curve, keeping the value and
    /// the velocity at `t` (as [`Anim::continuing`] does).
    pub fn retarget(&mut self, to: T, t: MonoTime) {
        let (value, velocity) = (self.sample(t), self.velocity(t));
        let curve = std::mem::replace(&mut self.curve, Curve::Linear);
        *self = Self::continuing(value, velocity, to, t, self.duration, curve);
    }

    /// Whether the animation has ended at simulation time `sim_now`.
    pub fn is_done(&self, sim_now: MonoTime) -> bool {
        self.jumped
            || (sim_now >= self.start
                && sim_now.saturating_duration_since(self.start) >= self.duration)
    }

    /// Puts the animation in its end state at once (a jump of the simulation clock).
    pub fn jump(&mut self) {
        self.jumped = true;
    }

    fn progress(&self, t: MonoTime) -> Progress {
        if self.jumped || self.is_done(t) {
            Progress::After
        } else if t < self.start {
            Progress::Before
        } else {
            Progress::At(seconds_since(self.start, t) / self.duration.as_secs_f64())
        }
    }

    /// The value the animation ends at.
    pub fn target(&self) -> T {
        self.to
    }
}

/// Where a time falls on an animation.
enum Progress {
    Before,
    /// The elapsed fraction, in [0, 1).
    At(f64),
    After,
}

/// The Hermite basis that is 1 with zero slope at the start and 0 with zero slope at the end.
fn fade(u: f64) -> f64 {
    2.0 * u * u * u - 3.0 * u * u + 1.0
}

fn fade_slope(u: f64) -> f64 {
    6.0 * u * u - 6.0 * u
}

/// The Hermite basis that is 0 with slope 1 at the start and 0 with zero slope at the end.
fn kick(u: f64) -> f64 {
    u * (1.0 - u) * (1.0 - u)
}

fn kick_slope(u: f64) -> f64 {
    (1.0 - u) * (1.0 - 3.0 * u)
}
