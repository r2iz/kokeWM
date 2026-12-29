// SPDX-License-Identifier: GPL-3.0-or-later
//! What a client that takes the fingers is told of them.

use super::TouchSaid::{Cancel, Down, Frame, Motion, Up};
use super::*;

#[test]
fn the_seat_has_fingers_while_a_touch_screen_is_there() {
    let mut f = Fixture::new().expect("a fixture");
    let (mut client, window) = aware(&mut f);
    assert!(!offers_touch(&mut f, &mut client));
    let mut mouse = DeviceInfo::new(DeviceId(1), "a mouse");
    mouse.pointer = true;
    plug(&mut f, mouse);
    assert!(!offers_touch(&mut f, &mut client));

    plug(&mut f, touch_screen(PANEL, "a panel"));
    plug(&mut f, touch_screen(DeviceId(6), "another"));
    assert!(offers_touch(&mut f, &mut client) && client.has_touch());
    unplug(&mut f, PANEL);
    assert!(offers_touch(&mut f, &mut client), "one is left");
    unplug(&mut f, DeviceId(6));
    assert!(!offers_touch(&mut f, &mut client) && !client.has_touch());

    // As after another session had the screen.
    plug(&mut f, touch_screen(PANEL, "a panel"));
    assert!(offers_touch(&mut f, &mut client));
    f.roundtrip(&mut client).expect("a roundtrip");
    Hand::new(PANEL).down(&mut f, 0, 10.0, 20.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(said, [Down(0, on(window), 10.0, 20.0), Frame]);
}

#[test]
fn a_finger_reaches_the_client_and_the_pointer_nobody() {
    let (mut f, mut client, window) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 3, 10.0, 20.0);
    hand.moves(&mut f, 3, 12.0, 20.0);
    hand.up(&mut f, 3);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(
        said,
        [
            Down(0, on(window), 10.0, 20.0),
            Frame,
            Motion(0, 12.0, 20.0),
            Frame,
            Up(0),
            Frame,
        ]
    );
    assert_eq!(pointer, [], "not even an enter");
    assert_at_rest(&f);
}

/// Two applications, each touched at once: each finger is its own surface's, and what the
/// screen told at once is one frame to each.
#[test]
fn each_finger_is_the_surfaces_it_came_down_on() {
    let (mut f, mut left, one) = with_panel();
    let (mut right, two) = aware(&mut f);
    let ids = window_ids(&f);
    place_window(&mut f, ids[1], 600.0, 400.0);
    let mut hand = Hand::new(PANEL);
    hand.does(
        &mut f,
        &[
            (0, FingerAction::Down(at(10.0, 10.0))),
            (1, FingerAction::Down(at(610.0, 420.0))),
            (2, FingerAction::Down(at(20.0, 20.0))),
        ],
    );
    let told_left = fingers(&mut f, &mut left);
    assert_eq!(
        told_left,
        [
            Down(0, on(one), 10.0, 10.0),
            Down(2, on(one), 20.0, 20.0),
            Frame
        ]
    );
    let told_right = fingers(&mut f, &mut right);
    assert_eq!(told_right, [Down(1, on(two), 10.0, 20.0), Frame]);

    // Over the other's window it is still the first's.
    hand.does(
        &mut f,
        &[
            (0, FingerAction::Motion(at(610.0, 420.0))),
            (1, FingerAction::Up),
        ],
    );
    let told_left = fingers(&mut f, &mut left);
    assert_eq!(told_left, [Motion(0, 610.0, 420.0), Frame]);
    assert_eq!(fingers(&mut f, &mut right), [Up(1), Frame]);
    hand.up(&mut f, 0);
    hand.up(&mut f, 2);
    assert_eq!(fingers(&mut f, &mut left), [Up(0), Frame, Up(2), Frame]);
    assert_eq!(fingers(&mut f, &mut right), []);
    assert_at_rest(&f);
}

/// The fingers go up in another order than they came down, and two screens count theirs
/// alike.
#[test]
fn no_two_fingers_have_one_number() {
    let (mut f, mut client, window) = with_panel();
    let other = DeviceId(6);
    plug(&mut f, touch_screen(other, "another"));
    let (mut hand, mut second) = (Hand::new(PANEL), Hand::new(other));
    hand.down(&mut f, 0, 1.0, 1.0);
    second.down(&mut f, 0, 2.0, 2.0);
    hand.down(&mut f, 1, 3.0, 3.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(
        said,
        [
            Down(0, on(window), 1.0, 1.0),
            Frame,
            Down(1, on(window), 2.0, 2.0),
            Frame,
            Down(2, on(window), 3.0, 3.0),
            Frame,
        ]
    );
    hand.up(&mut f, 0);
    second.moves(&mut f, 0, 4.0, 4.0);
    hand.down(&mut f, 0, 5.0, 5.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(
        said,
        [
            Up(0),
            Frame,
            Motion(1, 4.0, 4.0),
            Frame,
            Down(0, on(window), 5.0, 5.0),
            Frame,
        ],
        "a number that is free again is used again"
    );
    second.up(&mut f, 0);
    hand.up(&mut f, 1);
    hand.up(&mut f, 0);
    assert_at_rest(&f);
}

#[test]
fn a_finger_that_was_never_seen_down_is_none() {
    let (mut f, mut client, _) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.moves(&mut f, 0, 10.0, 10.0);
    hand.up(&mut f, 0);
    hand.does(&mut f, &[(1, FingerAction::Cancel)]);
    Hand::new(DeviceId(99)).down(&mut f, 0, 10.0, 10.0);
    hand.does(&mut f, &[(0, FingerAction::Down([f64::NAN, 0.5]))]);
    hand.up(&mut f, 0);
    assert_eq!(told(&mut f, &mut client), (vec![], vec![]));
    assert_at_rest(&f);
}

/// A client may take the fingers while one is down, and another one's cancelled finger must
/// not disturb that (Smithay forgets the serials of all of them in a cancel).
#[test]
fn a_client_that_asks_during_a_touch_is_told_of_it() {
    let (mut f, mut client, window) = with_panel();
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    fingers(&mut f, &mut client);
    client.get_touch_regardless().expect("another wl_touch");
    let said = fingers(&mut f, &mut client);
    assert_eq!(said, [Down(0, on(window), 10.0, 10.0), Frame]);

    let (mut other, _) = aware(&mut f);
    let ids = window_ids(&f);
    place_window(&mut f, ids[1], 600.0, 400.0);
    hand.down(&mut f, 1, 610.0, 410.0);
    hand.does(&mut f, &[(1, FingerAction::Cancel)]);
    assert!(fingers(&mut f, &mut other).contains(&Cancel));
    client.get_touch_regardless().expect("another wl_touch");
    assert!(!fingers(&mut f, &mut client).contains(&Frame));
    hand.up(&mut f, 0);
    assert_at_rest(&f);
}

/// All that one frame of the screen told is one of the client's, in the order it was told.
#[test]
fn what_the_screen_tells_at_once_is_one_frame_in_its_order() {
    let (mut f, mut client, window) = with_panel();
    let mut hand = Hand::new(PANEL);
    let both = [
        (0, FingerAction::Down(at(10.0, 10.0))),
        (1, FingerAction::Down(at(20.0, 20.0))),
    ];
    hand.does(&mut f, &both);
    fingers(&mut f, &mut client);
    hand.does(&mut f, &[(0, FingerAction::Up), (1, FingerAction::Up)]);
    assert_eq!(fingers(&mut f, &mut client), [Up(0), Up(1), Frame]);
    assert_at_rest(&f);

    hand.does(&mut f, &both);
    fingers(&mut f, &mut client);
    let moves = (0, FingerAction::Motion(at(12.0, 10.0)));
    hand.does(&mut f, &[moves, (1, FingerAction::Up)]);
    let said = fingers(&mut f, &mut client);
    assert_eq!(said, [Motion(0, 12.0, 10.0), Up(1), Frame]);
    // The finger that leads gives way to one in its own slot, which has another number.
    let again = [
        (0, FingerAction::Up),
        (0, FingerAction::Down(at(30.0, 30.0))),
    ];
    hand.does(&mut f, &again);
    let said = fingers(&mut f, &mut client);
    assert_eq!(said, [Up(0), Down(1, on(window), 30.0, 30.0), Frame]);
    // And to one that comes down before it goes up.
    let before = [
        (3, FingerAction::Down(at(40.0, 40.0))),
        (0, FingerAction::Up),
    ];
    hand.does(&mut f, &before);
    let said = fingers(&mut f, &mut client);
    assert_eq!(said, [Down(0, on(window), 40.0, 40.0), Up(1), Frame]);
    assert!(f.state().input.touches.hold_pointer(), "it leads");
    hand.up(&mut f, 3);
    assert_eq!(fingers(&mut f, &mut client), [Up(0), Frame]);
    assert_at_rest(&f);
}
