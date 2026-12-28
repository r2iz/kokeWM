// SPDX-License-Identifier: GPL-3.0-or-later
//! Gestures that do what a key binding does (ADR-049): once, as the fingers lift.

use koke_geom::Point;

use crate::config::parse;
use crate::input::GestureEvent::{self, *};
use crate::input::InputEvent;
use crate::testkit::client::ReceivedGesture;
use crate::testkit::fixture::Fixture;

const MS: u64 = 1000;

/// A desk whose `gesture` of three fingers does what `does` says, the pointer on it.
fn with(gesture: &str, does: &str) -> Fixture {
    let mut f = Fixture::new().expect("a fixture");
    f.pointer_at(10.0, 10.0);
    bind(&mut f, gesture, does);
    f
}

fn bind(f: &mut Fixture, gesture: &str, does: &str) {
    let text = format!("[[input.gestures.bindings]]\nfingers = 3\ngesture = '{gesture}'\n{does}");
    f.state_mut().use_config(parse(&text).expect("valid"));
}

fn inject(f: &mut Fixture, events: impl IntoIterator<Item = GestureEvent>) {
    for event in events {
        f.inject(InputEvent::Gesture(event));
    }
}

/// Three fingers move `pixels` up in 200 ms, rest a while and lift.
fn swipe_up(pixels: f64, cancelled: bool) -> [GestureEvent; 5] {
    let update = |part: f64, ms: u64| SwipeUpdate {
        delta: Point::new(0.0, -pixels * part),
        time_us: ms * MS,
    };
    [
        SwipeBegin {
            fingers: 3,
            time_us: 0,
        },
        update(0.5, 100),
        update(0.5, 200),
        update(0.0, 400),
        SwipeEnd {
            cancelled,
            time_us: 500 * MS,
        },
    ]
}

fn hold(cancelled: bool) -> [GestureEvent; 2] {
    [
        HoldBegin {
            fingers: 3,
            time_us: 0,
        },
        HoldEnd {
            cancelled,
            time_us: 300 * MS,
        },
    ]
}

const SPAWN: &str = "spawn = ['a-program', 'an argument']";

fn started(f: &Fixture) -> usize {
    let programs = &f.backend().programs;
    assert!(
        programs
            .iter()
            .all(|argv| argv == &["a-program", "an argument"]),
        "{programs:?}"
    );
    programs.len()
}

/// Half of the 240 pixels of `distance` is the way to go.
#[test]
fn a_swipe_starts_its_program_once_as_the_fingers_lift_far_enough() {
    let mut f = with("swipe-up", SPAWN);
    let far = swipe_up(400.0, false);
    inject(&mut f, far[..4].iter().cloned());
    assert_eq!(started(&f), 0, "the fingers are down");
    inject(&mut f, far[4..].iter().cloned());
    assert_eq!(started(&f), 1);

    inject(&mut f, swipe_up(100.0, false));
    assert_eq!(started(&f), 1, "not far enough");
    inject(&mut f, swipe_up(400.0, true));
    assert_eq!(started(&f), 1, "cancelled");
    let back = |events: [GestureEvent; 5]| {
        let mut events = events.to_vec();
        events[3] = SwipeUpdate {
            delta: Point::new(0.0, 390.0),
            time_us: 400 * MS,
        };
        events
    };
    inject(&mut f, back(swipe_up(400.0, false)));
    assert_eq!(started(&f), 1, "the fingers went back");
    inject(&mut f, swipe_up(130.0, false));
    assert_eq!(started(&f), 2);
}

/// Going back is no taking back by itself: what counts is the way left as the fingers lift.
#[test]
fn a_swipe_that_goes_back_starts_its_program_from_half_the_way_on() {
    let text =
        format!("inertia_ms = 0\nbindings = [{{ fingers = 3, gesture = 'swipe-up', {SPAWN} }}]");
    for (back, starts) in [(30.0, 1), (60.0, 1), (61.0, 0)] {
        let mut f = Fixture::new().expect("a fixture");
        f.pointer_at(10.0, 10.0);
        (f.state_mut()).use_config(parse(&format!("[input.gestures]\n{text}")).expect("valid"));
        let mut events = swipe_up(180.0, false);
        events[3] = SwipeUpdate {
            delta: Point::new(0.0, back),
            time_us: 400 * MS,
        };
        inject(&mut f, events);
        assert_eq!(started(&f), starts, "180 pixels up, {back} down");
    }
}

/// A quick short swipe goes on with the speed it has as the fingers lift, unless `inertia_ms`
/// is 0.
#[test]
fn a_quick_swipe_starts_its_program_before_half_the_way() {
    for (inertia, starts) in [(None, 1), (Some(90), 1), (Some(0), 0)] {
        let mut f = Fixture::new().expect("a fixture");
        f.pointer_at(10.0, 10.0);
        let inertia = inertia.map_or(String::new(), |ms| format!("inertia_ms = {ms}\n"));
        let text = format!(
            "[input.gestures]\n{inertia}[[input.gestures.bindings]]\nfingers = 3\n\
             gesture = 'swipe-up'\n{SPAWN}"
        );
        f.state_mut().use_config(parse(&text).expect("valid"));
        let quick = [
            SwipeBegin {
                fingers: 3,
                time_us: 0,
            },
            SwipeUpdate {
                delta: Point::new(0.0, -48.0),
                time_us: 20 * MS,
            },
            SwipeEnd {
                cancelled: false,
                time_us: 20 * MS,
            },
        ];
        inject(&mut f, quick);
        assert_eq!(started(&f), starts, "a fifth of the way, {inertia:?}");
    }
}

#[test]
fn a_hold_and_a_pinch_act_at_their_end() {
    let mut f = with("hold", SPAWN);
    let events = hold(false);
    inject(&mut f, events[..1].iter().cloned());
    assert_eq!(started(&f), 0);
    inject(&mut f, events[1..].iter().cloned());
    assert_eq!(started(&f), 1);
    inject(&mut f, hold(true));
    assert_eq!(started(&f), 1, "the fingers moved on");

    bind(&mut f, "pinch-in", SPAWN);
    let pinch = |scale: f64| {
        [
            PinchBegin {
                fingers: 3,
                time_us: 0,
            },
            PinchUpdate {
                delta: Point::new(0.0, 0.0),
                scale,
                rotation: 0.0,
                time_us: 200 * MS,
            },
            PinchEnd {
                cancelled: false,
                time_us: 500 * MS,
            },
        ]
    };
    inject(&mut f, pinch(0.5));
    assert_eq!(started(&f), 2);
    inject(&mut f, pinch(0.9));
    assert_eq!(started(&f), 2, "not far enough");
    inject(&mut f, pinch(2.0));
    assert_eq!(started(&f), 2, "the other way");
}

#[test]
fn a_gesture_does_what_the_key_does() {
    let mut f = with("swipe-up", "vt = 3");
    inject(&mut f, swipe_up(400.0, false));
    assert_eq!(f.backend().vt_switches, [3]);
    bind(&mut f, "swipe-up", "action = 'exit'");
    inject(&mut f, swipe_up(400.0, false));
    assert_eq!(f.backend().exits, 0, "as a key, it asks for a second one");
    inject(&mut f, swipe_up(400.0, false));
    assert_eq!(f.backend().exits, 1);
}

#[test]
fn a_client_that_inhibits_the_shortcuts_gets_the_gestures_not_bound_for_it() {
    let mut f = with("swipe-up", SPAWN);
    let mut client = f.connect().expect("a client");
    client.create_gestures().expect("the gestures");
    let window = f.map_toplevel(&mut client).expect("a window");
    client.inhibit_shortcuts(window).expect("an inhibitor");
    f.pointer_at(20.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(f.state().shortcuts_inhibited());

    inject(&mut f, swipe_up(400.0, false));
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(started(&f), 0);
    let got = client.gestures();
    assert_eq!(
        got.first(),
        Some(&ReceivedGesture::SwipeBegin { fingers: 3 })
    );
    assert_eq!(
        got.last(),
        Some(&ReceivedGesture::SwipeEnd { cancelled: false })
    );

    let got = got.len();
    bind(
        &mut f,
        "swipe-up",
        &format!("{SPAWN}\nwhen_inhibited = true"),
    );
    inject(&mut f, swipe_up(400.0, false));
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(started(&f), 1);
    assert_eq!(client.gestures().len(), got);
}

#[test]
fn a_locked_session_starts_nothing() {
    let mut f = with("swipe-up", SPAWN);
    let mut locker = f.connect().expect("a client");
    let events = swipe_up(400.0, false);
    inject(&mut f, events[..4].iter().cloned());
    locker.lock_session().expect("a lock");
    f.roundtrip(&mut locker).expect("a roundtrip");
    assert!(f.state().session_locked());
    inject(&mut f, events[4..].iter().cloned());
    inject(&mut f, swipe_up(400.0, false));
    assert_eq!(started(&f), 0);
}
