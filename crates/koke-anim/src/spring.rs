// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;

use koke_time::MonoTime;

use crate::time::seconds_since;
use crate::vector::VectorSpace;

/// The longest a spring moves before it counts as at rest, whatever its parameters.
const MAX_SETTLE_SECS: f64 = 3600.0;

/// Why spring parameters were refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum SpringError {
    /// A parameter is not a finite number above zero.
    #[error("spring {name} {value} is not a finite number above zero")]
    NotPositive {
        /// The parameter's name.
        name: &'static str,
        /// The rejected value.
        value: f64,
    },
}

/// The physics of a damped spring and when it counts as at rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringParams {
    stiffness: f64,
    damping: f64,
    mass: f64,
    rest_distance: f64,
    rest_speed: f64,
}

impl SpringParams {
    /// A spring of `stiffness`, `damping` and `mass`, at rest within 0.001 of its target
    /// at under 0.001 per second (in the units of the animated value).
    pub fn new(stiffness: f64, damping: f64, mass: f64) -> Result<Self, SpringError> {
        Ok(SpringParams {
            stiffness: positive("stiffness", stiffness)?,
            damping: positive("damping", damping)?,
            mass: positive("mass", mass)?,
            rest_distance: 1e-3,
            rest_speed: 1e-3,
        })
    }

    /// The same spring at rest within `distance` of its target at under `speed` per second.
    pub fn with_rest(self, distance: f64, speed: f64) -> Result<Self, SpringError> {
        Ok(SpringParams {
            rest_distance: positive("rest distance", distance)?,
            rest_speed: positive("rest speed", speed)?,
            ..self
        })
    }

    fn motion(&self) -> Motion {
        let w0 = (self.stiffness / self.mass).sqrt();
        let zeta = self.damping / (2.0 * (self.stiffness * self.mass).sqrt());
        if (zeta - 1.0).abs() < 1e-9 {
            Motion::Critical { w0 }
        } else if zeta < 1.0 {
            Motion::Under {
                w0,
                decay: zeta * w0,
                wd: w0 * (1.0 - zeta * zeta).sqrt(),
            }
        } else {
            let root = (zeta * zeta - 1.0).sqrt();
            Motion::Over {
                slow: w0 * (zeta - root),
                fast: w0 * (zeta + root),
            }
        }
    }
}

fn positive(name: &'static str, value: f64) -> Result<f64, SpringError> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(SpringError::NotPositive { name, value })
    }
}

/// The solution of `d″ + (c/m)·d′ + (k/m)·d = 0` as `d(t) = d₀·a(t) + v₀·b(t)`.
#[derive(Debug, Clone, Copy)]
enum Motion {
    /// `e^(−decay·t)` times an oscillation at `wd`.
    Under {
        w0: f64,
        decay: f64,
        wd: f64,
    },
    Critical {
        w0: f64,
    },
    /// Two decaying exponentials, `e^(−slow·t)` and `e^(−fast·t)`.
    Over {
        slow: f64,
        fast: f64,
    },
}

/// The four basis functions at one time: a, b and their derivatives.
#[derive(Debug, Clone, Copy)]
struct Basis {
    a: f64,
    b: f64,
    da: f64,
    db: f64,
}

impl Motion {
    fn basis(self, t: f64) -> Basis {
        match self {
            Motion::Under { w0, decay, wd } => {
                let e = (-decay * t).exp();
                let (sin, cos) = (wd * t).sin_cos();
                Basis {
                    a: e * (cos + decay / wd * sin),
                    b: e * sin / wd,
                    da: -e * w0 * w0 / wd * sin,
                    db: e * (cos - decay / wd * sin),
                }
            }
            Motion::Critical { w0 } => {
                let e = (-w0 * t).exp();
                Basis {
                    a: (1.0 + w0 * t) * e,
                    b: t * e,
                    da: -w0 * w0 * t * e,
                    db: (1.0 - w0 * t) * e,
                }
            }
            Motion::Over { slow, fast } => {
                let (es, ef) = ((-slow * t).exp(), (-fast * t).exp());
                let gap = fast - slow;
                Basis {
                    a: (fast * es - slow * ef) / gap,
                    b: (es - ef) / gap,
                    da: slow * fast * (ef - es) / gap,
                    db: (fast * ef - slow * es) / gap,
                }
            }
        }
    }

    /// Bounds on |a|, |b|, |a′| and |b′| from `t` on: each is non-increasing in `t`.
    fn bound(self, t: f64) -> Basis {
        match self {
            Motion::Under { w0, decay, wd } => {
                let e = (-decay * t).exp();
                Basis {
                    a: e * (w0 / wd).min(1.0 + decay * t),
                    b: (e / wd).min(sup_t_exp(t, decay)),
                    da: (e * w0 * w0 / wd).min(w0 * w0 * sup_t_exp(t, decay)),
                    db: e * (w0 / wd).min(1.0 + decay * t),
                }
            }
            Motion::Critical { w0 } => {
                let e = (-w0 * t).exp();
                Basis {
                    a: (1.0 + w0 * t) * e,
                    b: sup_t_exp(t, w0),
                    da: w0 * w0 * sup_t_exp(t, w0),
                    db: (1.0 + w0 * t) * e,
                }
            }
            Motion::Over { slow, fast } => {
                let (es, ef) = ((-slow * t).exp(), (-fast * t).exp());
                let gap = fast - slow;
                Basis {
                    a: (fast * es + slow * ef) / gap,
                    b: (es + ef) / gap,
                    da: slow * fast * (es + ef) / gap,
                    db: (slow * es + fast * ef) / gap,
                }
            }
        }
    }
}

/// The largest `s·e^(−rate·s)` for `s ≥ t` (non-increasing in `t`).
fn sup_t_exp(t: f64, rate: f64) -> f64 {
    let s = t.max(1.0 / rate);
    s * (-rate * s).exp()
}

/// A value pulled to a target by a damped spring, solved analytically.
///
/// Sampling is a pure function of the time. The spring is at rest (exactly at its target,
/// with no velocity) from the first time its motion's bound stays under the rest thresholds.
#[derive(Debug, Clone, PartialEq)]
pub struct Spring<T> {
    params: SpringParams,
    start: MonoTime,
    to: T,
    /// `from − to` at the start.
    offset: T,
    /// The velocity at the start, per second.
    initial_velocity: T,
    /// From the start to rest.
    settle: Duration,
}

impl<T: VectorSpace> Spring<T> {
    /// A spring at `from` moving at `velocity` (per second) at `start`, pulled to `to`.
    pub fn new(params: SpringParams, from: T, to: T, velocity: T, start: MonoTime) -> Self {
        let offset = from.sub(to);
        Spring {
            params,
            start,
            to,
            offset,
            initial_velocity: velocity,
            settle: settle_time(params, offset.length(), velocity.length()),
        }
    }

    /// The value at `t`: `from` before the start, exactly the target once at rest.
    pub fn sample(&self, t: MonoTime) -> T {
        if self.is_done(t) {
            return self.to;
        }
        let basis = self.params.motion().basis(seconds_since(self.start, t));
        self.to
            .add(self.offset.scale(basis.a))
            .add(self.initial_velocity.scale(basis.b))
    }

    /// The velocity at `t`, per second: zero once at rest.
    pub fn velocity(&self, t: MonoTime) -> T {
        if self.is_done(t) {
            return T::ZERO;
        }
        let basis = self.params.motion().basis(seconds_since(self.start, t));
        self.offset
            .scale(basis.da)
            .add(self.initial_velocity.scale(basis.db))
    }

    /// Pulls to `to` from `t` on, keeping the value and the velocity at `t`.
    pub fn retarget(&mut self, to: T, t: MonoTime) {
        *self = Spring::new(self.params, self.sample(t), to, self.velocity(t), t);
    }

    /// Whether the spring is at rest at simulation time `sim_now`.
    pub fn is_done(&self, sim_now: MonoTime) -> bool {
        self.settle.is_zero()
            || (sim_now >= self.start
                && sim_now.saturating_duration_since(self.start) >= self.settle)
    }

    /// Puts the spring at rest on its target at once (a jump of the simulation clock).
    pub fn jump(&mut self) {
        self.offset = T::ZERO;
        self.initial_velocity = T::ZERO;
        self.settle = Duration::ZERO;
    }

    /// The value the spring comes to rest at.
    pub fn target(&self) -> T {
        self.to
    }
}

/// The first time after which the bounds of the motion stay within the rest thresholds.
fn settle_time(params: SpringParams, offset: f64, velocity: f64) -> Duration {
    let motion = params.motion();
    let at_rest = |t: f64| {
        let bound = motion.bound(t);
        offset * bound.a + velocity * bound.b <= params.rest_distance
            && offset * bound.da + velocity * bound.db <= params.rest_speed
    };
    if at_rest(0.0) {
        return Duration::ZERO;
    }
    let mut hi = 1e-3;
    while !at_rest(hi) {
        hi *= 2.0;
        if hi >= MAX_SETTLE_SECS {
            return Duration::from_secs_f64(MAX_SETTLE_SECS);
        }
    }
    let mut lo = hi / 2.0;
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if at_rest(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Duration::from_secs_f64(hi)
}
