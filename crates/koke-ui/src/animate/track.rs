// SPDX-License-Identifier: GPL-3.0-or-later
//! A track played after its trigger ([`TrackPlay`]) and how a track's value lays over the
//! values under it ([`MotionValue::overlay`]).

use std::time::Duration;

use koke_anim::{Anim, Curve};
use koke_time::MonoTime;

use super::values::Values;
use crate::limits::{MAX_REPEAT, MAX_SEGMENT_MS};
use crate::motion::{MotionValue, Segment, Track};
use crate::scene::{Look, multiply};
use crate::style::{Color, Vec2};

/// The property a track moves.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MotionKind {
    /// [`MotionValue::Offset`].
    Offset,
    /// [`MotionValue::Scale`].
    Scale,
    /// [`MotionValue::Rotation`].
    Rotation,
    /// [`MotionValue::Opacity`].
    Opacity,
    /// [`MotionValue::Tint`].
    Tint,
}

impl MotionKind {
    /// The value that changes nothing (a node's before any track of the property).
    pub fn identity(self) -> MotionValue {
        match self {
            MotionKind::Offset => MotionValue::Offset(Vec2 { x: 0.0, y: 0.0 }),
            MotionKind::Scale => MotionValue::Scale(Vec2 { x: 1.0, y: 1.0 }),
            MotionKind::Rotation => MotionValue::Rotation(0.0),
            MotionKind::Opacity => MotionValue::Opacity(1.0),
            MotionKind::Tint => MotionValue::Tint(Color::WHITE),
        }
    }

    /// The value of `values`, clamped to the property's range (ADR-031 decision 14).
    fn value(self, values: Values<4>) -> MotionValue {
        let [a, b, ..] = values.0;
        let pair = |lo: f64, hi: f64| Vec2 {
            x: within(a, lo, hi),
            y: within(b, lo, hi),
        };
        match self {
            MotionKind::Offset => MotionValue::Offset(pair(-OFFSET, OFFSET)),
            MotionKind::Scale => MotionValue::Scale(pair(0.0, MAX_SCALE)),
            MotionKind::Rotation => MotionValue::Rotation(within(a, -ROTATION, ROTATION)),
            MotionKind::Opacity => MotionValue::Opacity(within(a, 0.0, 1.0)),
            MotionKind::Tint => MotionValue::Tint(values.color()),
        }
    }
}

/// The ranges of a track's values and of the style's transform (m6-plan 4.3).
const OFFSET: f64 = 256.0;
const MAX_SCALE: f64 = 4.0;
const ROTATION: f64 = 3600.0;

/// `v` in `lo..=hi`, as `f32`; one that is not a number is `lo`.
fn within(v: f64, lo: f64, hi: f64) -> f32 {
    if v.is_nan() {
        lo as f32
    } else {
        v.clamp(lo, hi) as f32
    }
}

impl MotionValue {
    /// The property it moves.
    pub fn kind(self) -> MotionKind {
        match self {
            MotionValue::Offset(_) => MotionKind::Offset,
            MotionValue::Scale(_) => MotionKind::Scale,
            MotionValue::Rotation(_) => MotionKind::Rotation,
            MotionValue::Opacity(_) => MotionKind::Opacity,
            MotionValue::Tint(_) => MotionKind::Tint,
        }
    }

    /// Lays it over `look` (the value of an implicit animation or a binding): an offset and
    /// a rotation add, a scale, an opacity and a tint multiply; the sums are clamped to the
    /// style's ranges.
    pub fn overlay(self, look: &mut Look) {
        let f = f64::from;
        match self {
            MotionValue::Offset(v) => {
                look.offset = Vec2 {
                    x: within(f(look.offset.x) + f(v.x), -OFFSET, OFFSET),
                    y: within(f(look.offset.y) + f(v.y), -OFFSET, OFFSET),
                }
            }
            MotionValue::Scale(v) => {
                look.scale = Vec2 {
                    x: within(f(look.scale.x) * f(v.x), 0.0, MAX_SCALE),
                    y: within(f(look.scale.y) * f(v.y), 0.0, MAX_SCALE),
                }
            }
            MotionValue::Rotation(r) => {
                look.rotation = within(f(look.rotation) + f(r), -ROTATION, ROTATION)
            }
            MotionValue::Opacity(o) => look.opacity = within(f(look.opacity) * f(o), 0.0, 1.0),
            MotionValue::Tint(c) => look.tint = multiply(look.tint, c),
        }
    }

    /// As the numbers a track moves.
    fn values(self) -> Values<4> {
        let f = f64::from;
        match self {
            MotionValue::Offset(v) | MotionValue::Scale(v) => Values([f(v.x), f(v.y), 0.0, 0.0]),
            MotionValue::Rotation(v) | MotionValue::Opacity(v) => Values([f(v), 0.0, 0.0, 0.0]),
            MotionValue::Tint(c) => Values::of_color(c),
        }
    }
}

/// One property's track, started by its trigger (the table of [`crate::animate`]).
#[derive(Clone, Debug, PartialEq)]
pub struct TrackPlay {
    kind: MotionKind,
    segments: Vec<Step>,
    rounds: u32,
    start: MonoTime,
    from: Values<4>,
    velocity: Values<4>,
}

/// A segment as played: its numbers clamped.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    delay: Duration,
    duration: Duration,
    to: Values<4>,
    curve: Curve,
}

impl Step {
    fn of(segment: &Segment) -> Self {
        let ms = |v: u32| Duration::from_millis(u64::from(v.min(MAX_SEGMENT_MS)));
        Self {
            delay: ms(segment.delay_ms),
            duration: ms(segment.duration_ms),
            to: segment.value.values(),
            curve: segment.curve.clone().unwrap_or(Curve::Linear),
        }
    }
}

/// Where a time falls on a play.
enum Place<'a> {
    /// Before the trigger.
    Before,
    /// In a step (its wait included), which starts to move at `moves` from `from`.
    In {
        step: &'a Step,
        moves: MonoTime,
        from: Values<4>,
        first: bool,
    },
    /// Past the last round.
    Done,
}

impl TrackPlay {
    /// A property held at `value` (a track that ended, or one stopped by a new motion).
    pub fn held(value: MotionValue) -> Self {
        Self {
            kind: value.kind(),
            segments: Vec::new(),
            rounds: 1,
            start: MonoTime::ORIGIN,
            from: value.values(),
            velocity: Values([0.0; 4]),
        }
    }

    /// `track` started at `at` (its trigger's time on the simulation clock), from the value
    /// and the velocity `before` has at `at` (the property's play until then; `None`, or a
    /// play of another property: the identity, still). `None` when the track has no
    /// segment.
    pub fn start(track: &Track, at: MonoTime, before: Option<&TrackPlay>) -> Option<Self> {
        let kind = track.segments.first()?.value.kind();
        let (from, velocity) = match before {
            Some(play) if play.kind == kind => (play.sample(at).values(), play.velocity(at)),
            _ => (kind.identity().values(), Values([0.0; 4])),
        };
        Some(Self {
            kind,
            segments: track.segments.iter().map(Step::of).collect(),
            rounds: track.repeat.unwrap_or(1).clamp(1, MAX_REPEAT),
            start: at,
            from,
            velocity,
        })
    }

    /// Held at its value at `t` (`set_motion` stops a running track there).
    pub fn held_at(&self, t: MonoTime) -> Self {
        Self::held(self.sample(t))
    }

    /// The property it moves.
    pub fn kind(&self) -> MotionKind {
        self.kind
    }

    /// Its value at `t` (a frame's target presentation time), clamped to the property's
    /// range.
    pub fn sample(&self, t: MonoTime) -> MotionValue {
        let values = match self.place(t) {
            Place::Before => self.from,
            Place::In {
                step,
                moves,
                from,
                first,
            } => self.anim(step, moves, from, first).sample(t),
            Place::Done => self.end(),
        };
        self.kind.value(values)
    }

    /// Its velocity at `t`, per second, of the values [`Values`] holds.
    pub(crate) fn velocity(&self, t: MonoTime) -> Values<4> {
        match self.place(t) {
            Place::In {
                step,
                moves,
                from,
                first,
            } => self.anim(step, moves, from, first).velocity(t),
            Place::Before | Place::Done => Values([0.0; 4]),
        }
    }

    /// Whether it has ended at simulation time `sim_now` (it keeps its end value).
    pub fn is_done(&self, sim_now: MonoTime) -> bool {
        matches!(self.place(sim_now), Place::Done)
    }

    /// The value it ends at.
    fn end(&self) -> Values<4> {
        self.segments.last().map_or(self.from, |s| s.to)
    }

    /// A step's move from `from` at `moves`: the first of the first round takes the
    /// velocity over when it waits no delay (where its curve allows: `Anim::continuing`).
    fn anim(&self, step: &Step, moves: MonoTime, from: Values<4>, first: bool) -> Anim<Values<4>> {
        let curve = step.curve.clone();
        if first && step.delay.is_zero() && self.velocity != Values([0.0; 4]) {
            Anim::continuing(from, self.velocity, step.to, moves, step.duration, curve)
        } else {
            Anim::new(from, step.to, moves, step.duration, curve)
        }
    }

    fn place(&self, t: MonoTime) -> Place<'_> {
        let Some(elapsed) = t.checked_duration_since(self.start) else {
            return Place::Before;
        };
        let round: Duration = self.segments.iter().map(|s| s.delay + s.duration).sum();
        let total = round * self.rounds;
        if self.segments.is_empty() || elapsed >= total {
            return Place::Done;
        }
        let n = u32::try_from(elapsed.as_nanos() / round.as_nanos()).expect("under the rounds");
        let mut offset = elapsed - round * n;
        let mut from = self.from;
        let mut moves = later(self.start, round * n);
        for (i, step) in self.segments.iter().enumerate() {
            let length = step.delay + step.duration;
            moves = later(moves, step.delay);
            if offset < length {
                return Place::In {
                    step,
                    moves,
                    from,
                    first: n == 0 && i == 0,
                };
            }
            offset -= length;
            moves = later(moves, step.duration);
            from = step.to;
        }
        Place::Done
    }
}

/// `d` after `t` (the clock's end past it).
fn later(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d)
        .unwrap_or(MonoTime::from_since_origin(Duration::MAX))
}
