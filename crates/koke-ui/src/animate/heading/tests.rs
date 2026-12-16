// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of [`super::Heading`] and of the angle through [`Binding::drive`] (m8-plan 3.2's
//! koke-ui rows; m8-stage5-freeze 1.4, 1.6): the direction read with its dead zone, the
//! rates, the unwinding to the turn nearest the value driven before, the winding back past
//! ±3240 and the return from the turn nearest the declared value.

use std::time::Duration;

use koke_time::MonoTime;

use super::Heading;
use crate::animate::{Input, Reading};
use crate::limits::{ANGLE_DEAD_OFFSET, ANGLE_DEAD_SPEED, MAX_UNWOUND_ANGLE};
use crate::motion::{Animation, BindTarget, Binding, BindingSource, InputComponent, Stage};
use crate::style::Color;

const T0: MonoTime = MonoTime::from_since_origin(Duration::from_secs(1));

/// `ms` after [`T0`].
fn at(ms: u64) -> MonoTime {
    T0.checked_add(Duration::from_millis(ms)).expect("a time")
}

fn moving(velocity: [f64; 2]) -> Input {
    Input {
        velocity,
        ..Input::default()
    }
}

fn off_by(offset: [f64; 2], velocity: [f64; 2]) -> Input {
    Input {
        offset,
        velocity,
        ..Input::default()
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The rotation driven by `source`'s angle through `stages`.
fn turning(source: BindingSource, stages: Vec<Stage>) -> Binding {
    Binding {
        target: BindTarget::Rotation,
        source,
        component: InputComponent::Angle,
        stages,
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: None,
    }
}

fn map(in0: f32, in1: f32, out0: f32, out1: f32) -> Stage {
    Stage::Map {
        in0,
        in1,
        out0,
        out1,
    }
}

/// An input that reads `angle` (degrees) at `rate`.
fn aimed(angle: f64, rate: f64) -> Input {
    Input {
        angle: Some(Reading { value: angle, rate }),
        ..Input::default()
    }
}

/// Degrees, clockwise (y grows down), +X 0: the pointer's velocity's direction, the press's
/// offset's from its origin.
#[test]
fn a_heading_is_degrees_clockwise_from_plus_x() {
    for (v, want) in [
        ([100.0, 0.0], 0.0),
        ([0.0, 100.0], 90.0),
        ([-100.0, 0.0], 180.0),
        ([0.0, -100.0], -90.0),
        ([100.0, 100.0], 45.0),
    ] {
        let mut pointer = Heading::new();
        let read = pointer
            .read(BindingSource::Pointer, moving(v), T0)
            .expect("an angle");
        assert!(close(read.value, want), "{v:?}: {read:?}");
        assert_eq!(read.rate, 0.0, "the first reading has no rate");
        let mut press = Heading::new();
        let read = press
            .read(BindingSource::Press, off_by(v, [0.0, 0.0]), T0)
            .expect("an angle");
        assert!(close(read.value, want), "{v:?}: {read:?}");
    }
    // The pointer's offset does not aim it, nor does the press's velocity.
    let mut pointer = Heading::new();
    assert_eq!(
        pointer.read(BindingSource::Pointer, off_by([50.0, 0.0], [0.0, 0.0]), T0),
        None
    );
    let mut press = Heading::new();
    assert_eq!(
        press.read(BindingSource::Press, off_by([0.0, 0.0], [500.0, 0.0]), T0),
        None
    );
}

/// The dead zone is the angle's reading's (m8-stage5-freeze 1.6): the pointer under 60 px/s,
/// the press under 4 logical px keep the angle before, still; none before the first.
#[test]
fn inside_the_dead_zone_the_angle_before_stays_still() {
    assert_eq!(ANGLE_DEAD_SPEED, 60.0);
    assert_eq!(ANGLE_DEAD_OFFSET, 4.0);
    let mut pointer = Heading::new();
    assert_eq!(
        pointer.read(BindingSource::Pointer, moving([59.0, 0.0]), T0),
        None,
        "no angle before the first outside the dead zone"
    );
    assert_eq!(pointer.reading(), None);
    let first = pointer
        .read(BindingSource::Pointer, moving([0.0, 61.0]), at(10))
        .expect("61 px/s has a direction");
    assert!(close(first.value, 90.0));
    let kept = pointer
        .read(BindingSource::Pointer, moving([-59.0, 0.0]), at(20))
        .expect("the angle before");
    assert_eq!((kept.value, kept.rate), (first.value, 0.0));
    assert_eq!(pointer.reading(), Some(kept));

    let mut press = Heading::new();
    assert_eq!(
        press.read(BindingSource::Press, off_by([3.9, 0.0], [0.0, 0.0]), T0),
        None
    );
    let first = press
        .read(
            BindingSource::Press,
            off_by([-4.1, 0.0], [0.0, 0.0]),
            at(10),
        )
        .expect("4.1 px has a direction");
    assert!(close(first.value, 180.0));
    let kept = press
        .read(
            BindingSource::Press,
            off_by([0.0, 3.9], [0.0, 900.0]),
            at(20),
        )
        .expect("the angle before");
    assert_eq!((kept.value, kept.rate), (first.value, 0.0));
}

/// The pointer's rate is the difference of its timed angles, the short way round; the
/// press's is its offset's angular speed; the first of either is 0.
#[test]
fn the_rates_are_the_pointer_s_timed_angles_and_the_press_s_angular_speed() {
    let mut pointer = Heading::new();
    pointer.read(BindingSource::Pointer, moving([100.0, 0.0]), T0);
    let turned = pointer
        .read(
            BindingSource::Pointer,
            moving([
                100.0 * 10f64.to_radians().cos(),
                100.0 * 10f64.to_radians().sin(),
            ]),
            at(10),
        )
        .expect("an angle");
    assert!(close(turned.value, 10.0));
    assert!(close(turned.rate, 1000.0), "10° in 10 ms: {turned:?}");
    // Across ±180 the short way: from 170 to -170 is +20.
    let mut across = Heading::new();
    let aim = |deg: f64| {
        moving([
            100.0 * deg.to_radians().cos(),
            100.0 * deg.to_radians().sin(),
        ])
    };
    across.read(BindingSource::Pointer, aim(170.0), T0);
    let past = across
        .read(BindingSource::Pointer, aim(-170.0), at(20))
        .expect("an angle");
    assert!(close(past.value, -170.0));
    assert!(close(past.rate, 1000.0), "+20° in 20 ms: {past:?}");

    let mut press = Heading::new();
    let first = press
        .read(BindingSource::Press, off_by([10.0, 0.0], [0.0, 100.0]), T0)
        .expect("an angle");
    assert_eq!(first.rate, 0.0, "the first reading has no rate");
    let next = press
        .read(
            BindingSource::Press,
            off_by([10.0, 0.0], [0.0, 100.0]),
            at(5),
        )
        .expect("an angle");
    // d/dt atan2(y, x) = (x vy - y vx) / (x² + y²): 10 rad/s, clockwise.
    assert!(close(next.rate, 10f64.to_degrees()), "{next:?}");
    let back = press
        .read(
            BindingSource::Press,
            off_by([0.0, -10.0], [-100.0, 0.0]),
            at(10),
        )
        .expect("an angle");
    assert!(close(back.value, -90.0));
    assert!(close(back.rate, -10f64.to_degrees()), "{back:?}");
}

/// After its stages the angle unwinds to the turn nearest the value driven before (first,
/// the declared one), whatever a map's intercept: a map of slope 1 with a large intercept is
/// not clamped at the rotation's ±3600.
#[test]
fn an_angle_unwinds_to_the_turn_nearest_the_value_before() {
    let binding = turning(BindingSource::Pointer, vec![map(0.0, 1.0, 3590.0, 3591.0)]);
    let r = binding.drive(aimed(30.0, 50.0), [0.0, 0.0], 0.0);
    // 3620 ≡ 20 (mod 360): the turn nearest 0.
    assert!(close(r.value, 20.0), "{r:?}");
    assert!(close(r.rate, 50.0));
    let r = binding.drive(aimed(30.0, 50.0), [0.0, 0.0], 700.0);
    assert!(close(r.value, 740.0), "the turn nearest 700: {r:?}");
    // Across ±180 the value goes on: from 170 the next reading of -170 is 190.
    let plain = turning(BindingSource::Pointer, Vec::new());
    let r = plain.drive(aimed(-170.0, 0.0), [0.0, 0.0], 170.0);
    assert!(close(r.value, 190.0), "{r:?}");
}

/// A map of slope -1 turns the other way, its rate negated; two maps chain.
#[test]
fn an_angle_goes_through_maps_of_slope_one_and_minus_one() {
    let mirrored = turning(BindingSource::Press, vec![map(0.0, 1.0, 0.0, -1.0)]);
    let r = mirrored.drive(aimed(30.0, 100.0), [0.0, 0.0], 0.0);
    assert!(close(r.value, -30.0) && close(r.rate, -100.0), "{r:?}");
    let chained = turning(
        BindingSource::Press,
        vec![map(0.0, 1.0, 90.0, 91.0), map(0.0, 1.0, 0.0, -1.0)],
    );
    let r = chained.drive(aimed(30.0, 100.0), [0.0, 0.0], 0.0);
    assert!(close(r.value, -120.0) && close(r.rate, -100.0), "{r:?}");
}

/// Turning on and on, the value winds back by whole turns past ±3240 (9 turns; judgment-log
/// 132.3's J-9050) before the clamp: each step is the angle's step (mod 360), never a jump,
/// and the value stays near ±3240; 11 turns still wind back once.
#[test]
fn past_the_unwound_cap_the_value_winds_back_by_whole_turns() {
    assert_eq!(MAX_UNWOUND_ANGLE, 3240.0);
    let binding = turning(BindingSource::Pointer, Vec::new());
    for direction in [1.0, -1.0] {
        let mut before = 0.0;
        let mut wound_back = false;
        for step in 1..=400 {
            let angle = (direction * 10.0 * f64::from(step) + 180.0).rem_euclid(360.0) - 180.0;
            let r = binding.drive(aimed(angle, 0.0), [0.0, 0.0], before);
            let turned = (r.value - before - direction * 10.0).rem_euclid(360.0);
            assert!(
                turned < 1e-6 || turned > 360.0 - 1e-6,
                "step {step}: {before} to {}",
                r.value
            );
            assert!(
                r.value.abs() <= MAX_UNWOUND_ANGLE,
                "step {step}: {}",
                r.value
            );
            wound_back |= (r.value - before).abs() > 180.0;
            before = r.value;
        }
        assert!(wound_back, "11 turns wind back at least once");
    }
}

/// Without an angle yet (none read outside the dead zone) the binding stays at the value
/// before, still.
#[test]
fn without_an_angle_the_value_before_stays() {
    let binding = turning(BindingSource::Press, vec![map(0.0, 1.0, 45.0, 46.0)]);
    let r = binding.drive(Input::default(), [0.0, 0.0], 15.0);
    assert_eq!((r.value, r.rate), (15.0, 0.0));
}

/// The return to the declared value starts from the turn nearest it (it does not unwind the
/// turns it made); the other components return from where they are.
#[test]
fn the_return_starts_from_the_turn_nearest_the_declared_value() {
    let binding = turning(BindingSource::Press, Vec::new());
    let from = binding.return_from(
        Reading {
            value: 725.0,
            rate: 30.0,
        },
        0.0,
    );
    assert!(close(from.value, 5.0) && close(from.rate, 30.0), "{from:?}");
    let from = binding.return_from(
        Reading {
            value: -520.0,
            rate: 0.0,
        },
        10.0,
    );
    assert!(close(from.value, -160.0), "{from:?}");
    let offset = Binding {
        target: BindTarget::OffsetX,
        component: InputComponent::X,
        ..binding
    };
    let still = Reading {
        value: 725.0,
        rate: 3.0,
    };
    assert_eq!(offset.return_from(still, 0.0), still);
}

/// A press that ends inside the dead zone returns from the angle it kept, still.
#[test]
fn a_release_inside_the_dead_zone_returns_still_from_the_angle_kept() {
    let mut press = Heading::new();
    press.read(BindingSource::Press, off_by([10.0, 10.0], [0.0, 0.0]), T0);
    press.read(
        BindingSource::Press,
        off_by([2.0, 1.0], [-800.0, -900.0]),
        at(16),
    );
    let binding = turning(BindingSource::Press, Vec::new());
    let input = Input {
        angle: press.reading(),
        ..Input::default()
    };
    let r = binding.drive(input, [0.0, 0.0], 40.0);
    assert!(close(r.value, 45.0) && r.rate == 0.0, "{r:?}");
    let back = binding.return_from(r, 0.0).release(
        0.0,
        at(16),
        crate::motion::SpringSpec::SMOOTH,
        BindTarget::Rotation.precision(),
    );
    assert!(close(back.sample(at(16)), 45.0));
    assert_eq!(back.velocity(at(16)), 0.0);
}

/// The angle a heading reads is its state's: reading it again, or driving with it in any
/// order, gives the same values (the state advances only by `read`, at input time).
#[test]
fn reading_a_heading_changes_nothing() {
    let mut pointer = Heading::new();
    pointer.read(BindingSource::Pointer, moving([0.0, 300.0]), T0);
    let once = pointer.reading();
    let binding = turning(BindingSource::Pointer, Vec::new());
    let input = Input {
        angle: pointer.reading(),
        ..Input::default()
    };
    let later = binding.drive(input, [0.0, 0.0], 0.0);
    let earlier = binding.drive(input, [0.0, 0.0], 0.0);
    assert_eq!(later, earlier);
    assert_eq!(pointer.reading(), once);
}
