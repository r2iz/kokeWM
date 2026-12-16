// SPDX-License-Identifier: GPL-3.0-or-later
//! Analytic damped springs.

use std::time::Duration;

use koke_anim::{Spring, SpringError, SpringParams};
use koke_time::MonoTime;
use proptest::prelude::*;

fn at_secs(s: f64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs_f64(s))
}

const START: f64 = 10.0;

/// The closed forms of the damped oscillator, evaluated independently (the scratch script of
/// this change): (stiffness, damping, mass, from, to, velocity) and (t, value, velocity).
#[allow(clippy::type_complexity)]
const GOLDEN: [((f64, f64, f64, f64, f64, f64), [(f64, f64, f64); 4]); 3] = [
    (
        (200.0, 5.0, 2.0, 10.0, -5.0, 3.0),
        [
            (0.05, 8.372808189039494, -65.29202071424321),
            (0.1, 3.8590364358138682, -110.53242113807286),
            (0.25, -12.676610017882945, -69.82376232488818),
            (0.5, -4.16348687786835, 79.0311105779566),
        ],
    ),
    (
        (100.0, 20.0, 1.0, 0.0, 1.0, 0.0),
        [
            (0.05, 0.09020401043104986, 3.032653298563167),
            (0.1, 0.26424111765711533, 3.6787944117144233),
            (0.25, 0.7127025048163542, 2.05212496559747),
            (0.5, 0.9595723180054871, 0.33689734995427334),
        ],
    ),
    (
        (100.0, 40.0, 1.0, 0.0, 1.0, -2.0),
        [
            (0.05, 0.028143213637821463, 1.8799897155763259),
            (0.1, 0.13495475004613466, 2.20583749688141),
            (0.25, 0.41910531955685804, 1.5560874828624833),
            (0.5, 0.7027073188077826, 0.7965933015854814),
        ],
    ),
];

#[test]
fn under_critically_and_over_damped_springs_match_their_closed_forms() {
    for ((k, c, m, from, to, v0), points) in GOLDEN {
        let params = SpringParams::new(k, c, m)
            .unwrap()
            .with_rest(1e-9, 1e-9)
            .unwrap();
        let spring = Spring::new(params, from, to, v0, at_secs(START));
        for (t, value, velocity) in points {
            let at = at_secs(START + t);
            assert!(
                (spring.sample(at) - value).abs() < 1e-6,
                "k={k} c={c}: value at {t} {} vs {value}",
                spring.sample(at)
            );
            assert!(
                (spring.velocity(at) - velocity).abs() < 1e-5,
                "k={k} c={c}: velocity at {t} {} vs {velocity}",
                spring.velocity(at)
            );
        }
        assert_eq!(spring.sample(at_secs(0.0)), from);
        assert_eq!(spring.velocity(at_secs(0.0)), v0);
    }
}

#[test]
fn a_spring_rests_exactly_on_its_target_and_stays_there() {
    let params = SpringParams::new(170.0, 26.0, 1.0)
        .unwrap()
        .with_rest(0.01, 0.01)
        .unwrap();
    let spring = Spring::new(params, 0.0, 100.0, 0.0, at_secs(START));
    let mut done_at = None;
    for ms in 0..10_000 {
        let t = at_secs(START + f64::from(ms) / 1000.0);
        if spring.is_done(t) {
            done_at.get_or_insert(ms);
            assert_eq!(spring.sample(t), 100.0);
            assert_eq!(spring.velocity(t), 0.0);
        } else {
            assert!(
                done_at.is_none(),
                "rest is final: done at {done_at:?}, not at {ms}"
            );
        }
    }
    let done_at = done_at.expect("the spring comes to rest");
    assert!(done_at > 100 && done_at < 2000, "rest after {done_at} ms");
}

#[test]
fn a_jump_puts_the_spring_at_rest_on_its_target() {
    let params = SpringParams::new(170.0, 26.0, 1.0).unwrap();
    let mut spring = Spring::new(params, 0.0, 1.0, 5.0, at_secs(START));
    spring.jump();
    assert_eq!(spring.sample(at_secs(START)), 1.0);
    assert_eq!(spring.velocity(at_secs(START + 0.01)), 0.0);
    assert!(spring.is_done(at_secs(START)));
}

#[test]
fn bad_parameters_are_refused() {
    assert_eq!(
        SpringParams::new(0.0, 1.0, 1.0),
        Err(SpringError::NotPositive {
            name: "stiffness",
            value: 0.0
        })
    );
    assert!(matches!(
        SpringParams::new(1.0, -1.0, 1.0),
        Err(SpringError::NotPositive {
            name: "damping",
            ..
        })
    ));
    assert!(matches!(
        SpringParams::new(1.0, 1.0, f64::NAN),
        Err(SpringError::NotPositive { name: "mass", .. })
    ));
    let params = SpringParams::new(1.0, 1.0, 1.0).unwrap();
    assert!(params.with_rest(0.0, 1.0).is_err());
    assert!(params.with_rest(1.0, f64::INFINITY).is_err());
}

proptest! {
    /// A retarget keeps the value and the velocity, and the spring rests on the new target.
    #[test]
    fn a_retarget_keeps_value_and_velocity(
        stiffness in 10.0f64..1000.0,
        damping in 1.0f64..60.0,
        mass in 0.5f64..5.0,
        from in -1000.0f64..1000.0,
        to in -1000.0f64..1000.0,
        velocity in -1000.0f64..1000.0,
        new_to in -1000.0f64..1000.0,
        after in 0.0f64..0.5,
    ) {
        let params = SpringParams::new(stiffness, damping, mass).unwrap();
        let mut spring = Spring::new(params, from, to, velocity, at_secs(START));
        let t = at_secs(START + after);
        let (value, v) = (spring.sample(t), spring.velocity(t));
        spring.retarget(new_to, t);
        prop_assert!((spring.sample(t) - value).abs() <= 1e-9 * value.abs().max(1.0));
        prop_assert!((spring.velocity(t) - v).abs() <= 1e-9 * v.abs().max(1.0));
        prop_assert_eq!(spring.target(), new_to);
        let far = at_secs(START + after + 3600.0);
        prop_assert!(spring.is_done(far));
        prop_assert_eq!(spring.sample(far), new_to);
    }

    /// Before rest, the velocity is the derivative of the value.
    #[test]
    fn the_velocity_is_the_derivative_of_the_value(
        stiffness in 10.0f64..1000.0,
        damping in 1.0f64..60.0,
        mass in 0.5f64..5.0,
        velocity in -100.0f64..100.0,
        at in 0.001f64..0.3,
    ) {
        let params = SpringParams::new(stiffness, damping, mass)
            .unwrap()
            .with_rest(1e-12, 1e-12)
            .unwrap();
        let spring = Spring::new(params, 0.0, 100.0, velocity, at_secs(START));
        let h = 1e-6;
        let numeric = (spring.sample(at_secs(START + at + h))
            - spring.sample(at_secs(START + at - h))) / (2.0 * h);
        let v = spring.velocity(at_secs(START + at));
        prop_assert!((v - numeric).abs() <= 1e-3 * v.abs().max(numeric.abs()).max(1.0),
            "{v} vs {numeric}");
    }
}
