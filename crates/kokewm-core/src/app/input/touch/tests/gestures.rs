// SPDX-License-Identifier: GPL-3.0-or-later
//! The gestures of three fingers and more on a screen: the clients' until they are told, then
//! the desktop's.

use super::TouchSaid::{Cancel, Down, Up};
use super::*;
use crate::app::overview::Phase;
use crate::app::virtual_outputs::mode;
use crate::config::parse;
use crate::input::GestureEvent::{SwipeBegin, SwipeEnd, SwipeUpdate};
use crate::input::binding::Crossing;
use crate::testkit::input_codes::BTN_LEFT;

const SPAWN: &str = "spawn = ['a-program', 'an argument']";

fn started(f: &Fixture) -> usize {
    f.backend().programs.len()
}

/// The screen's `gesture` of three fingers does what `does` says.
fn bind(f: &mut Fixture, gesture: &str, does: &str) {
    let text =
        format!("[[input.touch.gestures.bindings]]\nfingers = 3\ngesture = '{gesture}'\n{does}");
    f.use_config(parse(&text).expect("valid"));
}

/// Three fingers on the screen, 40 apart, the first at (`x`, `y`).
struct Three {
    hand: Hand,
    x: f64,
    y: f64,
}

impl Three {
    fn down(f: &mut Fixture, x: f64, y: f64) -> Self {
        let mut three = Self {
            hand: Hand::new(PANEL),
            x,
            y,
        };
        for slot in 0..3 {
            three.hand.time_us += 10_000;
            three.hand.down(f, slot, three.at(slot), y);
        }
        three
    }

    fn at(&self, slot: i32) -> f64 {
        self.x + 40.0 * f64::from(slot)
    }

    /// They go (`dx`, `dy`) on together, in 100 ms, and rest there.
    fn go(&mut self, f: &mut Fixture, dx: f64, dy: f64) {
        for (part, takes_us) in [0.25, 0.5, 0.75, 1.0, 1.0]
            .iter()
            .zip([25_000; 4].iter().chain(&[200_000]))
        {
            let to = |slot: i32| {
                let x = self.at(slot) + dx * part;
                (slot, FingerAction::Motion(at(x, self.y + dy * part)))
            };
            let all = [to(0), to(1), to(2)];
            self.hand.time_us += takes_us;
            self.hand.does(f, &all);
        }
        self.x += dx;
        self.y += dy;
    }

    fn lift(&mut self, f: &mut Fixture) {
        for slot in 0..3 {
            self.hand.up(f, slot);
        }
    }
}

fn cancels(said: &[TouchSaid]) -> usize {
    said.iter().filter(|said| **said == Cancel).count()
}

#[test]
fn a_bound_swipe_is_taken_from_the_client_and_acts_once_as_the_fingers_lift() {
    let (mut f, mut client, _) = with_panel();
    bind(&mut f, "swipe-up", SPAWN);
    let mut three = Three::down(&mut f, 5.0, 40.0);
    let said = fingers(&mut f, &mut client);
    assert!(
        matches!(said[0], Down(0, ..)),
        "it has the finger: {said:?}"
    );
    // The window is 64 wide: the third finger is on nothing.
    three.go(&mut f, 0.0, -10.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(cancels(&said), 0, "too near to tell: {said:?}");
    three.go(&mut f, 0.0, -20.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!((cancels(&said), said.last()), (1, Some(&Cancel)));
    three.lift(&mut f);
    assert_eq!(started(&f), 0, "not half of the way");
    assert_eq!(told(&mut f, &mut client), (vec![], vec![]));
    assert_at_rest(&f);

    let mut three = Three::down(&mut f, 5.0, 400.0);
    three.go(&mut f, 0.0, -200.0);
    assert_eq!(started(&f), 0, "the fingers are down");
    three.lift(&mut f);
    assert_eq!(started(&f), 1);
    assert_at_rest(&f);
}

/// Every way of three fingers but the bound one is the client's to the end.
#[test]
fn what_is_not_bound_is_the_clients() {
    let (mut f, mut client, _) = with_panel();
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 200.0, 200.0);
    let text = format!("[[input.gestures.bindings]]\nfingers = 3\ngesture = 'swipe-up'\n{SPAWN}");
    let of_the_touchpad = parse(&text).expect("valid");
    let cases: [(&str, (f64, f64)); 2] = [
        ("another way", (0.0, 190.0)),
        ("a touchpad's", (0.0, -190.0)),
    ];
    for (what, (dx, dy)) in cases {
        if what == "a touchpad's" {
            f.use_config(of_the_touchpad.clone());
        } else {
            bind(&mut f, "swipe-up", SPAWN);
        }
        let mut three = Three::down(&mut f, 210.0, 220.0);
        three.go(&mut f, dx, dy);
        three.lift(&mut f);
        let said = fingers(&mut f, &mut client);
        assert_eq!(cancels(&said), 0, "{what}: {said:?}");
        assert_eq!(
            said.iter().filter(|s| matches!(s, Up(_))).count(),
            2,
            "{what}: {said:?}"
        );
        assert_eq!(started(&f), 0, "{what}");
        assert_at_rest(&f);
    }

    // Two fingers of three, and a fourth.
    bind(&mut f, "swipe-up", SPAWN);
    let mut hand = Hand::new(PANEL);
    for (slot, y) in [(0, 220.0), (1, 220.0)] {
        hand.down(&mut f, slot, 210.0 + 40.0 * f64::from(slot), y);
    }
    let up = |to: f64| {
        move |slot: i32| {
            (
                slot,
                FingerAction::Motion(at(210.0 + 40.0 * f64::from(slot), to)),
            )
        }
    };
    hand.does(&mut f, &[up(20.0)(0), up(20.0)(1)]);
    for slot in [2, 3] {
        hand.down(&mut f, slot, 210.0 + 40.0 * f64::from(slot), 420.0);
    }
    let all: Vec<_> = (0..4).map(up(5.0)).collect();
    hand.does(&mut f, &all);
    for slot in 0..4 {
        hand.up(&mut f, slot);
    }
    assert_eq!(cancels(&fingers(&mut f, &mut client)), 0);
    assert_eq!(started(&f), 0);
}

#[test]
fn a_touchpad_does_not_do_what_is_bound_for_the_screen() {
    let (mut f, _client, _) = with_panel();
    f.pointer_at(10.0, 10.0);
    bind(&mut f, "swipe-up", SPAWN);
    let events = [
        SwipeBegin {
            fingers: 3,
            time_us: 0,
        },
        SwipeUpdate {
            delta: Point::new(0.0, -400.0),
            time_us: 200_000,
        },
        SwipeEnd {
            cancelled: false,
            time_us: 500_000,
        },
    ];
    for event in events {
        f.inject(InputEvent::Gesture(event));
    }
    assert_eq!(started(&f), 0);
}

#[test]
fn fingers_that_close_pinch_in_and_ones_that_open_do_not() {
    let (mut f, _client, _) = with_panel();
    bind(&mut f, "pinch-in", SPAWN);
    for (from, to, starts) in [(200.0, 60.0, 1), (60.0, 200.0, 0), (200.0, 160.0, 0)] {
        let before = started(&f);
        let mut hand = Hand::new(PANEL);
        let places = |r: f64| {
            [
                (640.0, 400.0 - r),
                (640.0 - r, 400.0 + r),
                (640.0 + r, 400.0 + r),
            ]
        };
        for (slot, (x, y)) in (0..).zip(places(from)) {
            hand.down(&mut f, slot, x, y);
        }
        for step in 1..=8 {
            let r = from + (to - from) * f64::from(step) / 8.0;
            let to: Vec<_> = (0..)
                .zip(places(r))
                .map(|(slot, (x, y))| (slot, FingerAction::Motion(at(x, y))))
                .collect();
            hand.time_us += 20_000;
            hand.does(&mut f, &to);
        }
        hand.time_us += 200_000;
        let to: Vec<_> = (0..)
            .zip(places(to))
            .map(|(slot, (x, y))| (slot, FingerAction::Motion(at(x, y))))
            .collect();
        hand.does(&mut f, &to);
        for slot in 0..3 {
            hand.up(&mut f, slot);
        }
        assert_eq!(started(&f) - before, starts, "{from} to {to:?}");
        assert_at_rest(&f);
    }
}

/// The expo follows the fingers, on the screen they are on, and the fingers do nothing to it.
#[test]
fn the_expo_opens_with_the_fingers() {
    let (mut f, _client, _) = with_panel();
    workspaces(&mut f);
    bind(&mut f, "swipe-up", "action = 'expo'");
    let mut three = Three::down(&mut f, 600.0, 700.0);
    three.go(&mut f, 0.0, -60.0);
    assert!(f.state().mode_owns_pointer(), "it is held open");
    three.go(&mut f, 0.0, -200.0);
    // One more finger, on a workspace of it.
    three.hand.down(&mut f, 7, 960.0, 400.0);
    three.hand.up(&mut f, 7);
    let shown = f.state().windows.shown_group(f.output_id());
    assert_eq!(shown.map(|group| group.0), Some(1), "nothing is chosen");
    three.lift(&mut f);
    assert!(matches!(
        f.state().overview_phase(),
        Phase::Opening | Phase::Active
    ));
    assert_at_rest(&f);
    // The next one chooses.
    settles(&mut f);
    three.hand.down(&mut f, 0, 960.0, 400.0);
    three.hand.up(&mut f, 0);
    let shown = f.state().windows.shown_group(f.output_id());
    assert_eq!(shown.map(|group| group.0), Some(2));
}

/// What takes the fingers back in the middle of a gesture ends it without its action.
#[test]
fn a_gesture_taken_back_does_nothing() {
    type Takes = (&'static str, fn(&mut Fixture, &mut Hand));
    let ends: [Takes; 5] = [
        ("the screen", |f, hand| {
            hand.does(f, &[(1, FingerAction::Cancel)]);
        }),
        ("a pause", |f, _| {
            f.state_mut().session_pausing();
            f.inject(InputEvent::PointerReset);
        }),
        ("a lock", |f, _| {
            let mut locker = lock(f);
            unlock(f, &mut locker);
        }),
        ("a mouse", |f, _| {
            f.button(BTN_LEFT, true);
            f.button(BTN_LEFT, false);
        }),
        ("the screen goes", |f, _| {
            unplug(f, PANEL);
            plug(f, touch_screen(PANEL, "a panel"));
        }),
    ];
    for (what, end) in ends {
        let (mut f, _client, _) = with_panel();
        bind(&mut f, "swipe-up", SPAWN);
        let mut three = Three::down(&mut f, 5.0, 400.0);
        three.go(&mut f, 0.0, -200.0);
        end(&mut f, &mut three.hand);
        three.go(&mut f, 0.0, -20.0);
        three.lift(&mut f);
        assert_eq!(started(&f), 0, "{what}");
        assert!(!f.state().agent_input_busy(), "{what}");
        assert_at_rest(&f);
        let mut three = Three::down(&mut f, 5.0, 400.0);
        three.go(&mut f, 0.0, -200.0);
        three.lift(&mut f);
        assert_eq!(started(&f), 1, "{what}: the next one works");
    }
}

/// A window that a finger moves is not let go for a gesture, and the lock has none.
#[test]
fn fingers_with_something_in_hand_or_on_the_lock_make_no_gesture() {
    let (mut f, _client, _) = with_panel();
    bind(&mut f, "swipe-up", SPAWN);
    let mut locker = lock(&mut f);
    fingers(&mut f, &mut locker);
    let mut three = Three::down(&mut f, 600.0, 600.0);
    three.go(&mut f, 0.0, -200.0);
    three.lift(&mut f);
    assert_eq!(started(&f), 0);
    assert_eq!(cancels(&fingers(&mut f, &mut locker)), 0);
    unlock(&mut f, &mut locker);

    let id = window_ids(&f)[0];
    f.key(crate::testkit::input_codes::KEY_LEFTMETA, true);
    let mut three = Three::down(&mut f, 10.0, 40.0);
    f.key(crate::testkit::input_codes::KEY_LEFTMETA, false);
    assert!(f.state().interactive.is_active());
    three.go(&mut f, 100.0, 0.0);
    three.y = 400.0;
    three.go(&mut f, 0.0, -200.0);
    three.lift(&mut f);
    assert_eq!(started(&f), 0);
    let at = f.state().windows.rect(id).expect("a window").origin();
    assert_eq!((at.x(), at.y()), (100.0, 160.0));
    assert_at_rest(&f);
}

/// A gesture whose action has nothing to open, or that something else forbids, takes nothing
/// from the clients.
#[test]
fn a_gesture_that_cannot_begin_leaves_the_clients_their_fingers() {
    let remote = |pressed| InputEvent::VirtualButton {
        pointer: 3,
        button: BTN_LEFT,
        pressed,
        time_us: 0,
    };
    for (what, does, touches) in [
        ("one workspace makes no cube", "action = 'cube'", 2),
        // The first finger moves the pointer that has it.
        ("a remote pointer has a button down", SPAWN, 1),
    ] {
        let (mut f, mut client, _) = with_panel();
        let id = window_ids(&f)[0];
        place_window(&mut f, id, 200.0, 200.0);
        bind(&mut f, "swipe-up", does);
        f.pointer_at(1000.0, 700.0);
        if does == SPAWN {
            f.inject(remote(true));
        }
        let mut three = Three::down(&mut f, 210.0, 220.0);
        three.go(&mut f, 0.0, -200.0);
        three.lift(&mut f);
        if does == SPAWN {
            f.inject(remote(false));
        }
        let said = fingers(&mut f, &mut client);
        let ups = said.iter().filter(|s| matches!(s, Up(_))).count();
        assert_eq!((cancels(&said), ups), (0, touches), "{what}: {said:?}");
        assert_eq!(started(&f), 0, "{what}");
        assert_at_rest(&f);
    }
}

/// A client that takes no fingers, with a window of 600 x 400 at the origin.
fn unaware(f: &mut Fixture) -> TestClient {
    let mut client = f.connect().expect("a client");
    let contents = crate::testkit::client::ShmContents::White {
        width: 600,
        height: 400,
    };
    f.map_toplevel_with(&mut client, contents, |_, _| Ok(()))
        .expect("a window");
    let id = f.state().windows.focus().expect("a window");
    place_window(f, id, 0.0, 0.0);
    told(f, &mut client);
    client
}

/// What a finger drags in a mouse's stead is not let go for a gesture.
#[test]
fn a_finger_that_drags_a_clients_goes_on_with_it() {
    let (mut f, _client, _) = with_panel();
    let mut client = unaware(&mut f);
    bind(&mut f, "swipe-up", SPAWN);
    let mut three = Three {
        hand: Hand::new(PANEL),
        x: 200.0,
        y: 350.0,
    };
    three.hand.down(&mut f, 0, 200.0, 310.0);
    three.hand.moves(&mut f, 0, 200.0, 350.0);
    three.hand.down(&mut f, 1, 240.0, 350.0);
    three.hand.down(&mut f, 2, 280.0, 350.0);
    told(&mut f, &mut client);
    three.go(&mut f, 0.0, -200.0);
    let (_, said) = told(&mut f, &mut client);
    assert_eq!(said.last(), Some(&SeatEvent::Motion { x: 200.0, y: 150.0 }));
    three.hand.up(&mut f, 0);
    let (_, said) = told(&mut f, &mut client);
    let up = SeatEvent::Button {
        button: BTN_LEFT,
        pressed: false,
    };
    assert_eq!(said.first(), Some(&up), "{said:?}");
    three.hand.up(&mut f, 1);
    three.hand.up(&mut f, 2);
    assert_eq!(started(&f), 0);
    assert_at_rest(&f);
}

/// Two fingers scroll, and a third makes a gesture that has nothing to open: they go on.
#[test]
fn a_gesture_that_cannot_begin_leaves_two_fingers_their_scroll() {
    let (mut f, _client, _) = with_panel();
    let mut client = unaware(&mut f);
    bind(&mut f, "swipe-up", "action = 'cube'");
    let mut three = Three::down(&mut f, 200.0, 350.0);
    three.go(&mut f, 0.0, -200.0);
    assert!(!f.state().mode_owns_pointer(), "one workspace");
    three.hand.up(&mut f, 2);
    let (_, said) = told(&mut f, &mut client);
    let scrolls = |said: &[SeatEvent]| {
        let steps = said.iter().filter_map(|event| match event {
            SeatEvent::Axis { value, .. } => Some(*value),
            _ => None,
        });
        steps.sum::<f64>()
    };
    let ends = |said: &[SeatEvent]| said.iter().any(|e| matches!(e, SeatEvent::AxisStop(_)));
    assert_eq!((scrolls(&said), ends(&said)), (200.0, false), "{said:?}");
    let on = [
        (0, FingerAction::Motion(at(200.0, 120.0))),
        (1, FingerAction::Motion(at(240.0, 120.0))),
    ];
    three.hand.does(&mut f, &on);
    let (_, said) = told(&mut f, &mut client);
    assert_eq!((scrolls(&said), ends(&said)), (30.0, false), "{said:?}");
    three.hand.up(&mut f, 1);
    three.hand.up(&mut f, 0);
    let (_, said) = told(&mut f, &mut client);
    assert!(ends(&said), "{said:?}");
    assert_at_rest(&f);
}

/// The application that has the keyboard takes the shortcuts between the last move and the
/// lift.
#[test]
fn a_gesture_whose_shortcuts_are_inhibited_before_the_lift_does_nothing() {
    for (says, starts) in [("", 0), ("\nwhen_inhibited = true", 1)] {
        let (mut f, mut client, window) = with_panel();
        bind(&mut f, "swipe-up", &format!("{SPAWN}{says}"));
        let mut three = Three::down(&mut f, 600.0, 600.0);
        three.go(&mut f, 0.0, -200.0);
        client.inhibit_shortcuts(window).expect("an inhibitor");
        f.roundtrip(&mut client).expect("a roundtrip");
        assert!(f.state().shortcuts_inhibited());
        three.lift(&mut f);
        assert_eq!(started(&f), starts, "{says:?}");
        assert_at_rest(&f);
    }
}

/// Another finger comes down in the slot of one of the gesture's in the frame that lifts it:
/// the gesture ended there.
#[test]
fn a_finger_in_the_slot_of_one_that_lifted_is_none_of_the_gestures() {
    for (goes, starts) in [(-200.0, 1), (-60.0, 0)] {
        let (mut f, _client, _) = with_panel();
        bind(&mut f, "swipe-up", SPAWN);
        let mut three = Three::down(&mut f, 600.0, 600.0);
        three.go(&mut f, 0.0, goes);
        let far = if starts == 1 { 790.0 } else { 10.0 };
        let changes = [
            (2, FingerAction::Up),
            (2, FingerAction::Down(at(680.0, far))),
        ];
        three.hand.does(&mut f, &changes);
        assert_eq!(started(&f), starts, "it ended as the finger lifted");
        three.lift(&mut f);
        assert_eq!(started(&f), starts);
        assert_at_rest(&f);
    }
}

/// The pointer goes over though a finger left it on nothing, and is shown there.
#[test]
fn the_pointer_a_finger_left_goes_to_the_virtual_output() {
    let mut f = Fixture::new().expect("a fixture");
    connect_monitors(&mut f);
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let state = f.state_mut();
    let wanted = mode(1280, 720, 60).expect("a mode");
    state.want_virtual_output(wanted).expect("room");
    let made = f.follow_virtual_outputs()[0];
    let mut three = Three::down(&mut f, 5.0, 400.0);
    three.lift(&mut f);
    assert!(f.state().input.touches.pointer_rests());
    f.state_mut().cross_on_a_binding(Crossing::Pointer);
    assert_eq!(f.state().pointer_output(), Some(made));
    assert!(!f.state().input.touches.pointer_rests(), "it is shown");
}
