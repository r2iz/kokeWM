// SPDX-License-Identifier: GPL-3.0-or-later
//! Duration animations along easing curves.

use std::time::Duration;

use koke_anim::{Anim, CubicBezier, Curve, VectorSpace};
use koke_geom::{GlobalLogical, Point};
use koke_time::MonoTime;
use proptest::prelude::*;

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn at_ns(ns: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_nanos(ns))
}

const START: u64 = 1_000;
const LENGTH: Duration = Duration::from_millis(400);

#[test]
fn an_animation_holds_its_ends_outside_its_duration() {
    for curve in [Curve::wf_linear(), Curve::wf_circle(), Curve::wf_sigmoid()] {
        let anim = Anim::new(2.0, 10.0, at_ms(START), LENGTH, curve.clone());
        assert_eq!(anim.sample(at_ms(0)), 2.0, "{curve:?}");
        assert_eq!(anim.velocity(at_ms(0)), 0.0, "{curve:?}");
        // The end is exact even where the curve's float value at 1 is not.
        assert_eq!(anim.sample(at_ms(START + 400)), 10.0, "{curve:?}");
        assert_eq!(anim.sample(at_ms(START + 10_000)), 10.0, "{curve:?}");
        assert_eq!(anim.velocity(at_ms(START + 400)), 0.0, "{curve:?}");
    }
}

#[test]
fn an_animation_follows_its_curve() {
    let anim = Anim::new(2.0, 10.0, at_ms(START), LENGTH, Curve::wf_linear());
    assert_eq!(anim.sample(at_ms(START + 100)), 4.0);
    assert!((anim.velocity(at_ms(START + 100)) - 20.0).abs() < 1e-9);
    let circle = Anim::new(0.0, 1.0, at_ms(START), LENGTH, Curve::wf_circle());
    let quarter = circle.sample(at_ms(START + 100));
    assert!((quarter - (2.0 * 0.25 - 0.25 * 0.25f64).sqrt()).abs() < 1e-3);
    // Wayfire's sigmoid starts a little above zero, as Wayfire's animations do.
    let sigmoid = Anim::new(0.0, 100.0, at_ms(START), LENGTH, Curve::wf_sigmoid());
    assert!((sigmoid.sample(at_ms(START)) - 0.2478752176666358).abs() < 1e-9);
}

#[test]
fn an_animation_is_done_on_the_simulation_clock_at_its_end() {
    let anim = Anim::new(0.0, 1.0, at_ms(START), LENGTH, Curve::wf_linear());
    let end = at_ms(START + 400).since_origin().as_nanos() as u64;
    assert!(!anim.is_done(at_ns(end - 1)));
    assert!(anim.is_done(at_ns(end)));
    assert!(!anim.is_done(at_ms(0)));
    let instant = Anim::new(0.0, 1.0, at_ms(START), Duration::ZERO, Curve::wf_linear());
    assert!(instant.is_done(at_ms(START)));
    assert_eq!(instant.sample(at_ms(START)), 1.0);
}

#[test]
fn a_jump_puts_the_animation_at_its_end() {
    let mut anim = Anim::new(0.0, 1.0, at_ms(START), LENGTH, Curve::wf_sigmoid());
    anim.jump();
    assert_eq!(anim.sample(at_ms(START)), 1.0);
    assert_eq!(anim.sample(at_ms(START + 50)), 1.0);
    assert_eq!(anim.velocity(at_ms(START + 50)), 0.0);
    assert!(anim.is_done(at_ms(START)));
}

#[test]
fn points_animate_too() {
    let from: Point<f64, GlobalLogical> = Point::new(0.0, 100.0);
    let to = Point::new(200.0, 0.0);
    let anim = Anim::new(from, to, at_ms(START), LENGTH, Curve::wf_linear());
    assert_eq!(anim.sample(at_ms(START + 200)), Point::new(100.0, 50.0));
    let v = anim.velocity(at_ms(START + 200));
    assert!((v.x() - 500.0).abs() < 1e-9 && (v.y() + 250.0).abs() < 1e-9);
}

fn bezier(x1: f64, y1: f64, x2: f64, y2: f64) -> Curve {
    Curve::CubicBezier(CubicBezier::new(x1, y1, x2, y2).unwrap())
}

/// CSS's `ease-out` and the identity Bézier: a control on the start, where x′ and y′ vanish.
fn control_on_start_curves() -> impl Strategy<Value = Curve> {
    prop_oneof![
        Just(bezier(0.0, 0.0, 0.58, 1.0)),
        Just(bezier(0.0, 0.0, 1.0, 1.0)),
    ]
}

/// Curves whose start is not vertical (a Bézier with x1 = 0 and y1 ≠ 0 is).
fn finite_start_curves() -> impl Strategy<Value = Curve> {
    prop_oneof![
        Just(Curve::wf_linear()),
        Just(Curve::wf_sigmoid()),
        control_on_start_curves(),
        (0.0f64..1.0, -1.0f64..2.0, 0.0f64..1.0, -1.0f64..2.0)
            .prop_map(|(x1, y1, x2, y2)| bezier(x1, y1, x2, y2))
            .prop_filter("a vertical start", |curve| curve.slope(0.0).is_finite()),
    ]
}

/// Curves whose start bends slowly enough for a 10 ns step to measure its slope to 1e-3:
/// near x1 = 0 a Bézier's slope changes over a span of u that shrinks with x1.
fn gently_starting_curves() -> impl Strategy<Value = Curve> {
    prop_oneof![
        Just(Curve::wf_linear()),
        Just(Curve::wf_sigmoid()),
        control_on_start_curves(),
        (0.05f64..1.0, -1.0f64..2.0, 0.0f64..1.0, -1.0f64..2.0)
            .prop_map(|(x1, y1, x2, y2)| bezier(x1, y1, x2, y2)),
    ]
}

/// Curves with a continuous derivative (a table's slope jumps at its knots).
fn smooth_curves() -> impl Strategy<Value = Curve> {
    prop_oneof![
        Just(Curve::wf_linear()),
        control_on_start_curves(),
        (0.0f64..1.0, -1.0f64..2.0, 0.0f64..1.0, -1.0f64..2.0)
            .prop_map(|(x1, y1, x2, y2)| bezier(x1, y1, x2, y2)),
    ]
}

fn close<T: VectorSpace>(a: T, b: T, scale: f64) -> bool {
    a.sub(b).length() <= 1e-6 * scale.max(1.0)
}

proptest! {
    /// A retarget keeps the value and the velocity where the curve's start is not vertical,
    /// also on a curve that does not start at 0 (Wayfire's sigmoid).
    #[test]
    fn a_retarget_keeps_value_and_velocity(
        curve in finite_start_curves(),
        from in -1000.0f64..1000.0,
        to in -1000.0f64..1000.0,
        new_to in -1000.0f64..1000.0,
        length_ms in 1u64..2000,
        at in 0.0f64..1.2,
    ) {
        let length = Duration::from_millis(length_ms);
        let mut anim = Anim::new(from, to, at_ms(START), length, curve);
        let t = at_ns(at_ms(START).since_origin().as_nanos() as u64
            + (length.as_nanos() as f64 * at) as u64);
        let (value, velocity) = (anim.sample(t), anim.velocity(t));
        anim.retarget(new_to, t);
        prop_assert!(close(anim.sample(t), value, value.abs()), "{} vs {value}", anim.sample(t));
        prop_assert!(close(anim.velocity(t), velocity, velocity.abs()),
            "{} vs {velocity}", anim.velocity(t));
        let end = t.checked_add(length).unwrap();
        prop_assert_eq!(anim.sample(end), new_to);
        prop_assert!(anim.is_done(end));
    }

    /// Right after a retarget the sampled value moves at the velocity it had before: the
    /// velocity is checked against the samples, not against itself.
    #[test]
    fn a_retarget_keeps_the_sampled_velocity(
        curve in gently_starting_curves(),
        from in -1000.0f64..1000.0,
        to in -1000.0f64..1000.0,
        new_to in -1000.0f64..1000.0,
        length_ms in 100u64..2000,
        at in 0.0f64..1.2,
    ) {
        let length = Duration::from_millis(length_ms);
        let mut anim = Anim::new(from, to, at_ms(START), length, curve);
        let t = at_ns(at_ms(START).since_origin().as_nanos() as u64
            + (length.as_nanos() as f64 * at) as u64);
        let (value, velocity) = (anim.sample(t), anim.velocity(t));
        anim.retarget(new_to, t);
        let h = Duration::from_nanos(10);
        let sampled = (anim.sample(t.checked_add(h).unwrap()) - anim.sample(t)) / h.as_secs_f64();
        let speed = (new_to - value).abs() / length.as_secs_f64();
        prop_assert!((sampled - velocity).abs() <= 1e-3 * velocity.abs().max(speed).max(1.0),
            "{sampled} vs {velocity}");
    }

    /// Where the curve's start is vertical (Wayfire's circle), a retarget keeps the value.
    #[test]
    fn a_retarget_on_a_vertical_start_keeps_the_value(
        from in -1000.0f64..1000.0,
        to in -1000.0f64..1000.0,
        new_to in -1000.0f64..1000.0,
        at in 0.0f64..1.2,
    ) {
        let mut anim = Anim::new(from, to, at_ms(START), LENGTH, Curve::wf_circle());
        let t = at_ns(at_ms(START).since_origin().as_nanos() as u64
            + (LENGTH.as_nanos() as f64 * at) as u64);
        let value = anim.sample(t);
        anim.retarget(new_to, t);
        prop_assert!(close(anim.sample(t), value, value.abs()));
        prop_assert!(anim.velocity(t.checked_add(Duration::from_millis(1)).unwrap()).is_finite());
        prop_assert_eq!(anim.sample(t.checked_add(LENGTH).unwrap()), new_to);
    }

    /// A new transition that goes on from another's motion (a window's next transition,
    /// of another duration and curve: ADR-027 decision 1) starts at its value and velocity
    /// and ends at its own target.
    #[test]
    fn a_continuing_animation_starts_with_the_motion_it_takes_over(
        curve in finite_start_curves(),
        value in -1000.0f64..1000.0,
        velocity in -5000.0f64..5000.0,
        to in -1000.0f64..1000.0,
        length_ms in 1u64..2000,
    ) {
        let length = Duration::from_millis(length_ms);
        let start = at_ms(START);
        let anim = Anim::continuing(value, velocity, to, start, length, curve);
        prop_assert!(close(anim.sample(start), value, value.abs()), "{} vs {value}",
            anim.sample(start));
        prop_assert!(close(anim.velocity(start), velocity, velocity.abs()),
            "{} vs {velocity}", anim.velocity(start));
        let end = start.checked_add(length).unwrap();
        prop_assert_eq!(anim.sample(end), to);
        prop_assert!(anim.is_done(end));
    }

    /// The velocity is the derivative of the value.
    #[test]
    fn the_velocity_is_the_derivative_of_the_value(
        curve in smooth_curves(),
        from in -1000.0f64..1000.0,
        to in -1000.0f64..1000.0,
        at in 0.01f64..0.99,
    ) {
        let anim = Anim::new(from, to, at_ms(START), LENGTH, curve);
        let t = at_ns(at_ms(START).since_origin().as_nanos() as u64
            + (LENGTH.as_nanos() as f64 * at) as u64);
        let h = Duration::from_nanos(1_000);
        let numeric = (anim.sample(t.checked_add(h).unwrap())
            - anim.sample(at_ns(t.since_origin().as_nanos() as u64 - 1_000))) / 2e-6;
        let v = anim.velocity(t);
        prop_assert!((v - numeric).abs() <= 1e-2 * v.abs().max(numeric.abs()).max(1.0),
            "{v} vs {numeric}");
    }
}
