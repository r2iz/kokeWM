// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of a driven value's return from a hold (m7-plan 4.4's Returning).

use std::time::Duration;

use koke_anim::{CubicBezier, Curve};
use koke_time::MonoTime;
use koke_ui::Animation;
use koke_ui::animate::{Precision, Reading};

use super::{Driven, Segment};

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn curves() -> [Curve; 2] {
    [
        Curve::Linear,
        Curve::CubicBezier(CubicBezier::new(0.25, 0.1, 0.25, 1.0).unwrap()),
    ]
}

/// The timed values a hold may take: an animated one, and segments (whose return is the last
/// segment's, timed).
fn timed_values(curve: &Curve) -> [(&'static str, Driven); 2] {
    let animation = Animation::Timed {
        duration_ms: 200,
        curve: Some(curve.clone()),
    };
    let segment = |to: f64| Segment {
        delay: Duration::ZERO,
        duration: Duration::from_millis(200),
        to,
        curve: curve.clone(),
    };
    [
        (
            "animated",
            Driven::animated(
                &animation,
                0.0,
                0.0,
                1.0,
                at_ms(0),
                Precision::Fraction,
                false,
            ),
        ),
        (
            "segments",
            Driven::segments(
                &[segment(0.5), segment(1.0)],
                0.0,
                0.0,
                at_ms(0),
                Precision::Fraction,
                false,
            ),
        ),
    ]
}

/// CX4-3: a release at a rate of zero (a cancel, or an interaction let go still) returns a timed
/// value from where the hold left it at a velocity of zero, as a release at any rate goes on
/// from its rate: no jump in the velocity to the curve's start slope.
#[test]
fn a_timed_value_released_still_returns_from_a_velocity_of_zero() {
    for curve in curves() {
        for cancel in [true, false] {
            for (name, mut driven) in timed_values(&curve) {
                driven.hold(Reading {
                    value: 0.8,
                    rate: if cancel { 3.0 } else { 0.0 },
                });
                let t = at_ms(1000);
                driven.release(t, cancel);
                let case = format!("{name}, {curve:?}, cancel {cancel}");
                assert_eq!(driven.sample(t), 0.8, "{case}");
                assert!(
                    driven.velocity(t).abs() < 1e-9,
                    "{case}: {}",
                    driven.velocity(t)
                );
                let end = at_ms(1200);
                assert!(driven.is_done(end), "{case}");
                assert_eq!(driven.sample(end), 1.0, "{case}");
            }
        }
    }
}

/// A release at a rate goes on from it, whatever the curve's start slope.
#[test]
fn a_timed_value_released_moving_returns_at_its_rate() {
    for curve in curves() {
        for (name, mut driven) in timed_values(&curve) {
            driven.hold(Reading {
                value: 0.8,
                rate: -2.0,
            });
            let t = at_ms(1000);
            driven.release(t, false);
            let v = driven.velocity(t);
            assert!((v + 2.0).abs() < 1e-9, "{name}, {curve:?}: {v}");
        }
    }
}
