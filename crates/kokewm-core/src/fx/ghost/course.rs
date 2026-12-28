// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a ghost goes until its transition ends, told ahead: an output that shows nothing of it
//! yet asks for frames until the ghost comes to it, and one it never comes to asks for none.
//!
//! A course is of legs. The ghost is looked at where they meet, and is taken to go no further
//! between two of those places than half of what it goes there or in a leg beside (a curve that
//! swings, a motion that turns back), and as far as its corners swing out if it turns meanwhile.
//! One that keeps turning back may be anywhere: what it does between two places is not known.

use std::time::Duration;

use koke_geom::{GlobalLogical, Rect};
use koke_time::MonoTime;

/// The legs of a course.
const LEGS: usize = 16;
/// How often an edge or the turn of a ghost turns back at most, for its places to tell its way.
const TURNS_BACK: usize = 4;
/// A motion that has not ended by then is taken to have no end.
const LONGEST: Duration = Duration::from_secs(64);
/// How near its end is looked for: a part of a leg.
fn near_its_end(lasts: Duration) -> Duration {
    (lasts / (4 * LEGS as u32)).max(Duration::from_micros(1))
}

/// Where a ghost is drawn at one time.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct Stop {
    /// The bounds of what it draws; `None`: it draws nothing.
    pub(super) within: Option<Rect<f64, GlobalLogical>>,
    /// Its turn in its plane, in radians.
    pub(super) rotation: f64,
    /// How far its furthest corner lies from what it turns about; `None` if a turn swings its
    /// corners another way than round (it is tilted, or squeezed as it turns).
    pub(super) arm: Option<f64>,
}

impl Stop {
    /// Where nothing is drawn.
    pub(super) const NOWHERE: Self = Self {
        within: None,
        rotation: 0.0,
        arm: Some(0.0),
    };
}

/// Where a ghost goes ([`self`]).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Course(Vec<Leg>);

#[derive(Copy, Clone, Debug, PartialEq)]
struct Leg {
    /// `None`: it has no end.
    until: Option<MonoTime>,
    /// `None`: it may be anywhere.
    within: Option<Rect<f64, GlobalLogical>>,
}

impl Course {
    /// One that may be anywhere, for as long as it lasts.
    fn anywhere() -> Self {
        Self(vec![Leg {
            until: None,
            within: None,
        }])
    }

    /// The course of a ghost from `from` until `is_over`, which is where `stop` tells (asked at
    /// no time when it is over).
    pub(super) fn of(
        from: MonoTime,
        is_over: impl Fn(MonoTime) -> bool,
        mut stop: impl FnMut(MonoTime) -> Stop,
    ) -> Self {
        let Some((last, end)) = ends(from, is_over) else {
            return Self::anywhere();
        };
        let lasts = last.saturating_duration_since(from);
        let at = |leg: usize| from.checked_add(lasts.mul_f64(start_of(leg)));
        let mut stops: Vec<(MonoTime, Stop)> = (0..LEGS)
            .filter_map(at)
            .chain([last])
            .map(|t| (t, stop(t)))
            .collect();
        if let Some((until, _)) = stops.last_mut() {
            *until = end;
        }
        if keeps_turning_back(&stops) {
            return Self::anywhere();
        }
        let went: Vec<[f64; 4]> = (stops.windows(2))
            .map(|ends| gone(ends[0].1, ends[1].1))
            .collect();
        let legs = (stops.windows(2).enumerate()).filter_map(|(leg, ends)| {
            let beside = leg.saturating_sub(1)..(leg + 2).min(went.len());
            let furthest = |edge: usize| {
                went[beside.clone()]
                    .iter()
                    .map(|by| by[edge])
                    .fold(0.0, f64::max)
            };
            let [(_, a), (until, b)] = [ends[0], ends[1]];
            let both = match (a.within, b.within) {
                (Some(a), Some(b)) => hull(a, b),
                (one, other) => one.or(other),
            };
            let both = both?;
            let within = swing(a, b).and_then(|swing| {
                let [left, top, right, bottom] =
                    std::array::from_fn(|edge| furthest(edge) / 2.0 + swing);
                Rect::from_edges(
                    both.left() - left,
                    both.top() - top,
                    both.right() + right,
                    both.bottom() + bottom,
                )
                .ok()
            });
            Some(Leg {
                until: Some(until),
                within,
            })
        });
        Self(legs.collect())
    }

    /// Whether the ghost comes to `area` at `from` or after it.
    pub(super) fn comes_to(&self, area: &Rect<f64, GlobalLogical>, from: MonoTime) -> bool {
        self.0.iter().any(|leg| {
            leg.until.is_none_or(|until| until >= from)
                && leg.within.is_none_or(|within| within.intersects(area))
        })
    }
}

/// A time from `from` on when it is not over yet, or `from`, and one right after it
/// ([`near_its_end`]) when it is; `None`: none until [`LONGEST`].
fn ends(from: MonoTime, is_over: impl Fn(MonoTime) -> bool) -> Option<(MonoTime, MonoTime)> {
    let over = |after: Duration| from.checked_add(after).is_none_or(&is_over);
    let (mut last, mut end) = (Duration::ZERO, Duration::from_millis(4));
    while !over(end) {
        last = end;
        end = end.checked_mul(2).filter(|end| *end <= LONGEST)?;
    }
    while end - last > near_its_end(end) {
        let middle = last + (end - last) / 2;
        match over(middle) {
            true => end = middle,
            false => last = middle,
        }
    }
    Some((from.checked_add(last)?, from.checked_add(end)?))
}

/// What part of a course is past where leg `leg` starts. The legs are not of one length: a motion
/// in step with them would be found in one place each time.
fn start_of(leg: usize) -> f64 {
    const GOLDEN: f64 = 0.618_033_988_75;
    let aside = (leg as f64 * GOLDEN).fract() / 2.0 - 0.25;
    (leg as f64 + aside).max(0.0) / LEGS as f64
}

/// Whether an edge of what the ghost draws, or its turn, goes to and fro between `stops` more
/// than [`TURNS_BACK`] times.
fn keeps_turning_back(stops: &[(MonoTime, Stop)]) -> bool {
    /// Pixels, and radians: what is less is no motion.
    const STILL: f64 = 1e-3;
    let drawn = stops.iter().filter_map(|(_, stop)| {
        let at = stop.within?;
        Some([at.left(), at.top(), at.right(), at.bottom(), stop.rotation])
    });
    let drawn: Vec<[f64; 5]> = drawn.collect();
    (0..5).any(|of| {
        let went = drawn.windows(2).map(|ends| ends[1][of] - ends[0][of]);
        let went: Vec<f64> = went.filter(|by| by.abs() > STILL).collect();
        let back = went.windows(2).filter(|by| by[0] * by[1] < 0.0);
        back.count() > TURNS_BACK
    })
}

fn hull(
    a: Rect<f64, GlobalLogical>,
    b: Rect<f64, GlobalLogical>,
) -> Option<Rect<f64, GlobalLogical>> {
    let (left, top) = (a.left().min(b.left()), a.top().min(b.top()));
    let (right, bottom) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
    Rect::from_edges(left, top, right, bottom).ok()
}

/// How far each edge of what it draws goes from `a` to `b`.
fn gone(a: Stop, b: Stop) -> [f64; 4] {
    match (a.within, b.within) {
        (Some(a), Some(b)) => [
            a.left() - b.left(),
            a.top() - b.top(),
            a.right() - b.right(),
            a.bottom() - b.bottom(),
        ]
        .map(f64::abs),
        _ => [0.0; 4],
    }
}

/// How far a corner may swing past where it is at `a` and at `b` as it turns from the one to the
/// other; `None` if that is not known.
fn swing(a: Stop, b: Stop) -> Option<f64> {
    let turn = (b.rotation - a.rotation).abs();
    if turn == 0.0 {
        return Some(0.0);
    }
    let arm = a.arm?.max(b.arm?);
    Some(arm * (1.0 - (turn / 2.0).min(std::f64::consts::PI).cos()))
}

#[cfg(test)]
mod tests;
