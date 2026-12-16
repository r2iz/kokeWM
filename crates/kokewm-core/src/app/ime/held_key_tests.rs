// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys held while the input method's keyboard grab starts or ends, or while the input
//! method restarts (m2-plan 5, stage 7, I8: fcitx5 #1699, umbriel #237), against the
//! headless fixture. The fake input method does what fcitx5 5.1.23 does (m2-plan 14.4, I7):
//! at each activation it grabs the keyboard and makes a virtual keyboard with the grab's
//! keymap; it hands back the keys it does not use while they are held, and repeats them
//! there as a release and a press for as long as its grab holds them; at the `done` after a
//! deactivation it lets go of its grab and its virtual keyboard at once, so that whatever
//! is still on its way to the grab is discarded.
//!
//! Nothing may stick or repeat forever: each press a grab got is released on it before the
//! input method lets go of the grab (else the input method would go on repeating the key),
//! no grab gets the release of a press it did not get, every client is left with no key
//! pressed, and Smithay's keyboard holds nothing once the keys are up.

use std::collections::BTreeSet;
use std::os::unix::net::UnixStream;

use crate::app::activation::TYPING_QUIET;
use crate::app::client::ClientCaps;
use crate::app::supervisor::ServiceId;
use crate::testkit::client::{
    ClientSurface, ClientTextInput, ClientToplevel, GrabEvent, ImEvent, SeatEvent, TestClient,
    TextInputRequest,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_A, KEY_B, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT};

/// I (evdev): Mod+Ctrl+Shift+I bypasses the input method.
const KEY_I: u32 = 23;
/// R (evdev): Mod+Ctrl+Shift+R restarts the input method.
const KEY_R: u32 = 19;
/// The masks of Shift, Control and Mod4 (Super) in the default keymaps.
const SHIFT: u32 = 1;
const CONTROL: u32 = 4;
const SUPER: u32 = 64;

/// A client that holds the privileges of the input method and of the virtual keyboard,
/// with its input method created, that lets go at each deactivation as fcitx5 does.
fn fcitx5(fixture: &mut Fixture) -> TestClient {
    let caps = ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD;
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    fixture
        .state_mut()
        .insert_client_with(server_end, caps)
        .expect("a privileged client");
    let mut client = TestClient::new(client_end).expect("a client");
    // The first round trip delivers the globals, the second the binds they trigger.
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.let_go_at_deactivation();
    client.create_input_method().expect("an input method");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// A window with an enabled text input, the fake input method active for it, the other
/// clients of a test, and what the input method's grabs got.
struct Session {
    fixture: Fixture,
    app: TestClient,
    window: ClientToplevel,
    text_input: ClientTextInput,
    im: TestClient,
    others: Vec<TestClient>,
    /// What the grabs of the input method got, in order.
    grabbed: Vec<GrabEvent>,
}

impl Session {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut app = fixture.connect().expect("a client");
        let window = fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        let text_input = app.text_input().expect("a text input");
        fixture.roundtrip(&mut app).expect("a roundtrip");
        let im = fcitx5(&mut fixture);
        let mut s = Self {
            fixture,
            app,
            window,
            text_input,
            im,
            others: Vec::new(),
            grabbed: Vec::new(),
        };
        s.text_input(&[TextInputRequest::Enable, TextInputRequest::Commit]);
        s.activated();
        s.app.take_seat_events();
        s
    }

    /// Makes `requests` of the window's text input.
    fn text_input(&mut self, requests: &[TextInputRequest<'_>]) {
        self.app
            .text_input_requests(self.text_input, requests)
            .expect("requests");
        self.settle();
    }

    /// The input method was activated: it grabs the keyboard and makes a virtual keyboard
    /// with the grab's keymap.
    fn activated(&mut self) {
        let events = self.im.take_input_method_events();
        assert!(events.contains(&ImEvent::Activate), "{events:?}");
        self.im.grab_keyboard().expect("a grab");
        self.settle();
        let Some(keymap) = self.grabbed.iter().rev().find_map(|event| match event {
            GrabEvent::Keymap(keymap) => Some(keymap.clone()),
            _ => None,
        }) else {
            panic!("the grab starts with a keymap: {:?}", self.grabbed);
        };
        self.im
            .create_virtual_keyboard()
            .expect("a virtual keyboard");
        self.im
            .virtual_keyboard_keymap(&keymap)
            .expect("the grab's keymap");
        self.settle();
    }

    /// A key of the seat's keyboard.
    fn key(&mut self, key: u32, pressed: bool) {
        self.fixture.key(key, pressed);
        self.settle();
    }

    /// A key of the input method's virtual keyboard.
    fn hand_back(&mut self, key: u32, pressed: bool) {
        self.im.virtual_key(key, pressed).expect("a virtual key");
        self.settle();
    }

    /// Presses `key`, which the grab takes and the input method hands back, and holds it
    /// past two repeats of the input method.
    fn hold_handed_back(&mut self, key: u32) {
        self.key(key, true);
        self.hand_back(key, true);
        for _ in 0..2 {
            self.hand_back(key, false);
            self.hand_back(key, true);
        }
        assert_eq!(
            grab_keys(&self.grabbed).last(),
            Some(&(key, true)),
            "the grab took the key"
        );
    }

    /// A client of the test besides the window's, which it keeps until it ends.
    fn add_client(&mut self) -> &mut TestClient {
        let client = self.fixture.connect().expect("a client");
        self.others.push(client);
        self.others.last_mut().expect("just added")
    }

    /// Maps a window of the test's last other client, which takes the keyboard (the user
    /// stopped typing a second before).
    fn map_other_window(&mut self) -> ClientToplevel {
        self.fixture.state_mut().age_activation(TYPING_QUIET);
        let client = self.others.last_mut().expect("an other client");
        let window = self
            .fixture
            .map_toplevel(client)
            .expect("a mapped toplevel");
        self.settle();
        assert_eq!(
            self.others
                .last()
                .expect("an other client")
                .keyboard_focus(),
            Some(ClientSurface::Toplevel(window))
        );
        window
    }

    /// The input method dies (as the Supervisor ends it to restart it), and the next
    /// instance comes once its connection is gone (m2-plan 3.36): it is activated for the
    /// window's text input, which stayed enabled. Returns what the dead one's grabs got.
    fn restart_input_method(&mut self) -> Vec<GrabEvent> {
        let old = std::mem::take(&mut self.grabbed);
        let stand_in = self.fixture.connect().expect("a client");
        let dead = std::mem::replace(&mut self.im, stand_in);
        self.fixture.disconnect(dead).expect("the instance ends");
        self.settle();
        self.im = fcitx5(&mut self.fixture);
        self.settle();
        old
    }

    fn settle(&mut self) {
        let mut clients: Vec<&mut TestClient> = vec![&mut self.app, &mut self.im];
        clients.extend(self.others.iter_mut());
        self.fixture.settle(&mut clients).expect("settled");
        self.grabbed.extend(self.im.take_grab_events());
    }

    /// The keys Smithay's keyboard holds down (evdev codes, in order).
    fn pressed(&self) -> Vec<u32> {
        let pressed: BTreeSet<u32> = self
            .fixture
            .state()
            .seat
            .keyboard
            .pressed_keys()
            .into_iter()
            .map(|code| code.raw() - 8)
            .collect();
        pressed.into_iter().collect()
    }

    /// Nothing sticks: see the module documentation.
    fn assert_nothing_stuck(&self) {
        assert_eq!(grab_unpaired(&self.grabbed), BTreeSet::new(), "a grab");
        assert_eq!(
            unpaired(self.app.seat_events()),
            BTreeSet::new(),
            "the window's client"
        );
        for (n, other) in self.others.iter().enumerate() {
            assert_eq!(
                unpaired(other.seat_events()),
                BTreeSet::new(),
                "other client {n}"
            );
        }
        assert_eq!(self.pressed(), Vec::<u32>::new(), "Smithay's keyboard");
    }
}

/// The keys a client still holds pressed after `events`, as it sees them: those an enter
/// listed and those pressed, until their releases or a leave.
fn unpaired(events: &[SeatEvent]) -> BTreeSet<u32> {
    let mut held = BTreeSet::new();
    for event in events {
        match event {
            SeatEvent::KeyboardEnter { keys, .. } => held.extend(keys.iter().copied()),
            SeatEvent::KeyboardLeave { .. } => held.clear(),
            SeatEvent::Key { key, pressed: true } => {
                assert!(held.insert(*key), "{key} pressed twice: {events:?}");
            }
            SeatEvent::Key {
                key,
                pressed: false,
            } => assert!(held.remove(key), "{key} released unpressed: {events:?}"),
            _ => {}
        }
    }
    held
}

/// The keys the grabs still hold pressed after `events`, which the input method would
/// repeat.
fn grab_unpaired(events: &[GrabEvent]) -> BTreeSet<u32> {
    let mut held = BTreeSet::new();
    for event in events {
        match *event {
            GrabEvent::Key { key, pressed: true } => {
                assert!(held.insert(key), "{key} pressed twice: {events:?}");
            }
            GrabEvent::Key {
                key,
                pressed: false,
            } => assert!(held.remove(&key), "{key} released unpressed: {events:?}"),
            _ => {}
        }
    }
    held
}

fn grab_keys(events: &[GrabEvent]) -> Vec<(u32, bool)> {
    events
        .iter()
        .filter_map(|event| match *event {
            GrabEvent::Key { key, pressed } => Some((key, pressed)),
            _ => None,
        })
        .collect()
}

fn keys(events: &[SeatEvent]) -> Vec<(u32, bool)> {
    events
        .iter()
        .filter_map(|event| match *event {
            SeatEvent::Key { key, pressed } => Some((key, pressed)),
            _ => None,
        })
        .collect()
}

/// The `modifiers` a grab got: their held masks.
fn grab_modifiers(events: &[GrabEvent]) -> Vec<u32> {
    events
        .iter()
        .filter_map(|event| match *event {
            GrabEvent::Modifiers { depressed, .. } => Some(depressed),
            _ => None,
        })
        .collect()
}

// The grab ends while a key is held.

/// The window's text input is disabled while the key is held.
#[test]
fn a_key_held_while_the_text_input_is_disabled_is_released_on_the_grab_first() {
    let mut s = Session::new();
    s.hold_handed_back(KEY_A);

    s.text_input(&[TextInputRequest::Disable, TextInputRequest::Commit]);
    s.key(KEY_A, false);

    s.assert_nothing_stuck();
    assert_eq!(
        keys(s.app.seat_events()),
        [(KEY_A, true), (KEY_A, false)].repeat(3),
        "the client got the key and the input method's repeats, released once"
    );
}

/// Another client's window, without a text input, takes the keyboard while the key is
/// held (the input method is deactivated).
#[test]
fn a_key_held_while_the_keyboard_moves_on_is_released_on_the_grab_first() {
    let mut s = Session::new();
    s.hold_handed_back(KEY_A);

    s.add_client();
    s.map_other_window();
    s.key(KEY_A, false);

    s.assert_nothing_stuck();
}

/// Another client's window, whose text input is enabled already, takes the keyboard while
/// the key is held: the input method is deactivated and activated for it at once, with the
/// same grab, which still holds the key until it lets go. The next grab gets nothing of the
/// key, and the keys typed after it.
#[test]
fn a_key_held_while_the_input_method_moves_to_another_text_input_is_released_on_the_grab_first() {
    let mut s = Session::new();
    s.hold_handed_back(KEY_A);

    let other = s.add_client();
    let text_input = other.text_input().expect("a text input");
    other
        .text_input_requests(
            text_input,
            &[TextInputRequest::Enable, TextInputRequest::Commit],
        )
        .expect("requests");
    s.map_other_window();
    s.activated();
    let start = s.grabbed.len();
    s.key(KEY_A, false);
    s.key(KEY_B, true);
    s.key(KEY_B, false);

    s.assert_nothing_stuck();
    assert_eq!(
        grab_keys(&s.grabbed[start..]),
        [(KEY_B, true), (KEY_B, false)]
    );
}

/// The screen locks while Mod is held (as Mod+L locks it): the lock screen has the
/// keyboard, and no key reaches the input method.
#[test]
fn mod_held_while_the_screen_locks_is_released_on_the_grab_first() {
    let mut s = Session::new();
    s.hold_handed_back(KEY_LEFTMETA);

    let locker = s.add_client();
    locker.lock_session().expect("a lock");
    s.settle();
    let locker = s.others.last_mut().expect("the locker");
    let lock_surface = locker.lock_surface("fixture-1").expect("a lock surface");
    s.settle();
    s.others
        .last_mut()
        .expect("the locker")
        .ack_lock_surface_and_attach(lock_surface)
        .expect("a drawn lock surface");
    s.settle();
    let output = s.fixture.output_id();
    s.fixture.state_mut().lock_frame_shown(output);
    s.settle();
    assert!(s.others.last().expect("the locker").is_locked());
    s.key(KEY_LEFTMETA, false);

    s.assert_nothing_stuck();
}

/// The input method is bypassed while the key is held: its grab stays, and gets the
/// release at once; the input method hands it back.
#[test]
fn a_key_held_while_the_input_method_is_bypassed_is_released_on_the_grab() {
    let mut s = Session::new();
    s.hold_handed_back(KEY_A);

    s.fixture
        .key_combo(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_I]);
    s.settle();
    assert!(
        grab_keys(&s.grabbed).contains(&(KEY_A, false)),
        "{:?}",
        s.grabbed
    );
    s.hand_back(KEY_A, false);
    s.key(KEY_A, false);

    s.assert_nothing_stuck();
}

// The grab starts while a key is held.

/// A key the client got before the input method took the keys (its text input was
/// disabled) is released to the client, though the grab started meanwhile: the grab gets
/// nothing of it.
#[test]
fn a_key_held_while_the_grab_starts_is_released_to_the_client() {
    let mut s = Session::new();
    s.text_input(&[TextInputRequest::Disable, TextInputRequest::Commit]);
    s.app.take_seat_events();
    s.key(KEY_A, true);
    s.key(KEY_LEFTSHIFT, true);
    assert_eq!(
        keys(s.app.seat_events()),
        [(KEY_A, true), (KEY_LEFTSHIFT, true)]
    );

    s.text_input(&[TextInputRequest::Enable, TextInputRequest::Commit]);
    let start = s.grabbed.len();
    s.activated();
    s.key(KEY_A, false);
    s.key(KEY_LEFTSHIFT, false);

    s.assert_nothing_stuck();
    assert_eq!(
        keys(s.app.seat_events()),
        [
            (KEY_A, true),
            (KEY_LEFTSHIFT, true),
            (KEY_A, false),
            (KEY_LEFTSHIFT, false)
        ]
    );
    assert_eq!(grab_keys(&s.grabbed[start..]), []);
    assert_eq!(
        grab_modifiers(&s.grabbed[start..]),
        [SHIFT, 0],
        "the grab hears of the held Shift and its release"
    );
}

/// A key pressed in a window without a text input is held while the window with the
/// enabled one gets the keyboard back (a click) and the input method grabs it: the release
/// goes to the window that has the keyboard, which entered with the key held.
#[test]
fn a_key_held_while_the_keyboard_comes_to_a_text_input_is_released_to_the_client() {
    let mut s = Session::new();
    s.add_client();
    s.map_other_window();
    s.key(KEY_A, true);
    let start = s.grabbed.len();

    s.fixture.click(10.0, 10.0);
    s.settle();
    assert_eq!(
        s.app.keyboard_focus(),
        Some(ClientSurface::Toplevel(s.window))
    );
    s.activated();
    s.key(KEY_A, false);

    s.assert_nothing_stuck();
    assert_eq!(grab_keys(&s.grabbed[start..]), []);
    assert_eq!(keys(s.app.seat_events()).last(), Some(&(KEY_A, false)));
}

// The input method restarts while keys are held.

/// Mod+Ctrl+Shift+R restarts the input method while its grab holds Mod, Ctrl and Shift and
/// the client holds them as the input method handed them back. The client gets their
/// releases when the instance dies; the next one grabs the keyboard while they are still
/// held, hears of them as modifiers only, and of no key until it is pressed.
#[test]
fn keys_held_while_the_input_method_restarts_stick_nowhere() {
    let mut s = Session::new();
    for key in [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT] {
        s.key(key, true);
        s.hand_back(key, true);
    }
    s.key(KEY_R, true);
    assert_eq!(s.fixture.backend().restarts, [ServiceId::InputMethod]);

    let old = s.restart_input_method();
    assert_eq!(
        grab_keys(&old),
        [
            (KEY_LEFTMETA, true),
            (KEY_LEFTCTRL, true),
            (KEY_LEFTSHIFT, true)
        ],
        "the binding's R never reached the grab"
    );
    s.activated();
    for key in [KEY_R, KEY_LEFTSHIFT, KEY_LEFTCTRL, KEY_LEFTMETA] {
        s.key(key, false);
    }

    s.assert_nothing_stuck();
    assert_eq!(grab_keys(&s.grabbed), []);
    assert_eq!(
        grab_modifiers(&s.grabbed),
        [SUPER | CONTROL | SHIFT, SUPER | CONTROL, SUPER, 0]
    );
    let modifiers: Vec<u32> = s
        .app
        .seat_events()
        .iter()
        .filter_map(|event| match *event {
            SeatEvent::Modifiers { depressed } => Some(depressed),
            _ => None,
        })
        .collect();
    assert_eq!(modifiers.last(), Some(&0), "{modifiers:?}");
    s.key(KEY_B, true);
    s.key(KEY_B, false);
    assert_eq!(grab_keys(&s.grabbed), [(KEY_B, true), (KEY_B, false)]);
}

/// A key the input method handed back is held while the instance dies, and still held
/// after the next one grabbed the keyboard: the client gets its release once, and the
/// next instance nothing of it.
#[test]
fn a_key_held_while_the_input_method_restarts_is_released_once() {
    let mut s = Session::new();
    s.hold_handed_back(KEY_A);

    s.restart_input_method();
    s.activated();
    s.key(KEY_A, false);

    s.assert_nothing_stuck();
    assert_eq!(grab_keys(&s.grabbed), []);
    assert_eq!(
        keys(s.app.seat_events()),
        [(KEY_A, true), (KEY_A, false)].repeat(3)
    );
}
