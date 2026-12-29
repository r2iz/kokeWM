// SPDX-License-Identifier: GPL-3.0-or-later
//! The fingers as a mouse, on what takes no fingers itself.

use std::time::Duration;

use koke_time::MonoTime;
use smithay::input::pointer::CursorImageStatus;

use super::*;
use crate::app::agent::Scope;
use crate::app::input::repeat;
use crate::testkit::client::{ClientPopup, PopupParent, PopupSpec, ShmContents};
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT};
use crate::wm::Desk;

fn button(button: u32, pressed: bool) -> SeatEvent {
    SeatEvent::Button { button, pressed }
}

fn enter(window: ClientToplevel, x: f64, y: f64) -> SeatEvent {
    let surface = Some(window);
    SeatEvent::PointerEnter { surface, x, y }
}

fn leave(window: ClientToplevel) -> SeatEvent {
    let surface = Some(window);
    SeatEvent::PointerLeave { surface }
}

/// A fixture with a touch screen, and a client that takes no fingers with one window of 400x300
/// at the origin; what it was told so far is taken.
fn unaware() -> (Fixture, TestClient, ClientToplevel) {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let mut client = f.connect().expect("a client");
    f.roundtrip(&mut client).expect("a roundtrip");
    let contents = ShmContents::White {
        width: 400,
        height: 300,
    };
    let window = f
        .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
        .expect("a window");
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 0.0, 0.0);
    told(&mut f, &mut client);
    (f, client, window)
}

fn mouse_told(f: &mut Fixture, client: &mut TestClient) -> Vec<SeatEvent> {
    let (touch, pointer) = told(f, client);
    assert_eq!(touch, [], "it takes none");
    pointer
}

/// Lets the time go on until the finger that came down at `began_us` stayed long enough.
fn stay(f: &mut Fixture, began_us: u64) {
    let due = MonoTime::from_since_origin(Duration::from_micros(began_us + 500_000));
    assert_eq!(f.state().input_deadline(), Some(due), "the loop wakes then");
    let early = MonoTime::from_since_origin(Duration::from_micros(began_us + 499_999));
    repeat(f.state_mut(), early);
    assert_eq!(f.state().input_deadline(), Some(due));
    repeat(f.state_mut(), due);
    assert_eq!(f.state().input_deadline(), None);
}

#[test]
fn a_tap_clicks_and_leaves_the_pointer_nowhere() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    assert_eq!(
        mouse_told(&mut f, &mut client),
        [],
        "it may become a scroll"
    );
    hand.moves(&mut f, 0, 13.0, 22.0);
    hand.up(&mut f, 0);
    let clicked = [
        enter(window, 10.0, 20.0),
        button(BTN_LEFT, true),
        button(BTN_LEFT, false),
        leave(window),
    ];
    assert_eq!(mouse_told(&mut f, &mut client), clicked);
    assert_at_rest(&f);
    assert_eq!(f.state().input_deadline(), None);
    // The scene looks at what is under the pointer again and again.
    f.state_mut().refresh_pointer();
    f.state_mut().repoint();
    assert_eq!(mouse_told(&mut f, &mut client), []);

    hand.down(&mut f, 0, 10.0, 20.0);
    hand.up(&mut f, 0);
    assert_eq!(mouse_told(&mut f, &mut client), clicked);
}

#[test]
fn a_finger_that_stays_clicks_right() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    stay(&mut f, hand.time_us);
    let clicked = [
        enter(window, 10.0, 20.0),
        button(BTN_RIGHT, true),
        button(BTN_RIGHT, false),
        leave(window),
    ];
    assert_eq!(mouse_told(&mut f, &mut client), clicked);
    hand.moves(&mut f, 0, 60.0, 20.0);
    hand.up(&mut f, 0);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    assert_at_rest(&f);
}

#[test]
fn a_finger_that_moves_drags_from_where_it_came_down() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    hand.moves(&mut f, 0, 50.0, 20.0);
    hand.moves(&mut f, 0, 60.0, 20.0);
    assert_eq!(f.state().input_deadline(), None);
    let motion = |x, y| SeatEvent::Motion { x, y };
    let drags = [
        enter(window, 10.0, 20.0),
        button(BTN_LEFT, true),
        motion(50.0, 20.0),
        motion(60.0, 20.0),
    ];
    assert_eq!(mouse_told(&mut f, &mut client), drags);
    // Off the window it is the window's still.
    hand.moves(&mut f, 0, 700.0, 20.0);
    hand.up(&mut f, 0);
    let ends = [motion(700.0, 20.0), button(BTN_LEFT, false), leave(window)];
    assert_eq!(mouse_told(&mut f, &mut client), ends);
    assert_at_rest(&f);
}

/// How far a client was told to scroll, and whether that ended.
fn scrolled(said: &[SeatEvent]) -> ([f64; 2], bool) {
    let mut by = [0.0; 2];
    let mut ended = false;
    for event in said {
        match event {
            SeatEvent::Axis { horizontal, value } => by[usize::from(!horizontal)] += value,
            SeatEvent::AxisStop(_) => ended = true,
            SeatEvent::Button { .. } => panic!("a scroll clicks nothing: {said:?}"),
            _ => {}
        }
    }
    (by, ended)
}

#[test]
fn two_fingers_scroll_what_is_under_the_first() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 100.0, 200.0);
    hand.down(&mut f, 1, 160.0, 200.0);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    let up = [
        (0, FingerAction::Motion(at(100.0, 170.0))),
        (1, FingerAction::Motion(at(160.0, 170.0))),
    ];
    hand.does(&mut f, &up);
    let said = mouse_told(&mut f, &mut client);
    assert_eq!(said[0], enter(window, 100.0, 200.0));
    // What is shown goes up with the fingers: the view goes down.
    assert_eq!(scrolled(&said), ([0.0, 30.0], false));
    hand.up(&mut f, 1);
    let said = mouse_told(&mut f, &mut client);
    assert_eq!(scrolled(&said), ([0.0, 0.0], true));
    hand.moves(&mut f, 0, 100.0, 100.0);
    hand.up(&mut f, 0);
    assert_eq!(scrolled(&mouse_told(&mut f, &mut client)).0, [0.0, 0.0]);
    assert_at_rest(&f);
}

/// What takes the fingers back undoes what they did, and clicks nothing.
#[test]
fn a_finger_taken_back_clicks_nothing() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    hand.does(&mut f, &[(0, FingerAction::Cancel)]);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    assert_eq!(f.state().input_deadline(), None);
    assert_at_rest(&f);

    hand.down(&mut f, 0, 10.0, 20.0);
    hand.moves(&mut f, 0, 50.0, 20.0);
    mouse_told(&mut f, &mut client);
    hand.does(&mut f, &[(0, FingerAction::Cancel)]);
    let said = mouse_told(&mut f, &mut client);
    assert_eq!(said.last(), Some(&leave(window)), "{said:?}");
    assert!(!said.contains(&button(BTN_LEFT, false)), "{said:?}");
    assert_at_rest(&f);
}

/// The policy's answer is awaited: how long the finger stayed shows once its going up, which
/// may wait too, is known.
#[test]
fn a_tap_that_waits_for_the_policy_is_no_long_one() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    let awaited = f.state_mut().policy.pretend_awaiting();
    hand.up(&mut f, 0);
    assert_eq!(f.state().input_deadline(), None);
    let late = MonoTime::from_since_origin(Duration::from_secs(60));
    repeat(f.state_mut(), late);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    f.state_mut().policy.pretend_answered(awaited);
    crate::app::input::release_held(f.state_mut());
    let clicked = [
        enter(window, 10.0, 20.0),
        button(BTN_LEFT, true),
        button(BTN_LEFT, false),
        leave(window),
    ];
    assert_eq!(mouse_told(&mut f, &mut client), clicked);
}

/// Opens a menu of `parent` at (10, 10) on it, 100x50, with a grab on the client's latest
/// press.
fn open_menu(f: &mut Fixture, client: &mut TestClient, parent: PopupParent) -> ClientPopup {
    let spec = PopupSpec::at((10, 10), (100, 50));
    let popup = client.create_popup(parent, spec).expect("a popup");
    client.grab_popup(popup).expect("a grab");
    client.commit_popup(popup).expect("committed");
    f.roundtrip(client).expect("a roundtrip");
    let contents = ShmContents::SizedPattern {
        width: 100,
        height: 50,
    };
    client.ack_popup_and_attach(popup, contents).expect("drawn");
    f.roundtrip(client).expect("a roundtrip");
    popup
}

#[test]
fn a_menu_opened_by_a_long_touch_works_by_taps_and_closes_by_one_elsewhere() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 12.0, 12.0);
    stay(&mut f, hand.time_us);
    f.roundtrip(&mut client).expect("a roundtrip");
    let menu = open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    hand.up(&mut f, 0);
    assert!(f.state().popup_grab_focus().is_some());
    mouse_told(&mut f, &mut client);
    hand.down(&mut f, 0, 50.0, 30.0);
    hand.up(&mut f, 0);
    let said = mouse_told(&mut f, &mut client);
    assert!(said.contains(&button(BTN_LEFT, true)), "{said:?}");
    assert_eq!(client.popups_done(), []);
    hand.down(&mut f, 0, 800.0, 600.0);
    hand.up(&mut f, 0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.popups_done(), [menu]);
    assert_at_rest(&f);
}

/// A key that is to take the pointer elsewhere cannot while a menu has it: the pointer is shown
/// where the finger left it, over what is there.
#[test]
fn a_pointer_that_a_key_cannot_take_is_over_what_the_finger_left_it_on() {
    let (mut f, mut client, window) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 12.0, 12.0);
    stay(&mut f, hand.time_us);
    f.roundtrip(&mut client).expect("a roundtrip");
    open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    hand.up(&mut f, 0);
    let from = f.state().pointer_location();
    assert!(f.state().input.touches.pointer_rests());
    assert!(f.state().seat.pointer.current_focus().is_none());
    let there = Point::new(800.0, 600.0);
    f.state_mut().take_cursor((there, Desk::Monitors));
    assert_eq!(f.state().pointer_location(), from, "the menu has it");
    assert!(!f.state().input.touches.pointer_rests(), "it is shown");
    assert!(f.state().seat.pointer.current_focus().is_some());
}

/// The motions of a mouse go on while the policy is awaited; a finger's may be a press.
#[test]
fn a_finger_that_starts_to_drag_waits_for_the_policy() {
    let (mut f, mut client, _) = unaware();
    f.map_toplevel(&mut client).expect("another window");
    let other = *window_ids(&f).last().expect("two");
    place_window(&mut f, other, 600.0, 400.0);
    let peer = f.state_mut().agent_connect(200).expect("an agent");
    (f.state_mut().agent_propose(peer, Scope::Window(other))).expect("asked");
    let output = f.output_id();
    f.state_mut().agent_panels(output);
    assert!(f.state().agent_controls());
    told(&mut f, &mut client);
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 20.0);
    let awaited = f.state_mut().policy.pretend_awaiting();
    hand.moves(&mut f, 0, 100.0, 20.0);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    f.state_mut().policy.pretend_answered(awaited);
    crate::app::input::release_held(f.state_mut());
    let said = mouse_told(&mut f, &mut client);
    assert!(said.contains(&button(BTN_LEFT, true)), "{said:?}");
    hand.up(&mut f, 0);
    assert_at_rest(&f);
}

/// Two thumbs that type: one comes down as the other goes up.
#[test]
fn a_tap_that_begins_as_another_ends_is_one() {
    let (mut f, mut client, _) = unaware();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 1, 10.0, 20.0);
    let both = [
        (0, FingerAction::Down(at(60.0, 20.0))),
        (1, FingerAction::Up),
    ];
    hand.does(&mut f, &both);
    hand.up(&mut f, 0);
    let said = mouse_told(&mut f, &mut client);
    let presses = said.iter().filter(|s| **s == button(BTN_LEFT, true));
    assert_eq!(presses.count(), 2, "{said:?}");
    assert_at_rest(&f);
}

/// What a finger does in a mouse's stead is for what it came down on: if that closes, moves
/// away, or gets a window over it before the finger did anything, nobody has it.
#[test]
fn what_comes_under_a_finger_that_waits_gets_nothing_of_it() {
    type Goes = (
        &'static str,
        fn(&mut Fixture, &mut TestClient, ClientToplevel),
    );
    let goes: [Goes; 3] = [
        ("it closes", |f, client, window| {
            client.destroy_toplevel(window).expect("gone");
            f.roundtrip(client).expect("a roundtrip");
        }),
        ("it moves away", |f, _, _| {
            let id = f.state().windows.focus().expect("a window");
            place_window(f, id, 700.0, 400.0);
        }),
        ("a window opens over it", |f, client, _| {
            f.map_toplevel(client).expect("a window");
            let id = f.state().windows.focus().expect("a window");
            place_window(f, id, 0.0, 0.0);
        }),
    ];
    type Then = (&'static str, fn(&mut Fixture, &mut Hand));
    let thens: [Then; 4] = [
        ("a tap", |_, _| {}),
        ("a long one", |f, hand| {
            let due = Duration::from_micros(hand.time_us + 500_000);
            repeat(f.state_mut(), MonoTime::from_since_origin(due));
        }),
        ("a drag", |f, hand| hand.moves(f, 0, 60.0, 20.0)),
        ("a scroll", |f, hand| {
            hand.down(f, 1, 20.0, 20.0);
            hand.moves(f, 1, 20.0, 40.0);
        }),
    ];
    for takes in [false, true] {
        for ((went, go), (what, then)) in
            goes.iter().flat_map(|g| thens.iter().map(move |t| (g, t)))
        {
            let mut f = Fixture::new().expect("a fixture");
            plug(&mut f, touch_screen(PANEL, "a panel"));
            let mut below = f.connect().expect("a client");
            f.roundtrip(&mut below).expect("a roundtrip");
            if takes {
                below.take_touch().expect("the fingers");
            }
            f.map_toplevel(&mut below).expect("a window");
            let mut above = f.connect().expect("a client");
            let window = f.map_toplevel(&mut above).expect("a window");
            for id in window_ids(&f) {
                place_window(&mut f, id, 0.0, 0.0);
            }
            told(&mut f, &mut below);
            told(&mut f, &mut above);
            let mut hand = Hand::new(PANEL);
            hand.down(&mut f, 0, 10.0, 20.0);
            go(&mut f, &mut above, window);
            told(&mut f, &mut below);
            told(&mut f, &mut above);
            then(&mut f, &mut hand);
            hand.up(&mut f, 0);
            hand.up(&mut f, 1);
            let of_mouse = |f: &mut Fixture, client: &mut TestClient| {
                let (_, pointer) = told(f, client);
                pointer
                    .into_iter()
                    .any(|event| matches!(event, SeatEvent::Button { .. } | SeatEvent::Axis { .. }))
            };
            assert!(!of_mouse(&mut f, &mut below), "{went}, {what}, {takes}");
            assert!(!of_mouse(&mut f, &mut above), "{went}, {what}, {takes}");
            assert_at_rest(&f);
            assert_eq!(f.state().input_deadline(), None, "{went}, {what}");
        }
    }
}

/// The output that the finger is on goes, and another window is where it was.
#[test]
fn a_finger_whose_output_went_clicks_nothing() {
    let mut f = Fixture::two_outputs().expect("two outputs");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let mut client = f.connect().expect("a client");
    f.map_toplevel(&mut client).expect("a window");
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 1900.0, 380.0);
    told(&mut f, &mut client);
    let mut hand = Hand::new(PANEL);
    // The panel spans both: neither is known to be its own.
    hand.does(&mut f, &[(0, FingerAction::Down([0.75, 0.5]))]);
    let second = f.output_ids()[1];
    f.remove_output(second);
    hand.up(&mut f, 0);
    let (_, pointer) = told(&mut f, &mut client);
    let pressed = |event: &SeatEvent| matches!(event, SeatEvent::Button { .. });
    assert!(!pointer.iter().any(pressed), "{pointer:?}");
    assert_at_rest(&f);
}

/// It went far enough to drag while the policy was awaited, and came back.
#[test]
fn a_finger_that_goes_and_comes_back_as_it_waits_for_the_policy_drags() {
    // Whether the finger comes down before the wait, or in it.
    for lands_first in [true, false] {
        let (mut f, mut client, window) = unaware();
        let mut hand = Hand::new(PANEL);
        if lands_first {
            hand.down(&mut f, 0, 100.0, 20.0);
        }
        let awaited = f.state_mut().policy.pretend_awaiting();
        if !lands_first {
            hand.down(&mut f, 0, 100.0, 20.0);
        }
        hand.moves(&mut f, 0, 125.0, 20.0);
        hand.moves(&mut f, 0, 100.0, 20.0);
        hand.up(&mut f, 0);
        told(&mut f, &mut client);
        f.state_mut().policy.pretend_answered(awaited);
        crate::app::input::release_held(f.state_mut());
        let motion = |x, y| SeatEvent::Motion { x, y };
        let dragged = [
            enter(window, 100.0, 20.0),
            button(BTN_LEFT, true),
            motion(125.0, 20.0),
            motion(100.0, 20.0),
            button(BTN_LEFT, false),
            leave(window),
        ];
        assert_eq!(mouse_told(&mut f, &mut client), dragged, "{lands_first}");
        assert_at_rest(&f);
    }
}

/// Two scroll on one screen only: one on another leaves the tap a tap.
#[test]
fn a_finger_on_another_screen_scrolls_nothing() {
    let (mut f, mut client, window) = unaware();
    let other = DeviceId(6);
    plug(&mut f, touch_screen(other, "another"));
    let (mut hand, mut second) = (Hand::new(PANEL), Hand::new(other));
    hand.down(&mut f, 0, 10.0, 20.0);
    second.down(&mut f, 0, 800.0, 400.0);
    second.moves(&mut f, 0, 800.0, 440.0);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    hand.up(&mut f, 0);
    second.up(&mut f, 0);
    let clicked = [
        enter(window, 10.0, 20.0),
        button(BTN_LEFT, true),
        button(BTN_LEFT, false),
        leave(window),
    ];
    assert_eq!(mouse_told(&mut f, &mut client), clicked);
    assert_at_rest(&f);
}

/// The mouse is on another output's window: that has the pointer no more from the first finger
/// on, even if the fingers do nothing.
#[test]
fn two_fingers_that_do_nothing_leave_no_cursor_and_no_hover_behind() {
    let mut f = Fixture::two_outputs().expect("two outputs");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let mut client = f.connect().expect("a client");
    let hovered = f.map_toplevel(&mut client).expect("a window");
    f.map_toplevel(&mut client).expect("a window");
    let ids = window_ids(&f);
    place_window(&mut f, ids[0], 0.0, 0.0);
    place_window(&mut f, ids[1], 1900.0, 380.0);
    f.pointer_at(10.0, 10.0);
    told(&mut f, &mut client);
    let mut hand = Hand::new(PANEL);
    hand.does(&mut f, &[(0, FingerAction::Down([0.75, 0.5]))]);
    let second = f.output_ids()[1];
    let is_the_fingers = |f: &Fixture| {
        assert_eq!(f.state().cursor_shown(), CursorImageStatus::Hidden);
        assert_eq!(f.state().pointer_output(), Some(second));
        assert!(f.state().seat.pointer.current_focus().is_none());
    };
    is_the_fingers(&f);
    assert_eq!(mouse_told(&mut f, &mut client), [leave(hovered)]);
    hand.does(&mut f, &[(1, FingerAction::Down([0.76, 0.5]))]);
    hand.up(&mut f, 1);
    hand.up(&mut f, 0);
    is_the_fingers(&f);
    assert_eq!(mouse_told(&mut f, &mut client), []);
    assert_at_rest(&f);
    f.pointer_at(20.0, 20.0);
    assert_ne!(f.state().cursor_shown(), CursorImageStatus::Hidden);
    let told = mouse_told(&mut f, &mut client);
    assert_eq!(told.last(), Some(&enter(hovered, 20.0, 20.0)));
}
