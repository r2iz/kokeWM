// SPDX-License-Identifier: GPL-3.0-or-later
//! The virtual keyboards against the headless fixture (m2-plan 5, stage 7, I4; the judgement
//! tests (a), (b) and (c) of 2.1 (2)): a client's window and text input, and a fake input
//! method that does what fcitx5 5.1.22 does (m2-plan 14.4). At each activation it grabs the
//! keyboard and makes a virtual keyboard with the keymap the grab got; it hands back the
//! keys it does not use through the virtual keyboard while they are held, repeats them as a
//! release and a press, and releases through it every key its grab got, also those it
//! swallowed (after the seat's release went to the grab); its virtual keyboard's modifiers
//! are a copy of the grab's. At each deactivation it releases its grab and destroys its
//! virtual keyboard, whatever that holds.

use std::collections::BTreeSet;
use std::os::unix::net::UnixStream;

use smithay::input::keyboard::{Keycode, xkb};

use crate::app::activation::TYPING_QUIET;
use crate::app::census_keys::{
    IME_INPUT_METHODS, IME_KEYBOARD_GRABS, IME_POPUPS, IME_TEXT_INPUTS, IME_VIRTUAL_KEYBOARDS,
};
use crate::app::client::ClientCaps;
use crate::app::input::release_held;
use crate::config::KeyboardConfig;
use crate::input::InputEvent;
use crate::testkit::client::{
    ClientTextInput, ClientToplevel, GrabEvent, ImEvent, ImRequest, SeatEvent, TestClient,
    TextInputEvent, TextInputRequest,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    KEY_A, KEY_B, KEY_C, KEY_ENTER, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
};
use crate::testkit::log_capture::capture;

/// The Shift modifier's bit in the default keymaps.
const SHIFT: u32 = 1;

/// No key held.
const NO_KEYS: [u32; 0] = [];

/// What the warning about a virtual keyboard's keymap says.
const KEYMAP_WARNING: &str =
    "a virtual keyboard's keymap is not the seat's; its keys are read with the seat's";

/// A client that holds the privileges of the input method and of the virtual keyboard, with
/// its input method created.
fn input_method_client(fixture: &mut Fixture) -> TestClient {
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
    client.create_input_method().expect("an input method");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// A window with an enabled text input, and the fake input method active for it.
struct Typing {
    fixture: Fixture,
    app: TestClient,
    window: ClientToplevel,
    text_input: ClientTextInput,
    im: TestClient,
}

impl Typing {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut app = fixture.connect().expect("a client");
        let window = fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        let text_input = app.text_input().expect("a text input");
        fixture.roundtrip(&mut app).expect("a roundtrip");
        let im = input_method_client(&mut fixture);
        let mut typing = Self {
            fixture,
            app,
            window,
            text_input,
            im,
        };
        typing.text_input(&[TextInputRequest::Enable, TextInputRequest::Commit]);
        typing.activated();
        typing.app.take_seat_events();
        typing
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
        assert_eq!(
            self.im.take_input_method_events().first(),
            Some(&ImEvent::Activate)
        );
        self.im.grab_keyboard().expect("a grab");
        self.settle();
        let start = self.im.take_grab_events();
        let Some(GrabEvent::Keymap(keymap)) = start.first() else {
            panic!("the grab starts with a keymap: {start:?}");
        };
        let keymap = keymap.clone();
        self.im
            .create_virtual_keyboard()
            .expect("a virtual keyboard");
        self.im
            .virtual_keyboard_keymap(&keymap)
            .expect("the grab's keymap");
        self.settle();
    }

    /// The input method was deactivated: it releases its grab and destroys its virtual
    /// keyboard. Returns what its grab got until then.
    fn deactivated(&mut self) -> Vec<GrabEvent> {
        assert!(
            self.im
                .take_input_method_events()
                .contains(&ImEvent::Deactivate)
        );
        self.im.release_keyboard_grab();
        self.im.destroy_virtual_keyboard();
        self.settle();
        self.im.take_grab_events()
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

    fn settle(&mut self) {
        self.fixture
            .settle(&mut [&mut self.app, &mut self.im])
            .expect("settled");
    }

    /// The keys the window's client got since this was last asked.
    fn app_keys(&mut self) -> Vec<(u32, bool)> {
        keys(&self.app.take_seat_events())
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

fn grab_keys(events: &[GrabEvent]) -> Vec<(u32, bool)> {
    events
        .iter()
        .filter_map(|event| match *event {
            GrabEvent::Key { key, pressed } => Some((key, pressed)),
            _ => None,
        })
        .collect()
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

/// The keys the grab still holds pressed after `events`.
fn grab_unpaired(events: &[GrabEvent]) -> BTreeSet<u32> {
    let mut held = BTreeSet::new();
    for (key, pressed) in grab_keys(events) {
        if pressed {
            assert!(held.insert(key), "{key} pressed twice: {events:?}");
        } else {
            assert!(held.remove(&key), "{key} released unpressed: {events:?}");
        }
    }
    held
}

/// The text of the `layout` keymap (pc105, xkbcommon's default rules).
pub(super) fn keymap_of(layout: &str) -> String {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    xkb::Keymap::new_from_names(
        &context,
        "",
        "pc105",
        layout,
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .expect("the layout (xkeyboard-config)")
    .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
}

fn jp() -> KeyboardConfig {
    KeyboardConfig {
        model: "pc105".into(),
        layout: "jp".into(),
        ..KeyboardConfig::default()
    }
}

/// m2-plan 5, I4: a key held down that the input method hands back reaches the client as
/// one press and one release, though the seat's release went to the grab first.
#[test]
fn a_held_key_the_input_method_hands_back_reaches_the_client_once() {
    let mut t = Typing::new();
    t.key(KEY_A, true);
    assert_eq!(t.app_keys(), [], "the grab took it");
    t.hand_back(KEY_A, true);
    assert_eq!(t.app_keys(), [(KEY_A, true)]);

    t.key(KEY_A, false);
    t.hand_back(KEY_A, false);
    assert_eq!(t.app_keys(), [(KEY_A, false)]);
    assert_eq!(
        grab_keys(&t.im.take_grab_events()),
        [(KEY_A, true), (KEY_A, false)]
    );
    assert_eq!(t.pressed(), NO_KEYS);
}

/// The input method repeats a key it hands back as a release and a press each time: the
/// client gets them in pairs.
#[test]
fn the_input_methods_repeats_reach_the_client_in_pairs() {
    let mut t = Typing::new();
    t.key(KEY_A, true);
    t.hand_back(KEY_A, true);
    for _ in 0..3 {
        t.hand_back(KEY_A, false);
        t.hand_back(KEY_A, true);
    }
    t.key(KEY_A, false);
    t.hand_back(KEY_A, false);

    let mut expected = vec![(KEY_A, true)];
    for _ in 0..3 {
        expected.extend([(KEY_A, false), (KEY_A, true)]);
    }
    expected.push((KEY_A, false));
    assert_eq!(t.app_keys(), expected);
    assert_eq!(t.pressed(), NO_KEYS);
}

/// fcitx5 ends a conversion at the Enter in one go: it commits the text and then hands the
/// Enter back. The client gets the text (to its text input's `done`) before the key, both
/// when the Enter is still down (the key goes past the seat's state) and when it is up
/// (the key is the virtual keyboard's own), so that a terminal sends the text before the
/// newline.
#[test]
fn text_the_input_method_commits_reaches_the_client_before_the_key_it_hands_back_next() {
    for enter_held in [true, false] {
        let mut t = Typing::new();
        t.key(KEY_ENTER, true);
        if !enter_held {
            t.key(KEY_ENTER, false);
        }
        t.app.take_text_input_events(t.text_input);
        let keys = t.app.keys_received();

        t.im.input_method_requests(&[ImRequest::CommitString("日本語"), ImRequest::Commit])
            .expect("requests");
        t.hand_back(KEY_ENTER, true);

        let events = t.app.take_text_input_events(t.text_input);
        assert_eq!(
            events.first(),
            Some(&TextInputEvent::Commit(Some("日本語".into()))),
            "{events:?}"
        );
        assert_eq!(t.app_keys(), [(KEY_ENTER, true)], "held: {enter_held}");
        assert_eq!(
            t.app.keys_before_dones(t.text_input).last(),
            Some(&keys),
            "the text's done came before the Enter (held: {enter_held})"
        );
    }
}

/// m2-plan 14.4: fcitx5 releases through its virtual keyboard every key its grab got, also
/// those it swallowed (once for each repeat of a held one): those go nowhere.
#[test]
fn the_release_of_a_key_the_input_method_swallowed_goes_nowhere() {
    let mut t = Typing::new();
    t.key(KEY_A, true);
    t.im.input_method_requests(&[ImRequest::CommitString("あ"), ImRequest::Commit])
        .expect("requests");
    t.hand_back(KEY_A, false);
    t.hand_back(KEY_A, false);
    t.key(KEY_A, false);
    t.hand_back(KEY_A, false);
    assert_eq!(t.app_keys(), []);
    assert_eq!(t.pressed(), NO_KEYS);
}

/// B4-05: a reset (the nested host's keyboard enter) that holds a key a virtual keyboard
/// holds makes it the seat's too: the virtual keyboard's release, or its going, leaves it
/// down, and the seat's own release lets it go up, once.
#[test]
fn a_reset_holding_a_virtual_keyboards_key_makes_it_the_seats_too() {
    for destroyed in [false, true] {
        let mut t = Typing::new();
        t.hand_back(KEY_A, true);
        assert_eq!(t.app_keys(), [(KEY_A, true)]);

        t.fixture.inject(InputEvent::KeyboardReset {
            held: vec![Keycode::new(KEY_A + 8)],
        });
        t.settle();
        if destroyed {
            t.im.destroy_virtual_keyboard();
            t.settle();
        } else {
            t.hand_back(KEY_A, false);
        }
        assert_eq!(
            t.app_keys(),
            [],
            "the seat holds it (destroyed: {destroyed})"
        );
        assert_eq!(t.pressed(), [KEY_A], "destroyed: {destroyed}");

        t.fixture
            .inject(InputEvent::KeyboardReset { held: Vec::new() });
        t.settle();
        assert_eq!(t.app_keys(), [(KEY_A, false)], "destroyed: {destroyed}");
        assert_eq!(t.pressed(), NO_KEYS, "destroyed: {destroyed}");
    }
}

/// A key the seat does not hold is the virtual keyboard's own: it moves the seat's state
/// (a Shift shifts, and the grab hears of it) until its release.
#[test]
fn a_key_the_seat_does_not_hold_is_the_virtual_keyboards_own() {
    let mut t = Typing::new();
    t.hand_back(KEY_LEFTSHIFT, true);
    t.hand_back(KEY_B, true);
    assert_eq!(t.pressed(), [KEY_LEFTSHIFT, KEY_B]);
    t.hand_back(KEY_B, false);
    t.hand_back(KEY_LEFTSHIFT, false);

    let events = t.app.take_seat_events();
    assert_eq!(
        keys(&events),
        [
            (KEY_LEFTSHIFT, true),
            (KEY_B, true),
            (KEY_B, false),
            (KEY_LEFTSHIFT, false)
        ]
    );
    assert!(events.contains(&SeatEvent::Modifiers { depressed: SHIFT }));
    assert_eq!(
        t.im.take_grab_events(),
        [
            GrabEvent::Modifiers {
                depressed: SHIFT,
                latched: 0,
                locked: 0,
                group: 0
            },
            GrabEvent::Modifiers {
                depressed: 0,
                latched: 0,
                locked: 0,
                group: 0
            },
        ],
        "the grab hears of the seat's modifiers, not of the keys"
    );
    assert_eq!(t.pressed(), NO_KEYS);
}

/// m2-plan 3.4: a virtual keyboard's modifiers are not taken (the input method's are a copy
/// of its grab's).
#[test]
fn a_virtual_keyboards_modifiers_change_nothing() {
    let mut t = Typing::new();
    t.im.virtual_modifiers(SHIFT, 0).expect("modifiers");
    t.settle();
    t.hand_back(KEY_B, true);
    t.hand_back(KEY_B, false);
    let events = t.app.take_seat_events();
    assert_eq!(keys(&events), [(KEY_B, true), (KEY_B, false)]);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SeatEvent::Modifiers { .. })),
        "{events:?}"
    );
    assert!(!t.fixture.state().seat.keyboard.modifier_state().shift);
}

/// The client hears the seat's modifiers while the grab takes the keys (the input method's
/// virtual keyboard's are not taken): a key handed back while Shift is held reaches it
/// shifted, and Shift is not left held in it after the input method lets go.
#[test]
fn the_client_hears_the_seats_modifiers_while_the_grab_takes_the_keys() {
    let mut t = Typing::new();
    t.key(KEY_LEFTSHIFT, true);
    t.key(KEY_A, true);
    t.hand_back(KEY_A, true);
    t.key(KEY_A, false);
    t.hand_back(KEY_A, false);
    t.key(KEY_LEFTSHIFT, false);
    t.hand_back(KEY_LEFTSHIFT, false);
    assert_eq!(
        t.app.take_seat_events(),
        [
            SeatEvent::Modifiers { depressed: SHIFT },
            SeatEvent::Key {
                key: KEY_A,
                pressed: true
            },
            SeatEvent::Key {
                key: KEY_A,
                pressed: false
            },
            SeatEvent::Modifiers { depressed: 0 },
        ]
    );

    t.key(KEY_LEFTSHIFT, true);
    t.text_input(&[TextInputRequest::Disable, TextInputRequest::Commit]);
    t.deactivated();
    t.key(KEY_LEFTSHIFT, false);
    assert_eq!(
        t.app.take_seat_events(),
        [
            SeatEvent::Modifiers { depressed: SHIFT },
            SeatEvent::Modifiers { depressed: 0 },
        ]
    );
}

/// When a virtual keyboard goes (destroyed, or with its client), the keys it holds are
/// released: the one it handed back and its own, once each.
#[test]
fn a_virtual_keyboard_that_goes_releases_its_keys() {
    let mut t = Typing::new();
    t.key(KEY_A, true);
    t.hand_back(KEY_A, true);
    t.hand_back(KEY_B, true);
    t.im.destroy_virtual_keyboard();
    t.settle();
    let released = t.app_keys();
    assert_eq!(released.len(), 4, "{released:?}");
    assert_eq!(released[..2], [(KEY_A, true), (KEY_B, true)]);
    assert!(released.contains(&(KEY_A, false)) && released.contains(&(KEY_B, false)));
    assert_eq!(t.pressed(), [KEY_A], "the seat's own press of A is held");

    t.key(KEY_A, false);
    assert_eq!(t.app_keys(), [], "its release goes to the grab");
    assert_eq!(t.pressed(), NO_KEYS);

    t.im.create_virtual_keyboard().expect("a virtual keyboard");
    t.im.virtual_keyboard_keymap(&keymap_of("us"))
        .expect("a keymap");
    t.settle();
    t.hand_back(KEY_C, true);
    let stand_in = t.fixture.connect().expect("a client");
    let im = std::mem::replace(&mut t.im, stand_in);
    t.fixture.disconnect(im).expect("disconnected");
    t.fixture.settle(&mut [&mut t.app]).expect("settled");
    assert_eq!(t.app_keys(), [(KEY_C, true), (KEY_C, false)]);
    assert_eq!(t.pressed(), NO_KEYS);
}

/// B4-01: a key of a virtual keyboard held for the policy's answer when the screen unlocks
/// was made on the lock: it goes there before the unlock, and never to the window.
#[test]
fn a_virtual_key_held_across_the_unlock_never_reaches_the_desktop() {
    let mut t = Typing::new();
    let mut locker = t.fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    t.fixture.roundtrip(&mut locker).expect("a roundtrip");
    let surface = locker.lock_surface("fixture-1").expect("a lock surface");
    t.fixture.roundtrip(&mut locker).expect("a roundtrip");
    locker
        .ack_lock_surface_and_attach(surface)
        .expect("a drawn lock surface");
    t.fixture.roundtrip(&mut locker).expect("a roundtrip");
    for id in t.fixture.output_ids() {
        assert!(t.fixture.state_mut().scene_lock(id).is_some(), "locked");
        t.fixture.state_mut().lock_frame_shown(id);
    }
    t.fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    t.settle();
    t.app.take_seat_events();

    let awaited = t.fixture.state_mut().policy.pretend_awaiting();
    t.hand_back(KEY_B, true);
    t.hand_back(KEY_B, false);
    locker.unlock_session().expect("an unlock");
    t.fixture.roundtrip(&mut locker).expect("a roundtrip");
    t.fixture.state_mut().policy.pretend_answered(awaited);
    t.fixture.state_mut().policy_due();
    t.settle();
    t.fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert_eq!(t.app_keys(), []);
    assert_eq!(locker.keys(), [(KEY_B, true), (KEY_B, false)]);
    assert_eq!(t.pressed(), NO_KEYS);
}

/// A key of a virtual keyboard that waited for the policy's answer goes nowhere if the
/// virtual keyboard went meanwhile.
#[test]
fn a_waiting_key_of_a_virtual_keyboard_that_went_goes_nowhere() {
    let mut t = Typing::new();
    let awaited = t.fixture.state_mut().policy.pretend_awaiting();
    t.hand_back(KEY_B, true);
    t.im.destroy_virtual_keyboard();
    t.settle();
    t.fixture.state_mut().policy.pretend_answered(awaited);
    release_held(t.fixture.state_mut());
    t.settle();
    assert_eq!(t.app_keys(), []);
    assert_eq!(t.pressed(), NO_KEYS);
}

/// A key of a virtual keyboard waits behind the held input in its turn, even the key of an
/// emergency combination (whose press on the seat's keyboard goes first).
#[test]
fn a_virtual_key_waits_its_turn_for_the_policys_answer() {
    /// I (evdev): Mod+Ctrl+Shift+I bypasses the input method.
    const KEY_I: u32 = 23;
    let mut t = Typing::new();
    for key in [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT] {
        t.key(key, true);
    }
    t.app.take_seat_events();
    let awaited = t.fixture.state_mut().policy.pretend_awaiting();
    t.hand_back(KEY_I, true);
    assert_eq!(t.app_keys(), [], "it waits");

    t.fixture.state_mut().policy.pretend_answered(awaited);
    release_held(t.fixture.state_mut());
    t.settle();
    assert_eq!(t.app_keys(), [(KEY_I, true)]);
}

/// The protocol: a key before a keymap is an error.
#[test]
fn a_key_before_a_keymap_is_an_error() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut im = input_method_client(&mut fixture);
    im.create_virtual_keyboard().expect("a virtual keyboard");
    im.virtual_key(KEY_A, true).expect("a key");
    assert!(fixture.roundtrip(&mut im).is_err(), "no_keymap");
}

/// Types as fcitx5 does: keys handed back with a repeat, a shifted key the input method
/// swallows (its modifiers copied to the virtual keyboard), a key of the virtual keyboard's
/// own.
fn type_text(t: &mut Typing) {
    for key in [KEY_A, KEY_B, KEY_C] {
        t.key(key, true);
        t.hand_back(key, true);
        t.hand_back(key, false);
        t.hand_back(key, true);
        t.key(key, false);
        t.hand_back(key, false);
    }
    t.key(KEY_LEFTSHIFT, true);
    t.im.virtual_modifiers(SHIFT, 0).expect("modifiers");
    t.key(KEY_A, true);
    t.im.input_method_requests(&[ImRequest::CommitString("ア"), ImRequest::Commit])
        .expect("requests");
    t.key(KEY_A, false);
    t.hand_back(KEY_A, false);
    t.key(KEY_LEFTSHIFT, false);
    t.hand_back(KEY_LEFTSHIFT, false);
    t.im.virtual_modifiers(0, 0).expect("modifiers");
    t.hand_back(KEY_C, true);
    t.hand_back(KEY_C, false);
}

/// m2-plan 2.1 (2) (a): the input method's virtual keyboard sends the clients no keymap:
/// they get one at the start and one for a real change of the seat's, and its grab one at
/// each start and one for the change, however the input method types, repeats, swallows,
/// hands its modifiers over and makes its virtual keyboards again.
#[test]
fn judgement_a_the_input_methods_virtual_keyboard_sends_no_keymap() {
    let mut t = Typing::new();
    let app_keymaps = t.app.keymaps().len();
    assert_eq!(app_keymaps, 1);

    let no_keymap = |events: &[GrabEvent]| {
        events
            .iter()
            .all(|event| !matches!(event, GrabEvent::Keymap(_)))
    };
    for _ in 0..3 {
        type_text(&mut t);
        t.text_input(&[TextInputRequest::Disable, TextInputRequest::Commit]);
        let grabbed = t.deactivated();
        assert!(no_keymap(&grabbed), "a grab gets one at its start only");
        t.text_input(&[TextInputRequest::Enable, TextInputRequest::Commit]);
        t.activated();
    }
    assert_eq!(t.app.keymaps().len(), app_keymaps);
    assert!(no_keymap(&t.im.take_grab_events()));

    t.fixture.state_mut().set_xkb(&jp()).expect("jp");
    t.settle();
    let jp_keymap = t.app.keymaps().last().expect("a keymap").clone();
    assert_eq!(t.app.keymaps().len(), app_keymaps + 1, "the real change");
    assert_eq!(
        t.im.take_grab_events(),
        [GrabEvent::Keymap(jp_keymap.clone())]
    );
    t.im.virtual_keyboard_keymap(&jp_keymap)
        .expect("fcitx5 hands its virtual keyboard the grab's new keymap");
    type_text(&mut t);
    assert!(no_keymap(&t.im.take_grab_events()));

    let mut other = t.fixture.connect().expect("a client");
    // The user stopped typing a second ago: the new window takes the keyboard.
    t.fixture.state_mut().age_activation(TYPING_QUIET);
    t.fixture
        .map_toplevel(&mut other)
        .expect("a mapped toplevel");
    t.fixture
        .settle(&mut [&mut t.app, &mut t.im, &mut other])
        .expect("settled");
    other.take_seat_events();
    t.hand_back(KEY_B, true);
    t.hand_back(KEY_B, false);
    t.fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(
        keys(&other.take_seat_events()),
        [(KEY_B, true), (KEY_B, false)]
    );
    assert_eq!(other.keymaps().len(), 1);
    assert_eq!(t.app.keymaps().len(), app_keymaps + 1);
}

/// m2-plan 2.1 (2) (b): a key pressed and handed back, then the focus moves to another
/// client's window and the input method lets go (fcitx5 destroys its virtual keyboard with
/// the key held): no client and no grab is left with a press, the new window's enter is
/// paired with a release, and Smithay's keyboard holds nothing once the key is up.
#[test]
fn judgement_b_a_press_then_a_focus_change_leaves_no_unpaired_press() {
    let mut t = Typing::new();
    t.key(KEY_A, true);
    t.hand_back(KEY_A, true);
    t.hand_back(KEY_B, true);
    assert_eq!(t.app.keys(), [(KEY_A, true), (KEY_B, true)]);

    let mut other = t.fixture.connect().expect("a client");
    // The user stopped typing a second ago: the new window takes the keyboard.
    t.fixture.state_mut().age_activation(TYPING_QUIET);
    let other_window = t
        .fixture
        .map_toplevel(&mut other)
        .expect("a mapped toplevel");
    t.fixture
        .settle(&mut [&mut t.app, &mut t.im, &mut other])
        .expect("settled");
    assert_eq!(
        other.keyboard_focus(),
        Some(crate::testkit::client::ClientSurface::Toplevel(
            other_window
        ))
    );
    let grabbed = t.deactivated();
    t.key(KEY_A, false);
    t.fixture
        .settle(&mut [&mut t.app, &mut t.im, &mut other])
        .expect("settled");

    assert_eq!(unpaired(t.app.seat_events()), BTreeSet::new());
    assert_eq!(unpaired(other.seat_events()), BTreeSet::new());
    assert_eq!(grab_unpaired(&grabbed), BTreeSet::new());
    assert_eq!(t.im.take_grab_events(), [], "the grab is gone");
    assert_eq!(t.pressed(), NO_KEYS);

    t.fixture.click(10.0, 10.0);
    t.fixture
        .settle(&mut [&mut t.app, &mut t.im, &mut other])
        .expect("settled");
    assert_eq!(
        t.app
            .seat_events()
            .iter()
            .rev()
            .find(|event| matches!(event, SeatEvent::KeyboardEnter { .. })),
        Some(&SeatEvent::KeyboardEnter {
            surface: Some(t.window),
            keys: Vec::new()
        }),
        "the window enters with no key held"
    );
}

/// (b) with an input method that keeps its virtual keyboard: its releases, after the seat's
/// release, go to the window with the keyboard, whose enter listed the keys.
#[test]
fn judgement_b_the_releases_after_a_focus_change_pair_the_new_windows_enter() {
    let mut t = Typing::new();
    t.key(KEY_A, true);
    t.hand_back(KEY_A, true);
    t.hand_back(KEY_B, true);

    let mut other = t.fixture.connect().expect("a client");
    // The user stopped typing a second ago: the new window takes the keyboard.
    t.fixture.state_mut().age_activation(TYPING_QUIET);
    t.fixture
        .map_toplevel(&mut other)
        .expect("a mapped toplevel");
    t.fixture
        .settle(&mut [&mut t.app, &mut t.im, &mut other])
        .expect("settled");
    t.key(KEY_A, false);
    t.hand_back(KEY_A, false);
    t.hand_back(KEY_B, false);
    t.fixture
        .settle(&mut [&mut t.app, &mut t.im, &mut other])
        .expect("settled");

    let events = other.take_seat_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            SeatEvent::KeyboardEnter { keys, .. } if keys.contains(&KEY_A) && keys.contains(&KEY_B)
        )),
        "{events:?}"
    );
    assert_eq!(unpaired(&events), BTreeSet::new());
    assert_eq!(unpaired(t.app.seat_events()), BTreeSet::new());
    assert_eq!(grab_unpaired(&t.im.take_grab_events()), BTreeSet::new());
    assert_eq!(t.pressed(), NO_KEYS);
}

/// m2-plan 2.1 (2) (c): the input method switches its layout by handing its virtual
/// keyboard other keymaps: the clients get no keymap (only the seat's real change), the
/// keys still arrive as the seat's keymap reads them, and one warning says so.
#[test]
fn judgement_c_layout_switches_in_the_input_method_cause_no_keymap_churn() {
    let mut t = Typing::new();
    t.fixture.state_mut().set_xkb(&jp()).expect("jp");
    t.settle();
    let jp_keymap = t.app.keymaps().last().expect("a keymap").clone();
    let app_keymaps = t.app.keymaps().len();
    let grab_start = t.im.take_grab_events();
    assert_eq!(grab_start, [GrabEvent::Keymap(jp_keymap.clone())]);
    let us_keymap = keymap_of("us");
    assert_ne!(us_keymap, jp_keymap);

    let type_with = |t: &mut Typing, keymap: &str| {
        t.im.virtual_keyboard_keymap(keymap).expect("a keymap");
        t.settle();
        t.key(KEY_A, true);
        t.hand_back(KEY_A, true);
        t.key(KEY_A, false);
        t.hand_back(KEY_A, false);
        t.hand_back(KEY_B, true);
        t.hand_back(KEY_B, false);
    };
    let ((), same) = capture(|| type_with(&mut t, &jp_keymap));
    let ((), switched) = capture(|| {
        for keymap in [&us_keymap, &jp_keymap, &us_keymap, &jp_keymap] {
            type_with(&mut t, keymap);
        }
    });

    assert_eq!(t.app.keymaps().len(), app_keymaps);
    assert_eq!(
        t.app_keys(),
        [(KEY_A, true), (KEY_A, false), (KEY_B, true), (KEY_B, false)].repeat(5)
    );
    assert!(
        t.im.take_grab_events()
            .iter()
            .all(|event| !matches!(event, GrabEvent::Keymap(_)))
    );
    assert_eq!(same.lines(KEYMAP_WARNING).len(), 0, "the seat's keymap");
    assert_eq!(switched.lines(KEYMAP_WARNING).len(), 1);
}

/// The input method's objects as the census counts them: text inputs, input methods,
/// keyboard grabs, virtual keyboards and popups.
fn ime_census(fixture: &Fixture) -> [u64; 5] {
    let census = fixture.census();
    [
        IME_TEXT_INPUTS,
        IME_INPUT_METHODS,
        IME_KEYBOARD_GRABS,
        IME_VIRTUAL_KEYBOARDS,
        IME_POPUPS,
    ]
    .map(|key| census.count(key))
}

/// m2-plan 1.1 (the census of the IME) and I7: the census counts the input method's objects
/// while they live, so that a churn that leaks one shows. Each activation's grab and
/// virtual keyboard go at its deactivation, a popup with its role, and the clients' ends
/// take the rest.
#[test]
fn the_census_counts_the_input_methods_objects_while_they_live() {
    let mut t = Typing::new();
    let popup = t.im.create_input_popup((40, 20)).expect("a popup");
    t.settle();
    assert_eq!(ime_census(&t.fixture), [1, 1, 1, 1, 1]);

    t.text_input(&[TextInputRequest::Disable, TextInputRequest::Commit]);
    t.deactivated();
    t.im.destroy_input_popup(popup);
    t.settle();
    assert_eq!(ime_census(&t.fixture), [1, 1, 0, 0, 0]);
    for _ in 0..3 {
        t.text_input(&[TextInputRequest::Enable, TextInputRequest::Commit]);
        t.activated();
        t.text_input(&[TextInputRequest::Disable, TextInputRequest::Commit]);
        t.deactivated();
    }
    assert_eq!(ime_census(&t.fixture), [1, 1, 0, 0, 0]);
    t.text_input(&[TextInputRequest::Enable, TextInputRequest::Commit]);
    t.activated();
    t.im.create_input_popup((40, 20)).expect("a popup");
    t.settle();
    assert_eq!(ime_census(&t.fixture), [1, 1, 1, 1, 1]);

    let Typing {
        mut fixture,
        app,
        im,
        ..
    } = t;
    fixture
        .disconnect(im)
        .expect("the input method's client goes");
    assert_eq!(ime_census(&fixture), [1, 0, 0, 0, 0]);
    fixture.disconnect(app).expect("the window's client goes");
    assert_eq!(ime_census(&fixture), [0; 5]);
}

#[test]
fn remote_keyboard_goes_to_the_grab_once_and_releases_there_on_disconnect() {
    let mut t = Typing::new();
    let mut remote = t.fixture.connect().unwrap();
    remote.start_virtual_keyboard().unwrap();
    remote.virtual_key(KEY_A, true).unwrap();
    t.fixture.roundtrip(&mut remote).unwrap();
    t.settle();
    assert_eq!(grab_keys(&t.im.take_grab_events()), [(KEY_A, true)]);
    assert!(t.app_keys().is_empty());
    t.hand_back(KEY_A, true);
    assert_eq!(t.app_keys(), [(KEY_A, true)]);
    t.fixture.disconnect(remote).unwrap();
    t.settle();
    assert_eq!(grab_keys(&t.im.take_grab_events()), [(KEY_A, false)]);
    t.hand_back(KEY_A, false);
    assert_eq!(t.app_keys(), [(KEY_A, false)]);
    assert_eq!(t.pressed(), NO_KEYS);
}
