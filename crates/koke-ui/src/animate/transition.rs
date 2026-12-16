// SPDX-License-Identifier: GPL-3.0-or-later
//! An implicit animation of one value ([`Transition`]): still, a spring or timed.

use std::time::Duration;

use koke_anim::{Anim, Curve, Spring, SpringParams, VectorSpace};
use koke_time::MonoTime;

use super::values::Precision;
use crate::limits::{MAX_SEGMENT_MS, MAX_SPRING};
use crate::motion::{Animation, SpringSpec};

/// A value moving to a target as an [`Animation`] has it (the table of
/// [`crate::animate`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Transition<V> {
    motion: Moving<V>,
}

#[derive(Clone, Debug, PartialEq)]
enum Moving<V> {
    Still(V),
    Spring {
        spring: Spring<V>,
        cap: Option<MonoTime>,
    },
    Timed(Anim<V>),
}

impl<V: VectorSpace> Transition<V> {
    /// A value at rest at `value`.
    pub fn still(value: V) -> Self {
        Self {
            motion: Moving::Still(value),
        }
    }

    /// `from`, moving at `velocity` (per second) at `start`, to `to` as `animation` has it;
    /// a spring lands within `precision`. A timed one follows its curve from `from`, the
    /// velocity carried over where it is not zero (`Anim::continuing`).
    pub fn new(
        animation: &Animation,
        from: V,
        velocity: V,
        to: V,
        start: MonoTime,
        precision: Precision,
    ) -> Self {
        let motion = match animation {
            Animation::None => Moving::Still(to),
            Animation::Spring(spec) => Moving::Spring {
                spring: Spring::new(params(*spec, precision), from, to, velocity, start),
                cap: start.checked_add(MAX_SPRING),
            },
            Animation::Timed { duration_ms, curve } => {
                let duration = Duration::from_millis(u64::from((*duration_ms).min(MAX_SEGMENT_MS)));
                let curve = curve.clone().unwrap_or(Curve::Linear);
                Moving::Timed(if velocity == V::ZERO {
                    Anim::new(from, to, start, duration, curve)
                } else {
                    Anim::continuing(from, velocity, to, start, duration, curve)
                })
            }
        };
        Self { motion }
    }

    /// [`Self::new`] for an interruption that carries a value on (m7-plan 4.4's
    /// `StartMode::Carry`): a timed one goes on with `Anim::continuing` even at a velocity of
    /// zero, so that its curve's start slope is taken out as it is for any carry.
    pub fn carry(
        animation: &Animation,
        from: V,
        velocity: V,
        to: V,
        start: MonoTime,
        precision: Precision,
    ) -> Self {
        match animation {
            Animation::Timed { duration_ms, curve } => {
                let duration = Duration::from_millis(u64::from((*duration_ms).min(MAX_SEGMENT_MS)));
                let curve = curve.clone().unwrap_or(Curve::Linear);
                Self {
                    motion: Moving::Timed(Anim::continuing(
                        from, velocity, to, start, duration, curve,
                    )),
                }
            }
            Animation::None | Animation::Spring(_) => {
                Self::new(animation, from, velocity, to, start, precision)
            }
        }
    }

    /// Heads for `to` from `t` on as `animation` has it, from the value and the velocity
    /// at `t` (an interruption).
    pub fn retarget(&mut self, animation: &Animation, to: V, t: MonoTime, precision: Precision) {
        *self = Self::new(
            animation,
            self.sample(t),
            self.velocity(t),
            to,
            t,
            precision,
        );
    }

    /// The value at `t` (a frame's target presentation time).
    pub fn sample(&self, t: MonoTime) -> V {
        match &self.motion {
            Moving::Still(v) => *v,
            Moving::Spring { spring, cap } => {
                if past(*cap, t) {
                    spring.target()
                } else {
                    spring.sample(t)
                }
            }
            Moving::Timed(anim) => anim.sample(t),
        }
    }

    /// The velocity at `t`, per second.
    pub fn velocity(&self, t: MonoTime) -> V {
        match &self.motion {
            Moving::Still(_) => V::ZERO,
            Moving::Spring { spring, cap } => {
                if past(*cap, t) {
                    V::ZERO
                } else {
                    spring.velocity(t)
                }
            }
            Moving::Timed(anim) => anim.velocity(t),
        }
    }

    /// The value it comes to rest at.
    pub fn target(&self) -> V {
        match &self.motion {
            Moving::Still(v) => *v,
            Moving::Spring { spring, .. } => spring.target(),
            Moving::Timed(anim) => anim.target(),
        }
    }

    /// Whether it is at rest at simulation time `sim_now`.
    pub fn is_done(&self, sim_now: MonoTime) -> bool {
        match &self.motion {
            Moving::Still(_) => true,
            Moving::Spring { spring, cap } => past(*cap, sim_now) || spring.is_done(sim_now),
            Moving::Timed(anim) => anim.is_done(sim_now),
        }
    }

    /// Whether it is a spring that lands by the [`MAX_SPRING`] cap rather than by its
    /// precision (the app warns once).
    pub fn capped(&self) -> bool {
        match &self.motion {
            Moving::Spring {
                spring,
                cap: Some(cap),
            } => !spring.is_done(*cap),
            _ => false,
        }
    }

    /// Puts it at rest on its target at once (a jump of the simulation clock).
    pub fn jump(&mut self) {
        self.motion = Moving::Still(self.target());
    }
}

/// Whether `t` is at or past `cap` (never, where the cap is past the clock's end).
fn past(cap: Option<MonoTime>, t: MonoTime) -> bool {
    cap.is_some_and(|cap| t >= cap)
}

/// A spring of `spec` (clamped) as physics: `ω = 2π / response`, `ζ` = damping fraction,
/// mass 1.
fn params(spec: SpringSpec, precision: Precision) -> SpringParams {
    let spec = spec.clamped();
    let w = std::f64::consts::TAU / f64::from(spec.response);
    let zeta = f64::from(spec.damping_fraction);
    let step = precision.step();
    SpringParams::new(w * w, 2.0 * zeta * w, 1.0)
        .and_then(|p| p.with_rest(step, step))
        .expect("a clamped spring and a precision's step are finite and above zero")
}
