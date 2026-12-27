// SPDX-License-Identifier: GPL-3.0-or-later
//! What ends a touch before its finger goes up: no client keeps a finger, and none comes back.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use koke_dbus::logind::SleepDelay;

use super::TouchSaid::{Cancel, Down, Frame, Motion, Up};
use super::*;

/// Two clients with a finger on each (slots 0 and 1), told of both.
fn two_touched() -> (Fixture, TestClient, TestClient, Hand) {
    let (mut f, mut one, _) = with_panel();
    let (mut two, _) = aware(&mut f);
    let ids = window_ids(&f);
    place_window(&mut f, ids[1], 600.0, 400.0);
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.down(&mut f, 1, 610.0, 410.0);
    assert!(matches!(
        fingers(&mut f, &mut one)[..],
        [Down(0, ..), Frame]
    ));
    assert!(matches!(
        fingers(&mut f, &mut two)[..],
        [Down(1, ..), Frame]
    ));
    (f, one, two, hand)
}

/// The client hears that its fingers are taken back, and nothing after it.
fn taken_back(said: &[TouchSaid]) -> bool {
    let cancels = said.iter().filter(|said| **said == Cancel).count();
    cancels == 1 && said.last() == Some(&Cancel) && !said.iter().any(|s| matches!(s, Up(_)))
}

/// Whatever takes the fingers back takes them from every client, the fingers that are still
/// there do nothing until they go up, and the next ones work.
#[test]
fn what_takes_the_fingers_back_takes_all_of_them() {
    type Takes = (&'static str, fn(&mut Fixture, &mut Hand));
    let ends: [Takes; 4] = [
        ("the screen", |f, hand| {
            hand.does(f, &[(1, FingerAction::Cancel)]);
        }),
        ("a palm among the others", |f, hand| {
            let palm = [(0, FingerAction::Cancel), (1, FingerAction::Cancel)];
            hand.does(f, &palm);
        }),
        ("a reset", |f, _| f.inject(InputEvent::PointerReset)),
        ("a pause", |f, _| {
            f.state_mut().session_pausing();
            f.inject(InputEvent::PointerReset);
        }),
    ];
    for (what, end) in ends {
        let (mut f, mut one, mut two, mut hand) = two_touched();
        end(&mut f, &mut hand);
        let said = fingers(&mut f, &mut one);
        assert!(taken_back(&said), "{what}: {said:?}");
        let said = fingers(&mut f, &mut two);
        assert!(taken_back(&said), "{what}: {said:?}");

        hand.moves(&mut f, 0, 20.0, 20.0);
        hand.up(&mut f, 0);
        hand.up(&mut f, 1);
        assert_eq!(told(&mut f, &mut one), (vec![], vec![]), "{what}");
        assert_eq!(told(&mut f, &mut two), (vec![], vec![]), "{what}");
        assert_at_rest(&f);
        hand.down(&mut f, 0, 10.0, 10.0);
        hand.up(&mut f, 0);
        let said = fingers(&mut f, &mut one);
        assert!(matches!(said[..], [Down(0, ..), Frame, Up(0), Frame]));
    }
}

/// The machine goes to sleep with fingers on the panel, and nothing tells when they went up:
/// none is left behind, neither one from before the sleep's announcement nor one that landed
/// after it, and the next ones work.
#[test]
fn a_sleep_leaves_no_finger_behind() {
    let (mut f, mut one, mut two, mut hand) = two_touched();
    let (_logind, given) = UnixStream::pair().expect("a pair");
    let delay = SleepDelay::holding(OwnedFd::from(given));
    f.state_mut().prepare_for_sleep(delay);
    let said = fingers(&mut f, &mut one);
    assert!(taken_back(&said), "{said:?}");
    let said = fingers(&mut f, &mut two);
    assert!(taken_back(&said), "{said:?}");
    assert_at_rest(&f);

    hand.down(&mut f, 2, 20.0, 20.0);
    f.state_mut().resumed_from_sleep();
    assert_at_rest(&f);
    let said = fingers(&mut f, &mut one);
    assert!(said.is_empty() || taken_back(&said), "{said:?}");

    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.up(&mut f, 0);
    let said = fingers(&mut f, &mut one);
    assert!(
        matches!(said[..], [Down(0, ..), Frame, Up(0), Frame]),
        "{said:?}"
    );
}

#[test]
fn a_screen_that_goes_takes_its_fingers_along() {
    let (mut f, mut one, mut two, _) = two_touched();
    let other = DeviceId(6);
    plug(&mut f, touch_screen(other, "another"));
    let mut second = Hand::new(other);
    second.down(&mut f, 0, 20.0, 20.0);
    fingers(&mut f, &mut one);
    unplug(&mut f, PANEL);
    assert!(taken_back(&fingers(&mut f, &mut one)));
    assert!(taken_back(&fingers(&mut f, &mut two)));
    assert!(f.state().input.touches.touches(), "the other screen's");
    second.up(&mut f, 0);
    assert_at_rest(&f);
    unplug(&mut f, other);
    assert!(!offers_touch(&mut f, &mut one));

    // The last one goes while it is touched.
    plug(&mut f, touch_screen(PANEL, "a panel"));
    fingers(&mut f, &mut one);
    one.take_touch().expect("the fingers");
    f.roundtrip(&mut one).expect("a roundtrip");
    Hand::new(PANEL).down(&mut f, 0, 10.0, 10.0);
    unplug(&mut f, PANEL);
    let said = fingers(&mut f, &mut one);
    assert!(taken_back(&said), "{said:?}");
    assert!(!one.has_touch());
    assert_at_rest(&f);
}

#[test]
fn the_lock_and_the_unlock_take_the_fingers_back() {
    let (mut f, mut one, mut two, mut hand) = two_touched();
    let mut locker = lock(&mut f);
    assert!(taken_back(&fingers(&mut f, &mut one)));
    assert!(taken_back(&fingers(&mut f, &mut two)));
    // The finger that is still there does not reach the lock.
    hand.moves(&mut f, 0, 20.0, 20.0);
    hand.up(&mut f, 0);
    hand.up(&mut f, 1);
    assert_eq!(fingers(&mut f, &mut locker), []);

    hand.down(&mut f, 0, 10.0, 10.0);
    unlock(&mut f, &mut locker);
    let said = fingers(&mut f, &mut locker);
    assert!(said.contains(&Cancel) && !said.contains(&Up(0)), "{said:?}");
    hand.moves(&mut f, 0, 20.0, 20.0);
    hand.up(&mut f, 0);
    assert_eq!(told(&mut f, &mut one), (vec![], vec![]));
    assert_at_rest(&f);
}

/// The surface goes, and what is below it does not get the rest of the touch.
#[test]
fn a_surface_that_goes_leaves_its_finger_to_nobody() {
    let (mut f, mut client, window) = with_panel();
    let below = f.map_toplevel(&mut client).expect("a window");
    let ids = window_ids(&f);
    place_window(&mut f, ids[1], 0.0, 0.0);
    fingers(&mut f, &mut client);
    let mut hand = Hand::new(PANEL);
    hand.down(&mut f, 0, 10.0, 10.0);
    hand.down(&mut f, 1, 12.0, 12.0);
    let said = fingers(&mut f, &mut client);
    let Down(0, Some(ClientSurface::Toplevel(touched)), ..) = said[0] else {
        panic!("{said:?}");
    };
    client.destroy_toplevel(touched).expect("gone");
    f.roundtrip(&mut client).expect("a roundtrip");
    hand.moves(&mut f, 0, 20.0, 20.0);
    assert_eq!(fingers(&mut f, &mut client), []);
    hand.up(&mut f, 0);
    assert_eq!(fingers(&mut f, &mut client), [Up(0), Frame]);
    // Taken back with the surface gone.
    f.inject(InputEvent::PointerReset);
    let said = fingers(&mut f, &mut client);
    assert!(!said.iter().any(|said| matches!(said, Down(..))));
    assert_at_rest(&f);
    let left = if touched == window { below } else { window };
    hand.down(&mut f, 0, 10.0, 10.0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(said, [Down(0, on(left), 10.0, 10.0), Frame]);
    hand.up(&mut f, 0);
}

#[test]
fn a_client_that_dies_touched_leaves_the_others_their_fingers() {
    let (mut f, one, mut two, mut hand) = two_touched();
    f.disconnect(one).expect("gone");
    hand.does(
        &mut f,
        &[
            (0, FingerAction::Motion(at(20.0, 20.0))),
            (1, FingerAction::Motion(at(620.0, 425.0))),
        ],
    );
    assert_eq!(fingers(&mut f, &mut two), [Motion(1, 20.0, 25.0), Frame]);
    hand.up(&mut f, 0);
    hand.up(&mut f, 1);
    assert_eq!(fingers(&mut f, &mut two), [Up(1), Frame]);
    assert_at_rest(&f);
}

#[test]
fn an_output_that_goes_during_a_touch_leaves_the_finger_on_the_rest() {
    let mut f = Fixture::two_outputs().expect("two outputs");
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (mut client, _) = aware(&mut f);
    let id = window_ids(&f)[0];
    place_window(&mut f, id, 1900.0, 380.0);
    let mut hand = Hand::new(PANEL);
    // The panel spans both: neither is known to be its own.
    hand.does(&mut f, &[(0, FingerAction::Down([0.75, 0.5]))]);
    let said = fingers(&mut f, &mut client);
    assert!(matches!(said[..], [Down(0, _, x, y), Frame] if (x, y) == (20.0, 20.0)));
    let second = f.output_ids()[1];
    f.remove_output(second);
    hand.does(&mut f, &[(0, FingerAction::Motion([0.76, 0.5]))]);
    hand.up(&mut f, 0);
    let said = fingers(&mut f, &mut client);
    assert_eq!(said[said.len() - 2..], [Up(0), Frame], "{said:?}");
    assert_at_rest(&f);
}
