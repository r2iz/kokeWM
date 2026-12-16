// SPDX-License-Identifier: GPL-3.0-or-later
//! Values the user's interaction drives: an input's components ([`Reading`]), a binding's
//! stages and their slopes, an angle's unwinding across turns, the release to a spring, and
//! an input's velocity ([`Velocity`]). A binding's chase and spin back are `super::bound`'s.

use std::collections::VecDeque;

use koke_time::MonoTime;

use super::transition::Transition;
use super::values::Precision;
use crate::limits::{MAX_INPUT_SPEED, MAX_UNWOUND_ANGLE, VELOCITY_WINDOW};
use crate::motion::{
    Animation, BindTarget, Binding, BindingSource, InputComponent, SpringSpec, Stage,
};

/// Where an interaction is and how fast it moves, in logical px and px a second, from its
/// source's origin: the node box's center for [`BindingSource::Pointer`], the press point,
/// the move's start, the window's size at the resize's start.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Input {
    /// Across and down.
    pub offset: [f64; 2],
    /// Across and down, a second.
    pub velocity: [f64; 2],
    /// Its direction, degrees, as its [`Heading`](super::Heading) reads it at the input's
    /// time (none: no angle read yet, or a source of none).
    pub angle: Option<Reading>,
}

/// A number of an interaction and its rate of change, a second, in the same unit.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// The value.
    pub value: f64,
    /// Its derivative in time.
    pub rate: f64,
}

impl InputComponent {
    /// This component of `input` from `source`; `half_box` (the node box's half width and
    /// height) makes the pointer's X and Y `-1..=1` across the box, their rates of it a
    /// second. The velocity components have no rate (a release hands no acceleration on).
    /// The angle is `input`'s as it is (0 without one: [`Binding::drive`] keeps the value
    /// before then).
    pub fn read(self, source: BindingSource, input: Input, half_box: [f64; 2]) -> Reading {
        let Input {
            offset: [x, y],
            velocity: [vx, vy],
            angle,
        } = input;
        let along = |value: f64, rate: f64, half: f64| match source {
            BindingSource::Pointer if half > 0.0 => Reading {
                value: value / half,
                rate: rate / half,
            },
            BindingSource::Pointer => Reading::default(),
            _ => Reading { value, rate },
        };
        let still = |value: f64| Reading { value, rate: 0.0 };
        match self {
            InputComponent::X => along(x, vx, half_box[0]),
            InputComponent::Y => along(y, vy, half_box[1]),
            InputComponent::Length => {
                let length = x.hypot(y);
                Reading {
                    value: length,
                    rate: if length > 0.0 {
                        (x * vx + y * vy) / length
                    } else {
                        0.0
                    },
                }
            }
            InputComponent::VelocityX => still(vx),
            InputComponent::VelocityY => still(vy),
            InputComponent::Speed => still(vx.hypot(vy)),
            InputComponent::Angle => angle.unwrap_or_default(),
        }
    }
}

impl Stage {
    /// The stage's value of `x`.
    pub fn apply(self, x: f64) -> f64 {
        match self {
            Stage::Map {
                in0,
                in1,
                out0,
                out1,
            } => f64::from(out0) + (x - f64::from(in0)) * map_slope(in0, in1, out0, out1),
            Stage::Clamp { min, max } => clamp(x, min, max),
            Stage::Rubber { min, max, range } => {
                let (lo, hi) = (f64::from(min), f64::from(max).max(f64::from(min)));
                let range = f64::from(range);
                if range.is_nan() || range <= 0.0 {
                    return clamp(x, min, max);
                }
                let give = |d: f64| range * (1.0 - 1.0 / (1.0 + d / range));
                if x > hi {
                    hi + give(x - hi)
                } else if x < lo {
                    lo - give(lo - x)
                } else {
                    x
                }
            }
        }
    }

    /// Its derivative at `x`.
    pub fn slope(self, x: f64) -> f64 {
        match self {
            Stage::Map {
                in0,
                in1,
                out0,
                out1,
            } => map_slope(in0, in1, out0, out1),
            Stage::Clamp { min, max } => inside(x, min, max),
            Stage::Rubber { min, max, range } => {
                let (lo, hi) = (f64::from(min), f64::from(max).max(f64::from(min)));
                let range = f64::from(range);
                if range.is_nan() || range <= 0.0 {
                    return inside(x, min, max);
                }
                let past = if x > hi {
                    x - hi
                } else if x < lo {
                    lo - x
                } else {
                    return 1.0;
                };
                let k = 1.0 + past / range;
                1.0 / (k * k)
            }
        }
    }
}

/// A map's ratio; 0 for one of no input range (which a check refuses).
fn map_slope(in0: f32, in1: f32, out0: f32, out1: f32) -> f64 {
    let run = f64::from(in1) - f64::from(in0);
    if run == 0.0 {
        0.0
    } else {
        (f64::from(out1) - f64::from(out0)) / run
    }
}

/// `x` clamped to `min..=max` (to `min` where `min > max`, which a check refuses).
fn clamp(x: f64, min: f32, max: f32) -> f64 {
    x.min(f64::from(max)).max(f64::from(min))
}

/// A clamp's slope: 1 within `min..=max`, 0 outside.
fn inside(x: f64, min: f32, max: f32) -> f64 {
    if (f64::from(min)..=f64::from(max)).contains(&x) {
        1.0
    } else {
        0.0
    }
}

impl BindTarget {
    /// The range its values are clamped to.
    pub fn range(self) -> (f64, f64) {
        match self {
            BindTarget::OffsetX | BindTarget::OffsetY => (-256.0, 256.0),
            BindTarget::Scale | BindTarget::ScaleX | BindTarget::ScaleY => (0.0, 4.0),
            BindTarget::Rotation => (-3600.0, 3600.0),
            BindTarget::Opacity
            | BindTarget::FillMix
            | BindTarget::ColorMix
            | BindTarget::ShadowMix
            | BindTarget::TextShadowMix => (0.0, 1.0),
        }
    }

    /// How near a spring of it comes to land.
    pub fn precision(self) -> Precision {
        match self {
            BindTarget::OffsetX | BindTarget::OffsetY => Precision::Px,
            BindTarget::Scale | BindTarget::ScaleX | BindTarget::ScaleY => Precision::Scale,
            BindTarget::Rotation => Precision::Degrees,
            BindTarget::Opacity
            | BindTarget::FillMix
            | BindTarget::ColorMix
            | BindTarget::ShadowMix
            | BindTarget::TextShadowMix => Precision::Fraction,
        }
    }
}

impl Binding {
    /// The value it drives from `input` (with the pointer's `half_box`), with its rate: the
    /// component's through the stages, clamped to the target's range. An angle's, after its
    /// stages, is the turn nearest `before` (the value it drove last; first, the declared
    /// one), wound back by whole turns past ±[`MAX_UNWOUND_ANGLE`], before the clamp; without
    /// an angle yet it stays at `before`, still (m8-stage5-freeze 1.4, J-8433). The other
    /// components do not read `before`.
    pub fn drive(&self, input: Input, half_box: [f64; 2], before: f64) -> Reading {
        let driven = match (self.component, input.angle) {
            (InputComponent::Angle, None) => Reading {
                value: before,
                rate: 0.0,
            },
            (InputComponent::Angle, Some(angle)) => {
                let turned = angle.through(&self.stages).nearest_turn(before);
                if turned.value.abs() > MAX_UNWOUND_ANGLE {
                    turned.nearest_turn(0.0)
                } else {
                    turned
                }
            }
            _ => self
                .component
                .read(self.source, input, half_box)
                .through(&self.stages),
        };
        driven.within(self.target.range())
    }

    /// What a return of it to `to` without a spin back starts from ([`Binding::going_back`]),
    /// `reading` the value it drew: an angle's turn nearest `to` (it does not unwind the turns
    /// it made), the others' `reading` itself.
    pub fn return_from(&self, reading: Reading, to: f64) -> Reading {
        match self.component {
            InputComponent::Angle => reading.nearest_turn(to),
            _ => reading,
        }
    }
}

impl Reading {
    /// Through `stages`, in order: each stage's value, the rate times its slope.
    pub fn through(self, stages: &[Stage]) -> Reading {
        stages.iter().fold(self, |r, stage| Reading {
            value: stage.apply(r.value),
            rate: r.rate * stage.slope(r.value),
        })
    }

    /// Of degrees: the same direction at the whole turn nearest `near`, its rate kept.
    pub(super) fn nearest_turn(self, near: f64) -> Reading {
        let turns = ((near - self.value) / 360.0).round();
        if turns.is_finite() {
            Reading {
                value: self.value + 360.0 * turns,
                ..self
            }
        } else {
            self
        }
    }

    /// Clamped to `range`: outside it the rate is 0.
    pub fn within(self, (lo, hi): (f64, f64)) -> Reading {
        if (lo..=hi).contains(&self.value) {
            self
        } else {
            Reading {
                value: self.value.min(hi).max(lo),
                rate: 0.0,
            }
        }
    }

    /// The end of an interaction at `t` (a release, the pointer leaving, a move's end): a
    /// spring from this value, at this rate, back to `to`.
    pub fn release(
        self,
        to: f64,
        t: MonoTime,
        spring: SpringSpec,
        precision: Precision,
    ) -> Transition<f64> {
        let rate = if self.rate.is_finite() {
            self.rate
        } else {
            0.0
        };
        Transition::new(
            &Animation::Spring(spring),
            self.value,
            rate,
            to,
            t,
            precision,
        )
    }

    /// A cancel at `t` (the grab cancelled, a lock, the VT left, an unmap, the binding gone):
    /// the spring back to `to` starts still.
    pub fn cancel(
        self,
        to: f64,
        t: MonoTime,
        spring: SpringSpec,
        precision: Precision,
    ) -> Transition<f64> {
        Reading { rate: 0.0, ..self }.release(to, t, spring, precision)
    }
}

/// An input's velocity from its samples (the table of [`crate::animate`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Velocity {
    samples: VecDeque<(MonoTime, [f64; 2])>,
    /// When the position last changed (the first sample's time, at first).
    moved: Option<MonoTime>,
}

impl Velocity {
    /// No samples.
    pub fn new() -> Self {
        Self::default()
    }

    /// The input was at `position` (logical px) at `t`; a sample older than the newest is
    /// dropped.
    pub fn push(&mut self, t: MonoTime, position: [f64; 2]) {
        if self.samples.back().is_some_and(|(newest, _)| t < *newest) {
            return;
        }
        if self.samples.back().is_none_or(|(_, at)| *at != position) {
            self.moved = Some(t);
        }
        while self
            .samples
            .front()
            .is_some_and(|(old, _)| !in_window(*old, t))
        {
            self.samples.pop_front();
        }
        if self.samples.len() == MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((t, position));
    }

    /// The velocity at `now`, logical px a second across and down: 0 exactly from
    /// [`Self::still_from`] on (the samples within the window then are all at one position,
    /// which a least squares slope would read as a rounding of 0).
    pub fn at(&self, now: MonoTime) -> [f64; 2] {
        if self.still_from().is_some_and(|still| now >= still) {
            return [0.0, 0.0];
        }
        let window: Vec<_> = self
            .samples
            .iter()
            .filter(|(t, _)| *t <= now && in_window(*t, now))
            .collect();
        if window.len() < 2 {
            return [0.0, 0.0];
        }
        let n = window.len() as f64;
        let secs = |t: MonoTime| now.saturating_duration_since(t).as_secs_f64();
        // Times as seconds before `now` (so later is smaller): the slope is negated.
        let mean_t = window.iter().map(|(t, _)| secs(*t)).sum::<f64>() / n;
        let spread: f64 = window
            .iter()
            .map(|(t, _)| (secs(*t) - mean_t).powi(2))
            .sum();
        if spread == 0.0 {
            return [0.0, 0.0];
        }
        let axis = |i: usize| {
            let mean = window.iter().map(|(_, p)| p[i]).sum::<f64>() / n;
            let covariance: f64 = window
                .iter()
                .map(|(t, p)| (secs(*t) - mean_t) * (p[i] - mean))
                .sum();
            let v = -covariance / spread;
            if v.is_nan() {
                0.0
            } else {
                v.clamp(-MAX_INPUT_SPEED, MAX_INPUT_SPEED)
            }
        };
        [axis(0), axis(1)]
    }

    /// When the last change of position leaves the window: from then on every sample within
    /// it is at the same position and the velocity is 0 until the input moves again, however
    /// many samples come (a bound velocity component asks for frames until then: a grab held
    /// still asks for none, judgment-log 145.6's GR-02); `None` without samples.
    pub fn still_from(&self) -> Option<MonoTime> {
        self.moved?.checked_add(VELOCITY_WINDOW)
    }
}

/// The most samples a [`Velocity`] keeps (an input faster than one in 0.5 ms keeps its
/// newest).
const MAX_SAMPLES: usize = 200;

/// Whether a sample at `t` is within the window that ends at `now`.
fn in_window(t: MonoTime, now: MonoTime) -> bool {
    now.saturating_duration_since(t) < VELOCITY_WINDOW
}
