// SPDX-License-Identifier: GPL-3.0-or-later
//! One driven value of a running declared effect (m7-plan 4.4's "動かす値"): koke-ui's
//! [`Transition`] (a spring, a timed curve, none) or a sequence of segments, started Fresh or
//! Carried from the transition it interrupts; and, while an interaction holds its channel,
//! the interaction's reading (Held), then a return to its rest value (Returning).

use std::time::Duration;

use koke_anim::{Anim, Curve};
use koke_time::MonoTime;
use koke_ui::Animation;
use koke_ui::animate::{Precision, Reading, Transition};

/// How a value moves.
#[derive(Clone, Debug)]
enum Moving {
    Transition(Transition<f64>),
    /// Each segment's motion, in order, from its start (after its wait): the value before
    /// the first's start is `before`.
    Segments {
        before: f64,
        parts: Vec<(MonoTime, Anim<f64>)>,
    },
    /// The interaction holds the channel: its value is the reading's.
    Held(Reading),
}

/// A driven value.
#[derive(Clone, Debug)]
pub(crate) struct Driven {
    moving: Moving,
    /// The value it rests at: where a release returns.
    rest: f64,
    /// How it returns from a hold (its motion's animation; a segments' last one, timed).
    back: Animation,
    precision: Precision,
}

/// One segment as the start resolved it: its wait, its move, its target value and curve.
#[derive(Clone, Debug)]
pub(crate) struct Segment {
    pub(crate) delay: Duration,
    pub(crate) duration: Duration,
    pub(crate) to: f64,
    pub(crate) curve: Curve,
}

/// Where a channel was when another effect took it over.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Taken {
    pub(crate) value: f64,
    pub(crate) velocity: f64,
}

impl Driven {
    /// A value moving from `from` (at `velocity`, a second) to `to` as `animation` has it
    /// from `start`; Carried (`carry`) it goes on from the value and velocity it takes over
    /// (`Anim::continuing` even still).
    pub(crate) fn animated(
        animation: &Animation,
        from: f64,
        velocity: f64,
        to: f64,
        start: MonoTime,
        precision: Precision,
        carry: bool,
    ) -> Self {
        let transition = if carry {
            Transition::carry(animation, from, velocity, to, start, precision)
        } else {
            Transition::new(animation, from, velocity, to, start, precision)
        };
        Self {
            moving: Moving::Transition(transition),
            rest: to,
            back: animation.clone(),
            precision,
        }
    }

    /// A value moving through `segments` from `start`. Fresh, it starts at `from` (moving at
    /// `velocity` where the first segment waits for nothing); Carried, it heads straight for
    /// the last segment's target over the last one's time and curve, from the value and
    /// velocity it takes over (an interruption drops the sequence's middle: J-6157).
    pub(crate) fn segments(
        segments: &[Segment],
        from: f64,
        velocity: f64,
        start: MonoTime,
        precision: Precision,
        carry: bool,
    ) -> Self {
        let last = segments.last().cloned().unwrap_or(Segment {
            delay: Duration::ZERO,
            duration: Duration::ZERO,
            to: from,
            curve: Curve::Linear,
        });
        let back = Animation::Timed {
            duration_ms: millis(last.duration),
            curve: Some(last.curve.clone()),
        };
        if carry {
            let anim = Anim::continuing(
                from,
                velocity,
                last.to,
                start,
                last.duration,
                last.curve.clone(),
            );
            return Self {
                moving: Moving::Segments {
                    before: from,
                    parts: vec![(start, anim)],
                },
                rest: last.to,
                back,
                precision,
            };
        }
        let mut parts = Vec::with_capacity(segments.len());
        let (mut at, mut value) = (start, from);
        for (i, segment) in segments.iter().enumerate() {
            at = at.checked_add(segment.delay).unwrap_or(at);
            let anim = if i == 0 && segment.delay.is_zero() && velocity != 0.0 {
                Anim::continuing(
                    value,
                    velocity,
                    segment.to,
                    at,
                    segment.duration,
                    segment.curve.clone(),
                )
            } else {
                Anim::new(
                    value,
                    segment.to,
                    at,
                    segment.duration,
                    segment.curve.clone(),
                )
            };
            parts.push((at, anim));
            at = at.checked_add(segment.duration).unwrap_or(at);
            value = segment.to;
        }
        Self {
            moving: Moving::Segments {
                before: from,
                parts,
            },
            rest: last.to,
            back,
            precision,
        }
    }

    /// The value at `t`.
    pub(crate) fn sample(&self, t: MonoTime) -> f64 {
        match &self.moving {
            Moving::Transition(transition) => transition.sample(t),
            Moving::Segments { before, parts } => match current(parts, t) {
                Some(anim) => anim.sample(t),
                None => *before,
            },
            Moving::Held(reading) => reading.value,
        }
    }

    /// The velocity at `t`, a second.
    pub(crate) fn velocity(&self, t: MonoTime) -> f64 {
        let v = match &self.moving {
            Moving::Transition(transition) => transition.velocity(t),
            Moving::Segments { parts, .. } => current(parts, t)
                .filter(|anim| !anim.is_done(t))
                .map_or(0.0, |anim| anim.velocity(t)),
            Moving::Held(reading) => reading.rate,
        };
        if v.is_finite() { v } else { 0.0 }
    }

    /// Where it was at `t`, for an effect that takes it over.
    pub(crate) fn taken(&self, t: MonoTime) -> Taken {
        Taken {
            value: self.sample(t),
            velocity: self.velocity(t),
        }
    }

    /// Whether it rests at simulation time `sim_now` (a held one never does).
    pub(crate) fn is_done(&self, sim_now: MonoTime) -> bool {
        match &self.moving {
            Moving::Transition(transition) => transition.is_done(sim_now),
            Moving::Segments { parts, .. } => {
                parts.last().is_none_or(|(_, anim)| anim.is_done(sim_now))
            }
            Moving::Held(_) => false,
        }
    }

    /// The interaction holds it at `reading` (its binding's stages applied).
    pub(crate) fn hold(&mut self, reading: Reading) {
        self.moving = Moving::Held(reading);
    }

    /// The interaction let it go at `t`: it returns to its rest value from the reading, at
    /// the reading's rate (`cancel`: still), carried as an interruption is (a timed return
    /// starts at the rate even at zero, not on its curve's start slope).
    pub(crate) fn release(&mut self, t: MonoTime, cancel: bool) {
        let Moving::Held(reading) = self.moving else {
            return;
        };
        let rate = if cancel || !reading.rate.is_finite() {
            0.0
        } else {
            reading.rate
        };
        self.moving = Moving::Transition(Transition::carry(
            &self.back,
            reading.value,
            rate,
            self.rest,
            t,
            self.precision,
        ));
    }
}

/// The segment that moves at `t`, or the last that ended by then; `None` before the first.
fn current(parts: &[(MonoTime, Anim<f64>)], t: MonoTime) -> Option<&Anim<f64>> {
    let started = parts.partition_point(|(start, _)| *start <= t);
    started.checked_sub(1).map(|i| &parts[i].1)
}

/// `d` in whole ms, at most `u32::MAX`.
fn millis(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
