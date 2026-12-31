// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes down as the policy is awaited is for what was there then: if its answer puts
//! something else there, or the screen elsewhere, nobody has it.

use koke_geom::GlobalLogical;

use super::TouchSaid::{Down, Frame, Motion, Up};
use super::pinned::{answered, config, focus, pen, pen_and_fingers};
use super::*;
use crate::app::virtual_outputs::mode;
use crate::input::OutputId;
use crate::input::hold::HOLD_CAPACITY;
use crate::input::tablet::ToolAction;

/// A client that takes the fingers if it `takes` them, with one window (64x48) at the origin.
fn with_window(f: &mut Fixture, takes: bool) -> (TestClient, WindowId) {
    let mut client = f.connect().expect("a client");
    f.roundtrip(&mut client).expect("a roundtrip");
    if takes {
        client.take_touch().expect("the fingers");
    }
    f.map_toplevel(&mut client).expect("a window");
    let id = f.state().windows.focus().expect("the new window");
    place_window(f, id, 0.0, 0.0);
    told(f, &mut client);
    (client, id)
}

#[test]
fn a_finger_that_waits_is_for_the_window_it_came_down_on() {
    for (of_before, of_after) in [(true, true), (true, false), (false, true), (false, false)] {
        for goes in [true, false] {
            let what = format!("wl_touch {of_before} then {of_after}, it goes: {goes}");
            let mut f = Fixture::new().expect("a fixture");
            plug(&mut f, touch_screen(PANEL, "a panel"));
            let (mut after, below) = with_window(&mut f, of_after);
            let (mut before, above) = with_window(&mut f, of_before);
            let awaited = f.state_mut().policy.pretend_awaiting();
            let mut hand = Hand::new(PANEL);
            hand.down(&mut f, 0, 10.0, 10.0);
            hand.moves(&mut f, 0, 40.0, 10.0);
            // The policy's answer.
            if goes {
                place_window(&mut f, above, 700.0, 400.0);
            } else {
                f.state_mut().reassign(vec![WmOp::Raise(below)]);
            }
            for client in [&mut before, &mut after] {
                told(&mut f, client);
            }
            let focused = f.state().windows.focus();
            answered(&mut f, awaited);
            hand.up(&mut f, 0);

            for client in [&mut before, &mut after] {
                assert_eq!(told(&mut f, client), (vec![], vec![]), "{what}");
            }
            assert_eq!(f.state().windows.focus(), focused, "{what}");
            assert_at_rest(&f);
            assert!(!f.state().is_touched(PANEL), "{what}");
            // The next one is the window's that is there now.
            hand.down(&mut f, 0, 10.0, 10.0);
            hand.up(&mut f, 0);
            assert_ne!(told(&mut f, &mut after), (vec![], vec![]), "{what}");
        }
    }
}

/// The screen is on the output with the focus, which the policy moves to another.
#[test]
fn a_finger_that_waits_is_for_the_output_it_came_down_on() {
    for takes in [true, false] {
        let mut f = Fixture::two_outputs().expect("two outputs");
        f.use_config(config("[input.touch]\noutput = 'focused'"));
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let (mut second, there) = with_window(&mut f, takes);
        place_window(&mut f, there, 1280.0, 0.0);
        let (mut first, _) = with_window(&mut f, takes);
        let awaited = f.state_mut().policy.pretend_awaiting();
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, 10.0, 10.0);
        focus(&mut f, there);
        for client in [&mut first, &mut second] {
            told(&mut f, client);
        }
        answered(&mut f, awaited);
        hand.moves(&mut f, 0, 40.0, 10.0);
        hand.up(&mut f, 0);
        for client in [&mut first, &mut second] {
            assert_eq!(told(&mut f, client), (vec![], vec![]), "wl_touch: {takes}");
        }
        assert_eq!(f.state().windows.focus(), Some(there));
        assert_at_rest(&f);
    }
}

/// Of two fingers that wait, one is still on what it came down on: that one goes on alone.
#[test]
fn a_finger_beside_one_that_is_nobodys_goes_on() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut client, stays) = with_window(&mut f, true);
    let (mut other, moves) = with_window(&mut f, true);
    place_window(&mut f, moves, 200.0, 0.0);
    let awaited = f.state_mut().policy.pretend_awaiting();
    let mut hand = Hand::new(PANEL);
    let both = [
        (0, FingerAction::Down(at(210.0, 10.0))),
        (1, FingerAction::Down(at(10.0, 10.0))),
    ];
    hand.does(&mut f, &both);
    place_window(&mut f, moves, 700.0, 400.0);
    answered(&mut f, awaited);
    hand.moves(&mut f, 0, 220.0, 10.0);
    hand.moves(&mut f, 1, 20.0, 10.0);
    hand.up(&mut f, 0);
    hand.up(&mut f, 1);
    assert_eq!(told(&mut f, &mut other), (vec![], vec![]));
    let said = fingers(&mut f, &mut client);
    assert!(
        matches!(
            said[..],
            [
                Down(_, _, 10.0, 10.0),
                Frame,
                Motion(_, 20.0, 10.0),
                Frame,
                Up(_),
                Frame
            ]
        ),
        "{said:?}"
    );
    assert!(f.state().windows.rect(stays).is_some());
    assert_at_rest(&f);
}

/// Three fingers that swipe as the policy is awaited are on what they came down on, whatever the
/// first of them raises.
#[test]
fn what_a_finger_itself_changes_takes_no_other_finger_back() {
    let mut f = Fixture::new().expect("a fixture");
    f.use_config(config(
        "[[input.touch.gestures.bindings]]\nfingers = 3\ngesture = 'swipe-down'\n\
         spawn = ['a-program']",
    ));
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (_below, below) = with_window(&mut f, true);
    place_window(&mut f, below, 0.0, 0.0);
    let (_above, above) = with_window(&mut f, true);
    place_window(&mut f, above, 30.0, 0.0);
    let awaited = f.state_mut().policy.pretend_awaiting();
    let mut hand = Hand::new(PANEL);
    let three = |y: f64, action: fn([f64; 2]) -> FingerAction| {
        [0, 1, 2].map(|slot| (slot, action(at(10.0 + 25.0 * f64::from(slot), y))))
    };
    for finger in three(10.0, FingerAction::Down) {
        hand.does(&mut f, &[finger]);
    }
    answered(&mut f, awaited);
    for y in [100.0, 200.0, 300.0] {
        hand.does(&mut f, &three(y, FingerAction::Motion));
    }
    for slot in 0..3 {
        hand.up(&mut f, slot);
    }
    assert_eq!(f.backend().programs.len(), 1);
    assert_at_rest(&f);
}

/// Two taps as the policy is awaited: the first one raises what covers the place of the second,
/// which is for what was there then.
#[test]
fn a_second_tap_that_waits_is_for_what_it_came_down_on() {
    for takes in [true, false] {
        let mut f = Fixture::new().expect("a fixture");
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let (mut below, id) = with_window(&mut f, takes);
        place_window(&mut f, id, 30.0, 0.0);
        let (mut above, _) = with_window(&mut f, takes);
        told(&mut f, &mut below);
        let awaited = f.state_mut().policy.pretend_awaiting();
        let mut hand = Hand::new(PANEL);
        for x in [80.0, 40.0] {
            hand.down(&mut f, 0, x, 10.0);
            hand.up(&mut f, 0);
        }
        answered(&mut f, awaited);
        assert_eq!(f.state().windows.focus(), Some(id), "wl_touch: {takes}");
        assert_eq!(told(&mut f, &mut above), (vec![], vec![]));
        assert_eq!(presses(&mut f, &mut below), 1, "wl_touch: {takes}");
        assert_at_rest(&f);
    }
}

/// Two windows of clients of their own that do not take the fingers, one over the left half of the
/// other: a tap at [`BARE`] raises the lower one, which is at [`COVERED`] too then.
fn one_over_another(f: &mut Fixture) -> ((TestClient, WindowId), TestClient) {
    let (mut below, id) = with_window(f, false);
    place_window(f, id, 30.0, 0.0);
    let (above, _) = with_window(f, false);
    told(f, &mut below);
    ((below, id), above)
}

const BARE: f64 = 80.0;
const COVERED: f64 = 40.0;

/// How often `client` was told of a press since, each of which ended before the next one.
fn presses(f: &mut Fixture, client: &mut TestClient) -> usize {
    let (touched, pointer) = told(f, client);
    let fingers = touched.iter().filter_map(|said| match said {
        Down(..) => Some(true),
        Up(_) => Some(false),
        _ => None,
    });
    let buttons = pointer.iter().filter_map(|event| match event {
        SeatEvent::Button { pressed, .. } => Some(*pressed),
        _ => None,
    });
    let told: [Vec<bool>; 2] = [fingers.collect(), buttons.collect()];
    let presses = told.map(|told| {
        let presses = told.iter().filter(|pressed| **pressed).count();
        assert_eq!(told, [true, false].repeat(presses), "a press, and its end");
        presses
    });
    presses.iter().sum()
}

/// Whether the policy is awaited as two fingers take turns, and whether the screen tells of the one
/// that comes before it does of the one that goes.
const TURNS: [(bool, bool); 4] = [(true, false), (false, false), (true, true), (false, true)];

/// Finger 1 comes down at `x` as finger 0 goes up, both told at once: that it comes first if it
/// `comes_first`.
fn takes_a_turn(f: &mut Fixture, hand: &mut Hand, x: f64, comes_first: bool) {
    let mut turn = [(0, FingerAction::Up), (1, FingerAction::Down(at(x, 10.0)))];
    if comes_first {
        turn.reverse();
    }
    hand.does(f, &turn);
}

/// A screen may tell of the end of a tap and of the next finger at once.
#[test]
fn a_finger_told_with_the_end_of_a_tap_is_for_what_it_came_down_on() {
    for (waits, comes_first) in TURNS {
        let what = format!("waits: {waits}, told first: {comes_first}");
        let mut f = Fixture::new().expect("a fixture");
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let ((mut below, id), mut above) = one_over_another(&mut f);
        let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, BARE, 10.0);
        takes_a_turn(&mut f, &mut hand, COVERED, comes_first);
        hand.up(&mut f, 1);
        if let Some(awaited) = awaited {
            answered(&mut f, awaited);
        }
        assert_eq!(f.state().windows.focus(), Some(id), "{what}");
        assert_eq!(presses(&mut f, &mut below), 1, "{what}");
        assert_eq!(presses(&mut f, &mut above), 0, "{what}");
        assert_at_rest(&f);
    }
}

/// The tap that ends gives a window the focus that is on the other output for the most part, and
/// the screen lies there by then: the next finger is not where it came down.
#[test]
fn a_finger_told_with_the_end_of_a_tap_is_for_the_output_it_came_down_on() {
    for (waits, comes_first) in TURNS {
        let what = format!("waits: {waits}, told first: {comes_first}");
        let mut f = Fixture::two_outputs().expect("two outputs");
        f.use_config(config("[input.touch]\noutput = 'focused'"));
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let (mut across, id) = with_window(&mut f, false);
        place_window(&mut f, id, 1260.0, 0.0);
        let (mut left, _) = with_window(&mut f, false);
        told(&mut f, &mut across);
        let awaited = waits.then(|| f.state_mut().policy.pretend_awaiting());
        let mut hand = Hand::new(PANEL);
        hand.down(&mut f, 0, 1270.0, 10.0);
        takes_a_turn(&mut f, &mut hand, 10.0, comes_first);
        hand.up(&mut f, 1);
        if let Some(awaited) = awaited {
            answered(&mut f, awaited);
        }
        assert_eq!(f.state().windows.focus(), Some(id), "{what}");
        assert_eq!(presses(&mut f, &mut across), 1, "{what}");
        assert_eq!(presses(&mut f, &mut left), 0, "{what}");
        assert_at_rest(&f);
    }
}

/// The next finger is told before the end of a tap that raised a window as it came down.
#[test]
fn a_finger_that_takes_over_as_the_policy_is_awaited_is_of_no_hand() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut below, id) = with_window(&mut f, true);
    place_window(&mut f, id, 30.0, 0.0);
    let (mut above, _) = with_window(&mut f, true);
    told(&mut f, &mut below);
    let awaited = f.state_mut().policy.pretend_awaiting();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, BARE, 10.0);
    takes_a_turn(&mut f, &mut hand, COVERED, true);
    hand.up(&mut f, 1);
    answered(&mut f, awaited);
    assert_eq!(f.state().windows.focus(), Some(id));
    assert_eq!(presses(&mut f, &mut below), 1);
    assert_eq!(presses(&mut f, &mut above), 0);
    assert_at_rest(&f);
}

/// No more input can wait, and all of it goes on at once: the press that came last as well.
#[test]
fn a_press_too_many_is_for_what_it_came_down_on() {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let ((mut below, _), mut above) = one_over_another(&mut f);
    let awaited = f.state_mut().policy.pretend_awaiting();
    let mut hand = Hand::new(PANEL);
    let taps = HOLD_CAPACITY / 2;
    for _ in 0..taps {
        hand.down(&mut f, 0, BARE, 10.0);
        hand.up(&mut f, 0);
    }
    hand.down(&mut f, 0, COVERED, 10.0);
    hand.up(&mut f, 0);
    answered(&mut f, awaited);
    assert_eq!(presses(&mut f, &mut below), taps);
    assert_eq!(presses(&mut f, &mut above), 0);
    assert_at_rest(&f);
}

#[test]
fn a_pens_press_too_many_is_for_what_it_came_down_on() {
    let (mut f, _, _) = pen_and_fingers(|first, _| format!("[input.tablet]\noutput = '{first}'"));
    let mut client = f.connect().expect("a client");
    for x in [30.0, 0.0] {
        f.map_toplevel(&mut client).expect("a window");
        let id = f.state().windows.focus().expect("the new window");
        place_window(&mut f, id, x, 0.0);
    }
    told(&mut f, &mut client);
    pen(&mut f, ToolAction::ProximityIn, at(BARE, 10.0));
    let awaited = f.state_mut().policy.pretend_awaiting();
    let taps = HOLD_CAPACITY / 2;
    for _ in 0..taps {
        pen(&mut f, ToolAction::Tip(true), at(BARE, 10.0));
        pen(&mut f, ToolAction::Tip(false), at(BARE, 10.0));
    }
    pen(&mut f, ToolAction::Tip(true), at(COVERED, 10.0));
    pen(&mut f, ToolAction::Tip(false), at(COVERED, 10.0));
    answered(&mut f, awaited);
    assert_eq!(presses(&mut f, &mut client), taps);
    assert_at_rest(&f);
}

/// A finger on one screen gives its window the focus, by which the other screen lies elsewhere:
/// the finger that came down there is of no hand of the first one's.
#[test]
fn a_finger_on_another_screen_is_of_another_hand() {
    let other = DeviceId(PANEL.0 + 1);
    let mut f = Fixture::two_outputs().expect("two outputs");
    let left_one = f.state().outputs.first().expect("an output").output.name();
    f.use_config(config(&format!(
        "[input.touch]\noutput = 'focused'\n[[input.device]]\nname = 'a panel'\n\
         touch = {{ output = '{left_one}' }}"
    )));
    plug(&mut f, touch_screen(PANEL, "a panel"));
    plug(&mut f, touch_screen(other, "another"));
    let (mut left, _) = with_window(&mut f, true);
    let (mut right, id) = with_window(&mut f, true);
    place_window(&mut f, id, 1280.0, 0.0);
    focus(&mut f, id);
    told(&mut f, &mut left);
    told(&mut f, &mut right);
    let awaited = f.state_mut().policy.pretend_awaiting();
    let mut hands = [PANEL, other].map(Hand::new);
    for hand in &mut hands {
        hand.down(&mut f, 0, 10.0, 10.0);
    }
    for hand in &mut hands {
        hand.up(&mut f, 0);
    }
    answered(&mut f, awaited);
    assert_eq!(presses(&mut f, &mut left), 1);
    assert_eq!(presses(&mut f, &mut right), 0);
    assert_at_rest(&f);
}

/// The first of two fingers gives a window the focus that is on the other output for the most
/// part: the screen lies there by then, and the second finger is not where it came down.
#[test]
fn a_hand_whose_screen_lies_elsewhere_by_then_is_nobodys() {
    let mut f = Fixture::two_outputs().expect("two outputs");
    f.use_config(config("[input.touch]\noutput = 'focused'"));
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut across, id) = with_window(&mut f, true);
    place_window(&mut f, id, 1260.0, 0.0);
    let (mut left, _) = with_window(&mut f, true);
    told(&mut f, &mut across);
    let awaited = f.state_mut().policy.pretend_awaiting();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 1270.0, 10.0);
    hand.down(&mut f, 1, 10.0, 10.0);
    hand.up(&mut f, 1);
    hand.up(&mut f, 0);
    answered(&mut f, awaited);
    assert_eq!(f.state().windows.focus(), Some(id));
    assert_eq!(presses(&mut f, &mut across), 1);
    assert_eq!(presses(&mut f, &mut left), 0);
    assert_at_rest(&f);
}

/// The pen of a pen display that is on the output with the focus: its tip, and its button.
#[test]
fn a_pen_that_waits_presses_what_it_came_down_on() {
    for press in [ToolAction::Tip, |down| ToolAction::Button(0x14b, down)] {
        for moves_on in [true, false] {
            let text = |_: &str, _: &str| "[input.tablet]\noutput = 'focused'".to_owned();
            let (mut f, _, _) = pen_and_fingers(text);
            let mut client = f.connect().expect("a client");
            let [here, there] = [0.0, 1280.0].map(|x| {
                f.map_toplevel(&mut client).expect("a window");
                let id = f.state().windows.focus().expect("the new window");
                place_window(&mut f, id, x, 0.0);
                id
            });
            focus(&mut f, here);
            told(&mut f, &mut client);
            let place = at(10.0, 10.0);
            pen(&mut f, ToolAction::ProximityIn, place);
            let awaited = f.state_mut().policy.pretend_awaiting();
            pen(&mut f, press(true), place);
            if moves_on {
                pen(&mut f, ToolAction::Axis, at(20.0, 10.0));
            }
            focus(&mut f, there);
            answered(&mut f, awaited);
            pen(&mut f, press(false), place);
            let (_, pointer) = told(&mut f, &mut client);
            let pressed = |event: &SeatEvent| matches!(event, SeatEvent::Button { .. });
            assert!(!pointer.iter().any(pressed), "{pointer:?}");
            assert_at_rest(&f);
            // It presses what it is on now.
            pen(&mut f, press(true), place);
            pen(&mut f, press(false), place);
            let (_, pointer) = told(&mut f, &mut client);
            assert_eq!(pointer.iter().filter(|e| pressed(e)).count(), 2);
        }
    }
}

/// Window `id` goes to the corner of the virtual output `made`, which it returns.
fn put_on(f: &mut Fixture, id: WindowId, made: OutputId) -> Point<f64, GlobalLogical> {
    let state = f.state_mut();
    let output = state.outputs.get(made).expect("an output").output.name();
    state.send_window(id, None, Some(&output)).expect("sent");
    let frame = state.output_frame(made).expect("an output");
    let corner = frame.logical_rect().to_f64().origin();
    place_window(f, id, corner.x(), corner.y());
    corner
}

/// What a pen display on a virtual output came down on is what is on that output.
#[test]
fn a_pen_that_waits_on_a_virtual_output_presses_what_it_came_down_on() {
    let on_it = |_: &str, _: &str| "[input.tablet]\noutput = 'VIRTUAL-1'".to_owned();
    let (mut f, _, _) = pen_and_fingers(on_it);
    let wanted = mode(1280, 720, 60).expect("a mode");
    f.state_mut().want_virtual_output(wanted).expect("room");
    let made = f.follow_virtual_outputs()[0];
    let mut client = f.connect().expect("a client");
    let mut corner = Point::new(0.0, 0.0);
    let [_below, above] = [0, 1].map(|_| {
        f.map_toplevel(&mut client).expect("a window");
        let id = f.state().windows.focus().expect("the new window");
        corner = put_on(&mut f, id, made);
        id
    });
    focus(&mut f, above);
    told(&mut f, &mut client);
    let place = [10.0 / 1280.0, 10.0 / 720.0];
    pen(&mut f, ToolAction::ProximityIn, place);
    let awaited = f.state_mut().policy.pretend_awaiting();
    pen(&mut f, ToolAction::Tip(true), place);
    place_window(&mut f, above, corner.x() + 700.0, corner.y() + 400.0);
    answered(&mut f, awaited);
    pen(&mut f, ToolAction::Tip(false), place);
    let pressed = |event: &&SeatEvent| matches!(event, SeatEvent::Button { .. });
    let (_, pointer) = told(&mut f, &mut client);
    assert_eq!(pointer.iter().filter(pressed).count(), 0, "{pointer:?}");
    // It presses what is there now.
    pen(&mut f, ToolAction::Tip(true), place);
    pen(&mut f, ToolAction::Tip(false), place);
    let (_, pointer) = told(&mut f, &mut client);
    assert_eq!(pointer.iter().filter(pressed).count(), 2, "{pointer:?}");
}

/// What came down on a virtual output is for that one. The next one lies in its place, with the same
/// window there: it has none of it, whether the answer came or too much waits, and all that comes
/// down on itself.
#[test]
fn a_press_that_waits_is_for_no_later_virtual_output() {
    let devices = ["tablet", "touch"].map(|table| [(table, "VIRTUAL-1"), (table, "focused")]);
    for (table, output) in devices.into_iter().flatten() {
        for later in [0, HOLD_CAPACITY / 2] {
            let case = format!("{table} on {output}, {later} taps later");
            let (mut f, _, _) =
                pen_and_fingers(|_, _| format!("[input.{table}]\noutput = '{output}'"));
            let place = [10.0 / 1280.0, 10.0 / 720.0];
            let mut hand = Hand::new(PANEL);
            let mut tap = |f: &mut Fixture| {
                if table == "tablet" {
                    pen(f, ToolAction::Tip(true), place);
                    pen(f, ToolAction::Tip(false), place);
                } else {
                    hand.does(f, &[(0, FingerAction::Down(place))]);
                    hand.up(f, 0);
                }
            };
            let mut client = f.connect().expect("a client");
            f.map_toplevel(&mut client).expect("a window");
            let window = f.state().windows.focus().expect("the new window");
            let come = |f: &mut Fixture| {
                let wanted = mode(1280, 720, 60).expect("a mode");
                let of = f.state_mut().want_virtual_output(wanted).expect("room");
                let made = *f.follow_virtual_outputs().last().expect("an output");
                let corner = put_on(f, window, made);
                focus(f, window);
                (of, corner)
            };
            let (first, corner) = come(&mut f);
            if table == "tablet" {
                pen(&mut f, ToolAction::ProximityIn, place);
            }
            tap(&mut f);
            assert_eq!(presses(&mut f, &mut client), 1, "{case}");

            let awaited = f.state_mut().policy.pretend_awaiting();
            tap(&mut f);
            f.state_mut().drop_virtual_output(first);
            f.follow_virtual_outputs();
            assert_eq!(come(&mut f).1, corner, "it lies where the first did");
            for _ in 0..later {
                tap(&mut f);
            }
            answered(&mut f, awaited);

            let own = if output == "focused" { later } else { 0 };
            assert_eq!(presses(&mut f, &mut client), own, "{case}");
            assert_at_rest(&f);
        }
    }
}

/// The screen tells of the end of a tap and of the next finger at once, and both wait as the virtual
/// output they are on goes: neither is of the next one, which lies in its place with the same window.
#[test]
fn a_finger_told_with_the_end_of_a_tap_is_for_no_later_virtual_output() {
    for output in ["VIRTUAL-1", "focused"] {
        for comes_first in [false, true] {
            let case = format!("{output}, told first: {comes_first}");
            let mut f = Fixture::new().expect("a fixture");
            f.use_config(config(&format!("[input.touch]\noutput = '{output}'")));
            plug(&mut f, touch_screen(PANEL, "a panel"));
            let (mut client, window) = with_window(&mut f, false);
            let come = |f: &mut Fixture| {
                let wanted = mode(1280, 720, 60).expect("a mode");
                let of = f.state_mut().want_virtual_output(wanted).expect("room");
                let made = *f.follow_virtual_outputs().last().expect("an output");
                put_on(f, window, made);
                focus(f, window);
                of
            };
            let first = come(&mut f);
            told(&mut f, &mut client);
            let place = |x: f64| FingerAction::Down([x / 1280.0, 10.0 / 720.0]);
            let mut hand = Hand::new(PANEL);
            hand.does(&mut f, &[(0, place(10.0))]);
            assert!(f.state().is_touched(PANEL), "{case}");

            let awaited = f.state_mut().policy.pretend_awaiting();
            let mut turn = [(0, FingerAction::Up), (1, place(20.0))];
            if comes_first {
                turn.reverse();
            }
            hand.does(&mut f, &turn);
            f.state_mut().drop_virtual_output(first);
            f.follow_virtual_outputs();
            come(&mut f);
            answered(&mut f, awaited);
            hand.up(&mut f, 1);

            assert_eq!(presses(&mut f, &mut client), 0, "{case}");
            assert_at_rest(&f);
        }
    }
}

/// A stroke that waits goes on whole: a button is pressed within it where the window its tip raised
/// covers another by then, and a second stroke is one too.
#[test]
fn a_pen_that_waits_presses_a_button_within_its_stroke() {
    let (mut f, _, _) = pen_and_fingers(|first, _| format!("[input.tablet]\noutput = '{first}'"));
    let mut client = f.connect().expect("a client");
    let [_raised, above] = [30.0, 0.0].map(|x| {
        f.map_toplevel(&mut client).expect("a window");
        let id = f.state().windows.focus().expect("the new window");
        place_window(&mut f, id, x, 0.0);
        id
    });
    focus(&mut f, above);
    told(&mut f, &mut client);
    let [on_raised, on_above] = [80.0, 40.0].map(|x| at(x, 10.0));
    pen(&mut f, ToolAction::ProximityIn, on_raised);
    let awaited = f.state_mut().policy.pretend_awaiting();
    for _ in 0..2 {
        pen(&mut f, ToolAction::Tip(true), on_raised);
        pen(&mut f, ToolAction::Button(0x14b, true), on_above);
        pen(&mut f, ToolAction::Button(0x14b, false), on_above);
        pen(&mut f, ToolAction::Tip(false), on_raised);
    }
    answered(&mut f, awaited);
    let (_, pointer) = told(&mut f, &mut client);
    let pressed = |event: &&SeatEvent| matches!(event, SeatEvent::Button { .. });
    assert_eq!(pointer.iter().filter(pressed).count(), 8, "{pointer:?}");
    assert_at_rest(&f);
}
