// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of [`super`] (m8-stage5-freeze 1.4, judgment-log 132.3): a binding's chase of the value
//! driven (each start from the value drawn, a timed one with no velocity, an angle's from the
//! turn nearest the value driven) and its way back (a spin back from the value drawn with all
//! its turns, timed by its duration and its degrees up to the cap; without one, today's).

use std::time::Duration;

use koke_anim::{Curve, Lut};
use koke_time::MonoTime;

use super::Ending;
use crate::animate::{Precision, Reading, Transition};
use crate::limits::MAX_SEGMENT_MS;
use crate::motion::{
    Animation, BindTarget, Binding, BindingSource, InputComponent, SpinBack, SpringSpec,
};
use crate::style::Color;

const T0: MonoTime = MonoTime::from_since_origin(Duration::from_secs(1));

/// `ms` after [`T0`].
fn at(ms: u64) -> MonoTime {
    T0.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// A press's angle turning the rotation, with `chase` and `spin_back`.
fn turning(chase: Animation, spin_back: Option<SpinBack>) -> Binding {
    Binding {
        target: BindTarget::Rotation,
        source: BindingSource::Press,
        component: InputComponent::Angle,
        stages: Vec::new(),
        mix_to: Color::TRANSPARENT,
        chase,
        spin_back,
    }
}

fn timed(duration_ms: u32, curve: Option<Curve>) -> Animation {
    Animation::Timed { duration_ms, curve }
}

fn spin(duration_ms: u32, curve: Option<Curve>, ms_per_degree: f32) -> SpinBack {
    SpinBack {
        duration_ms,
        curve,
        ms_per_degree,
    }
}

fn drawn(value: f64, rate: f64) -> Reading {
    Reading { value, rate }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

const SPRING: SpringSpec = SpringSpec {
    response: 0.3,
    damping_fraction: 1.0,
};

/// A timed chase starts again from the value drawn along its curve from its start: the
/// velocity drawn is not carried on (unlike an implicit animation's interruption).
#[test]
fn a_timed_chase_starts_again_from_the_value_drawn_with_no_velocity() {
    let binding = turning(timed(120, None), None);
    let chase = binding.chase(drawn(30.0, 2000.0), 90.0, T0);
    assert_eq!(
        chase,
        Transition::new(&timed(120, None), 30.0, 0.0, 90.0, T0, Precision::Degrees)
    );
    assert_eq!(chase.sample(T0), 30.0);
    assert!(close(chase.velocity(T0), 500.0), "{}", chase.velocity(T0));
    assert!(close(chase.sample(at(60)), 60.0));
    assert_eq!(chase.sample(at(120)), 90.0);
    assert!(chase.is_done(at(120)) && !chase.is_done(at(119)));
}

/// A spring's chase starts with the velocity drawn.
#[test]
fn a_spring_chase_keeps_the_velocity_drawn() {
    let binding = turning(Animation::Spring(SPRING), None);
    let chase = binding.chase(drawn(30.0, 400.0), 90.0, T0);
    assert_eq!(
        chase,
        Transition::new(
            &Animation::Spring(SPRING),
            30.0,
            400.0,
            90.0,
            T0,
            Precision::Degrees
        )
    );
    assert!(close(chase.velocity(T0), 400.0), "{}", chase.velocity(T0));
}

/// A spring's chase takes on no velocity that is not finite (one drawn at a curve's vertical
/// start, a bezier's with x1 = 0 at a spin back's first instant): it starts still (judgment-log
/// 132.6's J-9095).
#[test]
fn a_spring_chase_takes_no_velocity_that_is_not_finite() {
    let binding = turning(Animation::Spring(SPRING), None);
    for rate in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        let chase = binding.chase(drawn(30.0, rate), 90.0, T0);
        assert_eq!(
            chase,
            Transition::new(
                &Animation::Spring(SPRING),
                30.0,
                0.0,
                90.0,
                T0,
                Precision::Degrees
            ),
            "{rate}"
        );
        assert!(chase.velocity(T0).is_finite(), "{rate}");
    }
}

/// An angle's chase starts from the value drawn moved by whole turns to the turn nearest the
/// value driven (across the wind-back past ±3240 it goes on, no spin); the other components'
/// from the value drawn.
#[test]
fn an_angle_s_chase_starts_from_the_turn_nearest_the_value_read() {
    let binding = turning(timed(120, None), None);
    let chase = binding.chase(drawn(3235.0, 0.0), 5.0, T0);
    assert!(close(chase.sample(T0), -5.0), "{}", chase.sample(T0));
    assert!(close(chase.sample(at(60)), 0.0), "{}", chase.sample(at(60)));
    assert_eq!(chase.target(), 5.0);
    let offset = Binding {
        target: BindTarget::OffsetX,
        component: InputComponent::X,
        ..binding
    };
    let chase = offset.chase(drawn(200.0, 0.0), 5.0, T0);
    assert_eq!(chase.sample(T0), 200.0);
}

/// Without a chase the value driven is drawn.
#[test]
fn no_chase_draws_the_value_read() {
    let binding = turning(Animation::None, None);
    assert_eq!(
        binding.chase(drawn(30.0, 500.0), 90.0, T0),
        Transition::still(90.0)
    );
}

/// A chase that starts at the value driven (a whole turn from it is the same) and still stays
/// still, so that no frame is asked for while the input does not change; a spring's that
/// moves still moves.
#[test]
fn a_chase_at_the_value_driven_and_still_stays_still() {
    let binding = turning(timed(120, None), None);
    let chase = binding.chase(drawn(450.0, 0.0), 90.0, T0);
    assert_eq!(chase, Transition::still(90.0));
    assert!(chase.is_done(T0));
    let spring = turning(Animation::Spring(SPRING), None);
    let chase = spring.chase(drawn(90.0, 100.0), 90.0, T0);
    assert!(!chase.is_done(T0), "{chase:?}");
}

/// A spin back goes back from the value drawn with all its turns, with no velocity carried,
/// along its curve (a table's values above 1 kept: it goes past the declared value).
#[test]
fn a_spin_back_goes_back_from_the_value_drawn_with_all_its_turns() {
    let binding = turning(Animation::None, Some(spin(200, None, 400.0 / 960.0)));
    let back = binding.going_back(
        drawn(1080.0, 300.0),
        0.0,
        T0,
        Ending::Release,
        SpringSpec::SMOOTH,
    );
    assert_eq!(back.sample(T0), 1080.0);
    assert!(
        close(back.velocity(T0), -1080.0 / 0.65),
        "{}",
        back.velocity(T0)
    );
    assert!(
        close(back.sample(at(325)), 540.0),
        "{}",
        back.sample(at(325))
    );
    assert!(!back.is_done(at(649)));
    assert_eq!(back.sample(at(650)), 0.0);
    assert!(back.is_done(at(650)));
    let past = Curve::Lut(Lut::new(&[0.0, 1.05, 1.0]).expect("a table"));
    let binding = turning(Animation::None, Some(spin(200, Some(past), 400.0 / 960.0)));
    let back = binding.going_back(
        drawn(1080.0, 0.0),
        0.0,
        T0,
        Ending::Release,
        SpringSpec::SMOOTH,
    );
    assert!(
        close(back.sample(at(325)), -54.0),
        "{}",
        back.sample(at(325))
    );
}

/// A spin back lasts its duration and its milliseconds for each degree it goes back, rounded,
/// at most [`MAX_SEGMENT_MS`].
#[test]
fn a_spin_back_lasts_its_duration_and_its_milliseconds_per_degree_up_to_the_cap() {
    let binding = turning(Animation::None, Some(spin(200, None, 400.0 / 960.0)));
    for (from, to, ms) in [
        (360.0, 0.0, 350),
        (1080.0, 0.0, 650),
        (1800.0, 0.0, 950),
        (3240.0, 0.0, 1550),
        (-3240.0, 0.0, 1550),
        (370.0, 10.0, 350),
    ] {
        let back = binding.going_back(
            drawn(from, 0.0),
            to,
            T0,
            Ending::Release,
            SpringSpec::SMOOTH,
        );
        assert!(
            !back.is_done(at(ms - 1)) && back.is_done(at(ms)),
            "{from} to {to}: {ms} ms"
        );
    }
    let slow = turning(Animation::None, Some(spin(200, None, 10.0)));
    let back = slow.going_back(
        drawn(3240.0, 0.0),
        0.0,
        T0,
        Ending::Release,
        SpringSpec::SMOOTH,
    );
    let cap = u64::from(MAX_SEGMENT_MS);
    assert!(!back.is_done(at(cap - 1)) && back.is_done(at(cap)));
}

/// A cancel spins back as a release does (neither carries a rate).
#[test]
fn a_cancel_spins_back_alike() {
    let binding = turning(Animation::None, Some(spin(200, None, 0.5)));
    let release = binding.going_back(drawn(1080.0, 300.0), 0.0, T0, Ending::Release, SPRING);
    let cancel = binding.going_back(drawn(1080.0, 300.0), 0.0, T0, Ending::Cancel, SPRING);
    assert_eq!(release, cancel);
}

/// Without a spin back the way back is today's: from the turn nearest the declared value on
/// the spring given, with the rate at a release and still at a cancel (J-8582).
#[test]
fn without_a_spin_back_the_way_back_is_today_s() {
    let binding = turning(timed(120, None), None);
    let from = drawn(725.0, 30.0);
    let returned = binding.return_from(from, 0.0);
    assert_eq!(
        binding.going_back(from, 0.0, T0, Ending::Release, SpringSpec::SNAPPY),
        returned.release(0.0, T0, SpringSpec::SNAPPY, Precision::Degrees)
    );
    assert_eq!(
        binding.going_back(from, 0.0, T0, Ending::Cancel, SpringSpec::SNAPPY),
        returned.cancel(0.0, T0, SpringSpec::SNAPPY, Precision::Degrees)
    );
}

/// A binding takes its way back over (and chases) as its chase and spin back have it; a chase
/// of none is no chase.
#[test]
fn takes_over_is_a_chase_or_a_spin_back() {
    let plain = turning(Animation::None, None);
    assert!(!plain.chases() && !plain.takes_over());
    let chased = turning(timed(120, None), None);
    assert!(chased.chases() && chased.takes_over());
    let sprung = turning(Animation::Spring(SPRING), None);
    assert!(sprung.chases() && sprung.takes_over());
    let spun = turning(Animation::None, Some(spin(200, None, 0.0)));
    assert!(!spun.chases() && spun.takes_over());
}

/// The chase's lag at a steady rate, started again at each input (1 kHz) from the value drawn:
/// a timed one of 120 ms along a 64-value table of `1 − (1 − u)⁵` lags about a fifth of its
/// duration (judgment-log 132.4's OutQuint).
#[test]
fn at_a_steady_input_rate_a_timed_out_quint_chase_lags_a_fifth_of_its_duration() {
    let table: Vec<f64> = (0..64)
        .map(|i| 1.0 - (1.0 - f64::from(i) / 63.0).powi(5))
        .collect();
    let curve = Curve::Lut(Lut::new(&table).expect("a table"));
    let binding = turning(timed(120, Some(curve)), None);
    let rate = 100.0;
    let mut chase = Transition::still(0.0);
    let mut lag_ms = 0.0;
    for ms in 0..=2000_u32 {
        let t = at(u64::from(ms));
        let driven = rate * f64::from(ms) / 1000.0;
        let now = drawn(chase.sample(t), chase.velocity(t));
        lag_ms = (driven - now.value) / rate * 1000.0;
        chase = binding.chase(now, driven, t);
    }
    assert!((lag_ms - 24.8).abs() <= 0.5, "{lag_ms} ms");
}
