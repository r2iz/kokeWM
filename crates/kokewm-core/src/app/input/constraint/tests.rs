// SPDX-License-Identifier: GPL-3.0-or-later
//! Pointer constraints, relative motion and gestures against the headless fixture (M2 D5;
//! m2-plan 1.4, 4.2): a lock or confinement holds from the first motion on its surface while
//! its window has the keyboard, the client hears every relative motion whatever the
//! constraint does to the position, and gestures reach the surface the pointer is on. The
//! fixture's first window is 64x48 at the origin, the second at (32, 32).

use crate::assert_census_eq;
use crate::input::{GestureEvent, InputEvent};
use crate::testkit::client::{
    ClientToplevel, ConstraintEvent, ConstraintLifetime, ReceivedGesture, RelativeMotion,
    SeatEvent, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};

/// How far short of the right and bottom edges a clamped pointer stays (wl_fixed's step).
const EDGE: f64 = 1.0 / 256.0;

/// A fixture with one client, its relative pointer and one window (64x48 at the origin).
fn one_window() -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let window = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
        .create_relative_pointer()
        .expect("a relative pointer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, window)
}

/// The `wl_pointer.motion`s `client` received.
fn motions(client: &TestClient) -> usize {
    client
        .seat_events()
        .iter()
        .filter(|e| matches!(e, SeatEvent::Motion { .. }))
        .count()
}

/// A motion as the fixture's mouse makes it (unaccelerated).
fn rel(dx: f64, dy: f64) -> RelativeMotion {
    RelativeMotion {
        dx,
        dy,
        dx_unaccel: dx,
        dy_unaccel: dy,
    }
}

/// Where the pointer is on the desktop.
fn location(fixture: &Fixture) -> (f64, f64) {
    let at = fixture.state().pointer_location();
    (at.x(), at.y())
}

#[test]
fn a_lock_holds_from_the_first_motion_on_its_surface() {
    let (mut fixture, mut client, window) = one_window();
    fixture.pointer_at(10.0, 10.0);
    let lock = client
        .lock_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("a lock");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        client.constraint_events(lock).is_empty(),
        "nothing holds before a motion"
    );
    let before = motions(&client);

    fixture.pointer_by(5.0, 3.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
    assert_eq!(client.relative_motions(), [rel(5.0, 3.0)]);
    assert_eq!(
        location(&fixture),
        (10.0, 10.0),
        "the motion that locks is locked already"
    );

    fixture.pointer_by(-40.0, 25.0);
    fixture.pointer_at(50.0, 40.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.relative_motions(), [rel(5.0, 3.0), rel(-40.0, 25.0)]);
    assert_eq!(location(&fixture), (10.0, 10.0), "neither motion moves it");
    assert_eq!(
        motions(&client),
        before,
        "no wl_pointer.motion while locked"
    );
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
}

#[test]
fn a_lock_waits_until_the_pointer_is_in_its_region() {
    let (mut fixture, mut client, window) = one_window();
    fixture.pointer_at(10.0, 10.0);
    // The right half of the surface.
    let lock = client
        .lock_pointer(
            window,
            Some([32, 0, 32, 48]),
            ConstraintLifetime::Persistent,
        )
        .expect("a lock");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.pointer_by(10.0, 0.0);
    fixture.pointer_by(20.0, 0.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.constraint_events(lock).is_empty());
    assert_eq!(location(&fixture), (40.0, 10.0), "free outside the region");

    fixture.pointer_by(5.0, 5.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
    assert_eq!(location(&fixture), (40.0, 10.0));
    assert_eq!(
        client.relative_motions(),
        [rel(10.0, 0.0), rel(20.0, 0.0), rel(5.0, 5.0)]
    );
}

#[test]
fn a_confined_pointer_stays_in_its_region_and_its_client_hears_every_motion() {
    let (mut fixture, mut client, window) = one_window();
    fixture.pointer_at(16.0, 16.0);
    // x 8..40, y 8..32.
    let confine = client
        .confine_pointer(window, Some([8, 8, 32, 24]), ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.pointer_by(4.0, 4.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );
    assert_eq!(
        location(&fixture),
        (20.0, 20.0),
        "inside, the pointer moves"
    );

    // Against the right edge, twice, then up against the top one: clamped each time, and
    // every motion heard whole.
    fixture.pointer_by(100.0, 0.0);
    fixture.pointer_by(100.0, 0.0);
    fixture.pointer_by(0.0, -100.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(location(&fixture), (40.0 - EDGE, 8.0));
    assert_eq!(
        client.pointer_position(),
        Some((Some(window), (40.0 - EDGE, 8.0)))
    );
    assert_eq!(
        client.relative_motions(),
        [
            rel(4.0, 4.0),
            rel(100.0, 0.0),
            rel(100.0, 0.0),
            rel(0.0, -100.0)
        ]
    );

    fixture.pointer_at(60.0, 40.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        location(&fixture),
        (40.0 - EDGE, 32.0 - EDGE),
        "an absolute motion is clamped too"
    );
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );
}

#[test]
fn a_oneshot_constraint_ends_when_it_stops_holding_and_a_persistent_one_holds_again() {
    let (mut fixture, mut client, window) = one_window();
    fixture.pointer_at(10.0, 10.0);
    let lock = client
        .lock_pointer(window, None, ConstraintLifetime::Oneshot)
        .expect("a lock");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.pointer_by(1.0, 1.0);
    fixture.inject(InputEvent::PointerLeft);
    fixture.pointer_at(20.0, 20.0);
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(lock),
        [ConstraintEvent::Locked, ConstraintEvent::Unlocked],
        "the pointer that left ended it for good"
    );
    assert_eq!(location(&fixture), (21.0, 21.0));

    client.destroy_constraint(lock);
    let confine = client
        .confine_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(1.0, 1.0);
    fixture.inject(InputEvent::PointerLeft);
    fixture.pointer_at(30.0, 30.0);
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [
            ConstraintEvent::Confined,
            ConstraintEvent::Unconfined,
            ConstraintEvent::Confined
        ]
    );
}

#[test]
fn a_constraint_holds_only_while_its_window_has_the_keyboard() {
    let (mut fixture, mut client, back) = one_window();
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    // Only the back window is at (10, 10), and the front one has the keyboard.
    fixture.pointer_at(10.0, 10.0);
    let lock = client
        .lock_pointer(back, None, ConstraintLifetime::Persistent)
        .expect("a lock");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.constraint_events(lock).is_empty());
    assert_eq!(location(&fixture), (11.0, 11.0));

    fixture.click(11.0, 11.0);
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
    assert_eq!(location(&fixture), (11.0, 11.0));

    // The keyboard goes to the front window, which is not under the pointer.
    fixture.key_combo(&[KEY_LEFTALT, KEY_TAB]);
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(lock),
        [ConstraintEvent::Locked, ConstraintEvent::Unlocked]
    );
    assert_eq!(
        location(&fixture),
        (12.0, 12.0),
        "the pointer is free again"
    );
}

#[test]
fn gestures_reach_the_surface_under_the_pointer() {
    let (mut fixture, mut client, _) = one_window();
    client.create_gestures().expect("the gestures");
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let steps = [
        GestureEvent::SwipeBegin {
            fingers: 3,
            time_us: 1_000,
        },
        GestureEvent::SwipeUpdate {
            delta: koke_geom::Point::new(4.0, -2.0),
            time_us: 2_000,
        },
        GestureEvent::SwipeEnd {
            cancelled: false,
            time_us: 3_000,
        },
        GestureEvent::PinchBegin {
            fingers: 2,
            time_us: 4_000,
        },
        GestureEvent::PinchUpdate {
            delta: koke_geom::Point::new(1.0, 1.0),
            scale: 1.5,
            rotation: 10.0,
            time_us: 5_000,
        },
        GestureEvent::PinchEnd {
            cancelled: true,
            time_us: 6_000,
        },
        GestureEvent::HoldBegin {
            fingers: 4,
            time_us: 7_000,
        },
        GestureEvent::HoldEnd {
            cancelled: false,
            time_us: 8_000,
        },
    ];
    for step in steps {
        fixture.inject(InputEvent::Gesture(step));
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.gestures(),
        [
            ReceivedGesture::SwipeBegin { fingers: 3 },
            ReceivedGesture::SwipeUpdate { dx: 4.0, dy: -2.0 },
            ReceivedGesture::SwipeEnd { cancelled: false },
            ReceivedGesture::PinchBegin { fingers: 2 },
            ReceivedGesture::PinchUpdate {
                dx: 1.0,
                dy: 1.0,
                scale: 1.5,
                rotation: 10.0
            },
            ReceivedGesture::PinchEnd { cancelled: true },
            ReceivedGesture::HoldBegin { fingers: 4 },
            ReceivedGesture::HoldEnd { cancelled: false },
        ]
    );
}

#[test]
fn the_census_is_back_at_its_baseline_once_a_constraining_client_goes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    let window = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
        .create_relative_pointer()
        .expect("a relative pointer");
    client.create_gestures().expect("the gestures");
    client.inhibit_shortcuts(window).expect("an inhibitor");
    fixture.pointer_at(10.0, 10.0);
    client
        .lock_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("a lock");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(3.0, 3.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.disconnect(client).expect("disconnected");

    assert_census_eq!(base, fixture.census());
}

#[test]
fn a_policy_warp_does_not_disturb_a_lock_or_confinement() {
    use koke_policy::contract::{Command, Point};
    for lock in [true, false] {
        let (mut fixture, mut client, window) = one_window();
        fixture.pointer_at(10.0, 10.0);
        let lifetime = ConstraintLifetime::Persistent;
        if lock {
            client.lock_pointer(window, None, lifetime).unwrap();
        } else {
            client.confine_pointer(window, None, lifetime).unwrap();
        }
        fixture.roundtrip(&mut client).unwrap();
        fixture.pointer_at(11.0, 11.0);
        fixture.roundtrip(&mut client).unwrap();
        let before = location(&fixture);
        fixture
            .state_mut()
            .apply_commands(vec![Command::WarpCursor(Point { x: 300.0, y: 200.0 })], 6);
        fixture.roundtrip(&mut client).unwrap();
        assert_eq!(location(&fixture), before);
        assert!(client.relative_motions().is_empty());
    }
}

#[test]
fn scroll_factor_only_scales_finger_values() {
    use crate::input::{AxisFrame, AxisSource};
    use smithay::backend::input::AxisRelativeDirection::Identical;
    let (mut fixture, mut client, _) = one_window();
    fixture
        .state_mut()
        .use_config(crate::config::parse("[input.gestures]\nscroll_factor=1.5").unwrap());
    fixture.pointer_at(10., 10.);
    for source in [AxisSource::Finger, AxisSource::Wheel] {
        fixture.inject(InputEvent::PointerAxis(AxisFrame {
            source,
            value: [0., 4.],
            v120: [0; 2],
            relative_direction: [Identical; 2],
            stop: [false; 2],
            time_us: 1000,
        }));
    }
    fixture.roundtrip(&mut client).unwrap();
    let values: Vec<_> = client
        .seat_events()
        .iter()
        .filter_map(|e| match e {
            SeatEvent::Axis {
                horizontal: false,
                value,
            } => Some(*value),
            _ => None,
        })
        .collect();
    assert_eq!(values, [6., 4.]);
}

#[test]
fn a_button_does_not_cancel_a_client_gesture() {
    use crate::testkit::input_codes::BTN_LEFT;
    let (mut fixture, mut client, _) = one_window();
    client.create_gestures().unwrap();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).unwrap();
    fixture.inject(InputEvent::Gesture(GestureEvent::SwipeBegin {
        fingers: 3,
        time_us: 1000,
    }));
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.inject(InputEvent::Gesture(GestureEvent::SwipeEnd {
        cancelled: false,
        time_us: 3000,
    }));
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(
        client.gestures(),
        [
            ReceivedGesture::SwipeBegin { fingers: 3 },
            ReceivedGesture::SwipeEnd { cancelled: false },
        ]
    );
}

#[test]
fn unbound_direction_replays_the_begin_and_reset_cancels_exactly_once() {
    use crate::input::GestureEvent::*;
    let (mut fixture, mut client, _) = one_window();
    let config = crate::config::parse(
        "[[input.gestures.bindings]]\nfingers=3\ngesture='swipe-left'\naction='next-group'",
    )
    .unwrap();
    fixture.state_mut().use_config(config);
    client.create_gestures().unwrap();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).unwrap();
    for event in [
        SwipeBegin {
            fingers: 3,
            time_us: 0,
        },
        SwipeUpdate {
            delta: koke_geom::Point::new(1., 0.),
            time_us: 1000,
        },
        SwipeUpdate {
            delta: koke_geom::Point::new(8., 0.),
            time_us: 2000,
        },
    ] {
        fixture.inject(InputEvent::Gesture(event));
    }
    fixture.inject(InputEvent::PointerReset);
    fixture.inject(InputEvent::Gesture(SwipeEnd {
        cancelled: false,
        time_us: 4000,
    }));
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(
        client.gestures(),
        [
            ReceivedGesture::SwipeBegin { fingers: 3 },
            ReceivedGesture::SwipeUpdate { dx: 1., dy: 0. },
            ReceivedGesture::SwipeUpdate { dx: 8., dy: 0. },
            ReceivedGesture::SwipeEnd { cancelled: true },
        ]
    );
}

#[test]
fn unavailable_hold_binding_forwards_begin_before_release() {
    use crate::input::GestureEvent::*;
    let (mut fixture, mut client, _) = one_window();
    let config = crate::config::parse(
        "[[input.gestures.bindings]]\nfingers=4\ngesture='hold'\naction='next-group'",
    )
    .unwrap();
    fixture.state_mut().use_config(config);
    client.create_gestures().unwrap();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).unwrap();
    fixture.inject(InputEvent::Gesture(HoldBegin {
        fingers: 4,
        time_us: 1000,
    }));
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(
        client.gestures(),
        [ReceivedGesture::HoldBegin { fingers: 4 }]
    );
}
