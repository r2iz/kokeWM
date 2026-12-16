// SPDX-License-Identifier: GPL-3.0-or-later
//! The driven values: Fresh at the first target, retargeted when the target changes (as
//! expo's lights are today), kept by the items' stable IDs, dropped with their items.

use std::time::Duration;

use koke_anim::{Anim, Curve};
use koke_ui::Animation;
use koke_ui::animate::Precision;

use super::super::mode::{Input, ItemId, Source, Symbol, ValueParts, View};
use super::super::scene::Scene;
use super::super::values::{Driven, DrivenValues};
use super::{
    Config, Out, Ticking, at, checked, close, parts, program, rect, state, target_program,
    template, window,
};
use crate::wm::groups::GroupId;

fn circle_200() -> Animation {
    Animation::Timed {
        duration_ms: 200,
        curve: Some(Curve::wf_circle()),
    }
}

/// Fresh: still at its first finite target. A new target: from the value and velocity then
/// (at rest: exactly expo's light, `Anim::new` from where it is). A target that is not finite
/// keeps it heading where it was.
#[test]
fn a_value_starts_fresh_and_retargets_as_expo_s_lights() {
    let animation = circle_200();
    let mut light = Driven::default();
    assert_eq!(light.value(at(0)), 0.0, "no target yet");
    assert_eq!(
        light.drive(f64::NAN, &animation, Precision::Fraction, at(0)),
        0.0
    );
    assert_eq!(
        light.drive(1.0, &animation, Precision::Fraction, at(0)),
        1.0
    );
    assert!(light.is_done(at(0)), "Fresh: at rest");
    assert_eq!(
        light.drive(1.0, &animation, Precision::Fraction, at(50)),
        1.0
    );
    // Expo's: select() retargets the dimmed cell's light to 0.7 at 100 ms, over 200 ms.
    let expo = Anim::new(
        1.0,
        0.7,
        at(100),
        Duration::from_millis(200),
        Curve::wf_circle(),
    );
    for ms in [100, 150, 199, 250, 300, 400] {
        let v = light.drive(0.7, &animation, Precision::Fraction, at(ms));
        assert_eq!(v, expo.sample(at(ms)), "{ms} ms");
    }
    assert!(light.is_done(at(300)));
    // Mid-way back to 1, then a target that is not finite: it goes on to 1.
    light.drive(1.0, &animation, Precision::Fraction, at(500));
    let mid = light.drive(f64::INFINITY, &animation, Precision::Fraction, at(550));
    assert!(mid > 0.7 && mid < 1.0);
    assert_eq!(
        light.drive(f64::NAN, &animation, Precision::Fraction, at(700)),
        1.0
    );
}

/// Between frames (J-6964): a Fresh value is left to its first frame (it stays Fresh, the
/// frame's first target its rest); one with a state heads for a new finite target from then,
/// as a frame's would, and a target that is not finite keeps it heading where it was.
#[test]
fn between_frames_a_fresh_value_waits_for_its_first_frame() {
    let animation = circle_200();
    let mut light = Driven::default();
    light.retarget(0.7, &animation, Precision::Fraction, at(0));
    assert_eq!(light.value(at(0)), 0.0, "still Fresh");
    assert_eq!(
        light.drive(1.0, &animation, Precision::Fraction, at(16)),
        1.0,
        "the first frame's target is its rest"
    );
    assert!(light.is_done(at(16)));
    let mut frames = light.clone();
    light.retarget(0.7, &animation, Precision::Fraction, at(100));
    light.retarget(f64::NAN, &animation, Precision::Fraction, at(110));
    frames.drive(0.7, &animation, Precision::Fraction, at(100));
    for ms in [100, 116, 200, 300] {
        assert_eq!(light.value(at(ms)), frames.value(at(ms)), "{ms} ms");
    }
}

/// A spring retargeted mid-way carries its velocity (koke-ui's retarget).
#[test]
fn a_spring_retargeted_carries_its_velocity() {
    let spring = Animation::Spring(koke_ui::SpringSpec::SMOOTH);
    let mut value = Driven::default();
    value.drive(0.0, &spring, Precision::Px, at(0));
    value.drive(100.0, &spring, Precision::Px, at(0));
    let before = value.value(at(100));
    value.drive(-100.0, &spring, Precision::Px, at(100));
    let after = value.value(at(110));
    assert!(
        after > before,
        "still moving up for a while: {before} -> {after}"
    );
}

/// Items carry their values by ID through reorders; one that leaves drops them, and comes
/// back Fresh.
#[test]
fn items_keep_their_values_by_id_and_drop_them_when_they_leave() {
    let a = ItemId::Group(GroupId(1));
    let b = ItemId::Group(GroupId(2));
    let animation = circle_200();
    let mut values = DrivenValues::new(0);
    values.item(a, 1)[0].drive(1.0, &animation, Precision::Fraction, at(0));
    values.item(b, 1)[0].drive(1.0, &animation, Precision::Fraction, at(0));
    values.item(a, 1)[0].drive(0.0, &animation, Precision::Fraction, at(0));
    values.keep(&[b, a]);
    assert!(close(values.item(a, 1)[0].value(at(200)), 0.0));
    assert!(!values.is_done(at(100)));
    values.keep(&[b]);
    assert!(values.is_done(at(100)), "a's motion left with it");
    assert_eq!(
        values.item(a, 1)[0].value(at(100)),
        0.0,
        "back: Fresh, no target yet"
    );
    assert_eq!(
        values.item(a, 1)[0].drive(0.5, &animation, Precision::Fraction, at(100)),
        0.5
    );
}

/// Through the scene: a mode value and an item value (their targets read the symbols), read
/// by the frame program as `overview_value` places (the mode's, then the item's).
#[test]
fn the_frame_program_reads_the_mode_s_values_then_the_item_s() {
    use Out::{Const, In};
    let mut parts = parts(
        Source::OutputWindows,
        vec![template(View::Window, true)],
        program(
            vec![Input::Value(0), Input::Value(1)],
            &[
                Const(1.0),
                Const(0.0),
                In(0),
                Const(0.0),
                Const(1.0),
                In(1),
                Const(0.0),
                Const(0.0),
                Const(1.0),
                Const(1.0),
                Const(1.0),
                Const(0.0),
            ],
        ),
    );
    parts.mode_values = vec![ValueParts {
        target: target_program(vec![Input::Symbol(Symbol::Choice)], &[Out::In(0)]),
        animation: Animation::Timed {
            duration_ms: 100,
            curve: None,
        },
        precision: Precision::Px,
    }];
    parts.item_values = vec![ValueParts {
        target: target_program(vec![Input::Symbol(Symbol::ItemLeft)], &[Out::In(0)]),
        animation: Animation::Timed {
            duration_ms: 100,
            curve: None,
        },
        precision: Precision::Px,
    }];
    let mut scene = Scene::open(checked(parts), &Config::default());
    let item = |n: u32, left: f64| window(n, [left, 0.0, 0.0, 0.0], rect(0.0, 0.0, 10.0, 10.0));
    let mut s = state();
    s.choice = 10.0;
    let moves = |scene: &Scene| -> Vec<(f64, f64)> {
        let rows = |i: usize| scene.last_frame().nodes[i].transform.rows();
        (0..scene.last_frame().nodes.len())
            .map(|i| (rows(i)[0][2], rows(i)[1][2]))
            .collect()
    };
    scene.evaluate(at(0), &s, &[item(1, 5.0), item(2, 6.0)], &Ticking::new(0));
    assert_eq!(moves(&scene), [(10.0, 5.0), (10.0, 6.0)]);
    // CHOICE 20 and item 2 moved first, with a new left; item 1 gone, item 3 new.
    s.choice = 20.0;
    scene.evaluate(
        at(1000),
        &s,
        &[item(2, 26.0), item(3, 7.0)],
        &Ticking::new(0),
    );
    assert_eq!(moves(&scene), [(10.0, 6.0), (10.0, 7.0)]);
    scene.evaluate(
        at(1050),
        &s,
        &[item(2, 26.0), item(3, 7.0)],
        &Ticking::new(0),
    );
    assert_eq!(moves(&scene), [(15.0, 16.0), (15.0, 7.0)]);
    assert!(!scene.values_rest(at(1050)));
    scene.evaluate(
        at(1100),
        &s,
        &[item(2, 26.0), item(3, 7.0)],
        &Ticking::new(0),
    );
    assert_eq!(moves(&scene), [(20.0, 26.0), (20.0, 7.0)]);
    assert!(scene.values_rest(at(1100)));
}
