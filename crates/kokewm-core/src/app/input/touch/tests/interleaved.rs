// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers, a mouse, a lock and a waiting policy in every order: nothing is left pressed, for
//! kokeWM or for the client, and what comes next works.

use std::collections::BTreeSet;

use super::*;
use crate::app::input::release_held;
use crate::app::policy::RequestId;
use crate::testkit::client::ShmContents;
use crate::testkit::input_codes::BTN_LEFT;

#[derive(Copy, Clone, Debug, PartialEq)]
enum Step {
    /// The finger in the slot comes down, drags, or goes up; what the screen makes of it.
    Down(i32),
    Drags(i32),
    Up(i32),
    TakenBack(i32),
    Mouse(bool),
    MouseMoves,
    Lock,
    Unlock,
    Await,
    Answer,
}
use Step::*;

/// The steps of every hand, each hand's in its own order, in all the ways they can meet.
fn orders(hands: &[&[Step]]) -> Vec<Vec<Step>> {
    if hands.iter().all(|hand| hand.is_empty()) {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for (i, hand) in hands.iter().enumerate() {
        let Some((first, rest)) = hand.split_first() else {
            continue;
        };
        let mut left = hands.to_vec();
        left[i] = rest;
        for mut order in orders(&left) {
            order.insert(0, *first);
            all.push(order);
        }
    }
    all
}

/// What a client has to take for down, from what it was told.
#[derive(Debug, Default, PartialEq)]
struct Pressed {
    fingers: BTreeSet<i32>,
    buttons: BTreeSet<u32>,
}

impl Pressed {
    fn hears(&mut self, (touch, pointer): &(Vec<TouchSaid>, Vec<SeatEvent>), what: &[Step]) {
        for said in touch {
            let sound = match said {
                TouchSaid::Down(id, ..) => self.fingers.insert(*id),
                TouchSaid::Up(id) => self.fingers.remove(id),
                TouchSaid::Motion(id, ..) => self.fingers.contains(id),
                TouchSaid::Cancel => {
                    self.fingers.clear();
                    true
                }
                TouchSaid::Frame => true,
            };
            assert!(sound, "{what:?}: {said:?} of {touch:?}");
        }
        for event in pointer {
            let sound = match event {
                SeatEvent::Button {
                    button,
                    pressed: true,
                } => self.buttons.insert(*button),
                SeatEvent::Button {
                    button,
                    pressed: false,
                } => self.buttons.remove(button),
                // A press that is taken back is let go by a leave.
                SeatEvent::PointerLeave { .. } => {
                    self.buttons.clear();
                    true
                }
                _ => true,
            };
            assert!(sound, "{what:?}: {event:?} of {pointer:?}");
        }
    }
}

struct Desk {
    f: Fixture,
    client: TestClient,
    window: ClientToplevel,
    takes: bool,
    hand: Hand,
    locker: Option<TestClient>,
    awaited: Option<RequestId>,
}

impl Desk {
    fn new(takes: bool) -> Self {
        let mut f = Fixture::new().expect("a fixture");
        plug(&mut f, touch_screen(PANEL, "a panel"));
        let mut client = f.connect().expect("a client");
        f.roundtrip(&mut client).expect("a roundtrip");
        if takes {
            client.take_touch().expect("the fingers");
        }
        let contents = ShmContents::White {
            width: 600,
            height: 400,
        };
        let window = f
            .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
            .expect("a window");
        let id = window_ids(&f)[0];
        place_window(&mut f, id, 0.0, 0.0);
        Self {
            f,
            client,
            window,
            takes,
            hand: Hand::new(PANEL),
            locker: None,
            awaited: None,
        }
    }

    fn does(&mut self, step: Step) {
        let (f, hand) = (&mut self.f, &mut self.hand);
        let x = |slot| 100.0 + 60.0 * f64::from(slot);
        match step {
            Down(slot) => hand.down(f, slot, x(slot), 100.0),
            Drags(slot) => hand.moves(f, slot, x(slot), 150.0),
            Up(slot) => hand.up(f, slot),
            TakenBack(slot) => hand.does(f, &[(slot, FingerAction::Cancel)]),
            Mouse(down) => f.button(BTN_LEFT, down),
            MouseMoves => f.pointer_at(300.0, 300.0),
            Lock => self.locker = Some(lock(f)),
            Unlock => {
                if let Some(mut locker) = self.locker.take() {
                    unlock(f, &mut locker);
                    f.disconnect(locker).expect("gone");
                }
            }
            Await => self.awaited = Some(f.state_mut().policy.pretend_awaiting()),
            Answer => {
                if let Some(awaited) = self.awaited.take() {
                    f.state_mut().policy.pretend_answered(awaited);
                    release_held(f.state_mut());
                }
            }
        }
    }

    /// Does `steps`; then nothing is held, and a tap and a click work.
    fn plays(&mut self, steps: &[Step]) {
        self.f.pointer_at(300.0, 300.0);
        told(&mut self.f, &mut self.client);
        for step in steps {
            self.does(*step);
            self.f.roundtrip(&mut self.client).expect("a roundtrip");
        }
        assert_at_rest(&self.f);
        assert_eq!(self.f.state().input_deadline(), None, "{steps:?}");
        let said = told(&mut self.f, &mut self.client);
        let mut down = Pressed::default();
        down.hears(&said, steps);
        assert_eq!(down, Pressed::default(), "{steps:?}: {said:?}");
        if !self.takes {
            assert_eq!(said.0, [], "{steps:?}");
        }

        self.hand.down(&mut self.f, 0, 50.0, 50.0);
        self.hand.up(&mut self.f, 0);
        let said = told(&mut self.f, &mut self.client);
        down.hears(&said, steps);
        assert_eq!(down, Pressed::default(), "{steps:?}: {said:?}");
        let (touch, pointer) = said;
        let press = SeatEvent::Button {
            button: BTN_LEFT,
            pressed: true,
        };
        let on = Some(ClientSurface::Toplevel(self.window));
        let tapped = matches!(touch[..], [TouchSaid::Down(0, to, 50.0, 50.0), ..] if to == on);
        assert_eq!(tapped, self.takes, "{steps:?}: {touch:?}");
        assert_eq!(
            pointer.contains(&press),
            !self.takes,
            "{steps:?}: {pointer:?}"
        );
        self.f.pointer_at(60.0, 60.0);
        self.f.button(BTN_LEFT, true);
        self.f.button(BTN_LEFT, false);
        let said = told(&mut self.f, &mut self.client);
        down.hears(&said, steps);
        assert_eq!(down, Pressed::default(), "{steps:?}: {said:?}");
        assert!(said.1.contains(&press), "{steps:?}: {said:?}");
        assert_at_rest(&self.f);
    }
}

fn plays_all(hands: &[&[Step]]) {
    for takes in [true, false] {
        let mut desk = Desk::new(takes);
        for order in orders(hands) {
            desk.plays(&order);
        }
    }
}

#[test]
fn no_order_of_two_fingers_and_a_mouse_leaves_anything_held() {
    let first = [Down(0), Drags(0), Up(0)];
    plays_all(&[&first, &[Down(1), Drags(1), Up(1)]]);
    plays_all(&[&first, &[Mouse(true), Mouse(false)]]);
    plays_all(&[&[Down(0), Up(0)], &[Mouse(true), MouseMoves, Mouse(false)]]);
    plays_all(&[&first, &[Down(1), Up(1)], &[Mouse(true), Mouse(false)]]);
}

#[test]
fn nor_does_one_in_which_the_screen_takes_a_finger_back() {
    plays_all(&[&[Down(0), Drags(0), TakenBack(0)], &[Down(1), Up(1)]]);
    plays_all(&[
        &[Down(0), Drags(0), TakenBack(0)],
        &[Mouse(true), Mouse(false)],
    ]);
    plays_all(&[
        &[Down(0), Drags(0), TakenBack(0)],
        &[Down(1), Up(1)],
        &[Mouse(true), Mouse(false)],
    ]);
}

#[test]
fn nor_does_one_across_a_lock_or_the_wait_for_the_policy() {
    plays_all(&[&[Down(0), Drags(0), Up(0)], &[Lock, Unlock]]);
    plays_all(&[&[Down(0), Drags(0), Up(0)], &[Await, Answer]]);
    plays_all(&[&[Down(0), Up(0)], &[Down(1), Up(1)], &[Await, Answer]]);
}
