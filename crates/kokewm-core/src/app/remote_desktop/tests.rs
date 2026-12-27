// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-042: the remote desktop sessions on the test compositor, asked as the D-Bus face asks
//! (`RemoteRequest`) and over EI (the testkit's client). The keys and buttons reach the
//! window as a user's do, and go up with whoever sent them.

mod virtual_outputs;

use std::time::Duration;

use koke_dbus::Reply;
use koke_dbus::mutter::{
    AxisSource, CastId, CastRequest, CastSource, CursorMode, DeviceKinds, LockKeys, MutterHandle,
    NoticeLog, RemoteId, RemoteInput, RemoteNotice, RemoteRequest,
};
use koke_geom::Point;
use reis::event::{DeviceCapability, EiEvent};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource as WlAxisSource};

use super::CONNECTIONS;
use crate::app::census_keys::{EI_CONNECTIONS, REMOTE_DESKTOPS};
use crate::app::ei_connections::EiConnectionId;
use crate::app::screencast::switchable::{SWITCHABLE, ShareTarget};
use crate::config::KeyboardConfig;
use crate::testkit::client::{SeatEvent, TestClient};
use crate::testkit::ei_client::EiClient;
use crate::testkit::fake_cast_stream::FakeCastStreams;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_A, KEY_B, KEY_C, KEY_CAPSLOCK, KEY_F1, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_P, KEY_R, KEY_TAB,
};

pub(in crate::app) const LONG: Duration = Duration::from_secs(5);
const KEY_F12: u32 = 88;

/// A window with the keyboard and the pointer, and what the faces are told.
pub(in crate::app) struct Desk {
    pub(in crate::app) fixture: Fixture,
    pub(in crate::app) app: TestClient,
    pub(in crate::app) notices: NoticeLog,
}

pub(in crate::app) fn session(n: u64) -> RemoteId {
    RemoteId::from_raw(n)
}

impl Desk {
    pub(in crate::app) fn new() -> Self {
        Self::on(Fixture::new().expect("a fixture"))
    }

    fn on(mut fixture: Fixture) -> Self {
        let (handle, notices) = MutterHandle::recording();
        fixture.state_mut().link_portal(handle);
        let mut app = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        fixture.pointer_at(10.0, 10.0);
        let mut desk = Self {
            fixture,
            app,
            notices,
        };
        desk.events();
        desk
    }

    pub(in crate::app) fn ask(&mut self, request: RemoteRequest) {
        self.fixture.state_mut().remote_desktop(request);
    }

    pub(in crate::app) fn start(&mut self, n: u64) -> LockKeys {
        self.start_sharing(n, Vec::new())
    }

    /// Session `n` starts, with the casts of its screen cast session.
    fn start_sharing(&mut self, n: u64, casts: Vec<CastId>) -> LockKeys {
        let (answer, reply) = Reply::channel();
        self.ask(RemoteRequest::Start(session(n), casts, answer));
        reply.wait_blocking(LONG).expect("started")
    }

    fn input(&mut self, n: u64, input: RemoteInput) {
        self.ask(RemoteRequest::Input(session(n), input));
    }

    fn key(&mut self, n: u64, code: u32, pressed: bool) {
        self.input(n, RemoteInput::Key { code, pressed });
    }

    fn keysym(&mut self, keysym: u32, pressed: bool) {
        self.input(1, RemoteInput::Keysym { keysym, pressed });
    }

    /// The window's events since the last call.
    fn events(&mut self) -> Vec<SeatEvent> {
        self.fixture.roundtrip(&mut self.app).expect("settled");
        self.app.take_seat_events()
    }

    fn keys(&mut self) -> Vec<(u32, bool)> {
        let key = |event| match event {
            SeatEvent::Key { key, pressed } => Some((key, pressed)),
            _ => None,
        };
        self.events().into_iter().filter_map(key).collect()
    }

    /// An EI connection of session `n`, up, its devices offered.
    fn connect(&mut self, n: u64, kinds: DeviceKinds) -> Ei {
        let (answer, reply) = Reply::channel();
        self.ask(RemoteRequest::ConnectToEis(session(n), kinds, answer));
        let socket = reply.wait_blocking(LONG).expect("an EI socket");
        let mut watches = self.fixture.state_mut().take_ei_watches();
        assert_eq!(watches.len(), 1, "watched once");
        let mut ei = Ei {
            id: watches.remove(0).0,
            client: EiClient::sender(socket),
        };
        self.pump(&mut ei);
        ei
    }

    /// Lets both ends of `ei` take in all there is, as the loop does; false once it is over.
    fn pump(&mut self, ei: &mut Ei) -> bool {
        let mut up = true;
        for _ in 0..8 {
            up &= ei.client.pump();
            self.fixture.state_mut().dispatch_ei(ei.id);
            self.fixture.state_mut().refresh_published();
        }
        up
    }
}

struct Ei {
    id: EiConnectionId,
    client: EiClient,
}

/// The session's calls are a keyboard's and a pointer's to the window under them, and a
/// session that was not started, or ended, does nothing.
#[test]
fn a_sessions_input_reaches_the_window() {
    let mut desk = Desk::new();
    desk.key(1, KEY_A, true);
    assert_eq!(desk.keys(), [], "it has not started");

    assert_eq!(desk.start(1), LockKeys::default());
    assert_eq!(desk.fixture.census().count(REMOTE_DESKTOPS), 1);
    desk.key(1, KEY_A, true);
    desk.key(1, KEY_A, true);
    desk.key(1, KEY_A, false);
    assert_eq!(desk.keys(), [(KEY_A, true), (KEY_A, false)]);

    desk.input(1, RemoteInput::Motion { dx: 5.0, dy: 2.5 });
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(15.0, 12.5));
    for pressed in [true, false] {
        let code = BTN_LEFT;
        desk.input(1, RemoteInput::Button { code, pressed });
    }
    let buttons: Vec<_> = desk.events();
    let button = |pressed| SeatEvent::Button {
        button: BTN_LEFT,
        pressed,
    };
    assert!(buttons.contains(&button(true)) && buttons.contains(&button(false)));

    desk.ask(RemoteRequest::Stop(session(1)));
    desk.key(1, KEY_A, true);
    assert_eq!(desk.keys(), []);
    assert_eq!(desk.fixture.census().count(REMOTE_DESKTOPS), 0);
}

/// Nothing a session sends is out of range for the input path: no key past evdev's, no
/// number that is none.
#[test]
fn nonsense_does_nothing() {
    let mut desk = Desk::new();
    desk.start(1);
    let at = desk.fixture.state().pointer_location();
    for code in [0x300, u32::MAX] {
        desk.key(1, code, true);
        let pressed = true;
        desk.input(1, RemoteInput::Button { code, pressed });
    }
    for (dx, dy) in [(f64::NAN, 0.0), (0.0, f64::INFINITY)] {
        desk.input(1, RemoteInput::Motion { dx, dy });
        let source = AxisSource::Finger;
        let finish = false;
        desk.input(
            1,
            RemoteInput::Axis {
                dx,
                dy,
                source,
                finish,
            },
        );
    }
    desk.input(
        1,
        RemoteInput::AxisDiscrete {
            horizontal: false,
            steps: 0,
        },
    );
    assert_eq!(desk.events(), []);
    assert_eq!(desk.fixture.state().pointer_location(), at);
    assert!(!desk.fixture.state().agent_input_busy());
}

/// A wheel's step is 120 and 15 pixels; a finger's scroll ends where it scrolled alone.
#[test]
fn scrolls_come_as_a_wheels_and_a_fingers() {
    let mut desk = Desk::new();
    desk.start(1);
    desk.input(
        1,
        RemoteInput::AxisDiscrete {
            horizontal: false,
            steps: -1,
        },
    );
    let events = desk.events();
    assert!(events.contains(&SeatEvent::AxisSource(WlAxisSource::Wheel)));
    assert!(events.contains(&SeatEvent::Axis {
        horizontal: false,
        value: -15.0
    }));

    let axis = |dy, finish| RemoteInput::Axis {
        dx: 0.0,
        dy,
        source: AxisSource::Finger,
        finish,
    };
    desk.input(1, axis(4.0, false));
    desk.input(1, axis(0.0, true));
    let events = desk.events();
    assert!(events.contains(&SeatEvent::AxisSource(WlAxisSource::Finger)));
    assert!(events.contains(&SeatEvent::AxisStop(Axis::VerticalScroll)));
    assert!(!events.contains(&SeatEvent::AxisStop(Axis::HorizontalScroll)));

    // A scroll its session did not end stops with it.
    desk.input(1, axis(4.0, false));
    desk.events();
    desk.ask(RemoteRequest::Stop(session(1)));
    let events = desk.events();
    assert!(events.contains(&SeatEvent::AxisStop(Axis::VerticalScroll)));
}

/// No turn of a wheel is too much for a client of the older `wl_pointer`, whose steps
/// Smithay adds up.
#[test]
fn an_absurd_scroll_is_only_a_long_one() {
    let mut desk = Desk::new();
    desk.start(1);
    for steps in [1, i32::MAX, i32::MAX, -1, i32::MIN, i32::MIN] {
        for horizontal in [false, true] {
            desk.input(1, RemoteInput::AxisDiscrete { horizontal, steps });
        }
    }
    assert!(!desk.events().is_empty());
    desk.key(1, KEY_A, true);
    assert_eq!(desk.keys(), [(KEY_A, true)]);
}

/// A window an agent acts on takes no session's input, as it takes no other program's; the
/// agent gets it once no session holds a key.
#[test]
fn an_agents_window_is_not_a_sessions() {
    use crate::app::agent::{Decision, Scope};

    let mut desk = Desk::new();
    desk.start(1);
    desk.key(1, KEY_A, true);
    assert_eq!(desk.keys(), [(KEY_A, true)]);
    let output = desk.fixture.output_id();
    let window = desk.fixture.state().windows().focus().unwrap();
    let state = desk.fixture.state_mut();
    let peer = state.agent_connect(80).unwrap();
    state.agent_propose(peer, Scope::Window(window)).unwrap();
    assert!(!state.agent_panels(output).is_empty());
    let frame = crate::output::FrameId(1);
    state.agent_submitted(output, frame);
    state.agent_shown(output, frame);
    state.agent_decide(state.agent_revision(), Decision::Allow);
    assert!(!state.agent_blocked(window), "the session holds a key");
    desk.key(1, KEY_A, false);
    let state = desk.fixture.state_mut();
    state.agent_decide(state.agent_revision(), Decision::Allow);
    assert!(state.agent_blocked(window));
    desk.events();

    desk.key(1, KEY_B, true);
    desk.key(1, KEY_B, false);
    let (code, pressed) = (BTN_LEFT, true);
    desk.input(1, RemoteInput::Button { code, pressed });
    let events = desk.events();
    let acts = |event: &SeatEvent| match event {
        SeatEvent::Key { pressed, .. } | SeatEvent::Button { pressed, .. } => *pressed,
        _ => false,
    };
    assert!(!events.iter().any(acts), "{events:?}");
}

/// A keysym is the key that types it under the modifiers held; text no key types then is
/// typed as it is, and a shortcut's letter is its key.
#[test]
fn a_keysym_is_the_key_that_types_it() {
    const A: u32 = 0x61;
    const CAPITAL_A: u32 = 0x41;
    const SHIFT_L: u32 = 0xffe1;
    const CONTROL_L: u32 = 0xffe3;
    const HIRAGANA_A: u32 = 0x0100_3042;
    /// `a`, by its Unicode keysym.
    const UNICODE_A: u32 = 0x0100_0061;
    let mut desk = Desk::new();
    desk.start(1);
    let keymaps = desk.app.keymaps().len();

    for keysym in [A, UNICODE_A] {
        desk.keysym(keysym, true);
        desk.keysym(keysym, false);
        assert_eq!(desk.keys(), [(KEY_A, true), (KEY_A, false)]);
    }

    // Shift goes up first: the release is still the key's.
    desk.keysym(SHIFT_L, true);
    desk.keysym(CAPITAL_A, true);
    desk.keysym(SHIFT_L, false);
    desk.keysym(CAPITAL_A, false);
    assert_eq!(
        desk.keys(),
        [
            (KEY_LEFTSHIFT, true),
            (KEY_A, true),
            (KEY_LEFTSHIFT, false),
            (KEY_A, false)
        ]
    );
    // With Control held, a capital is a shortcut's key, not text.
    desk.keysym(CONTROL_L, true);
    desk.keysym(0x63, true);
    desk.keysym(0x63, false);
    desk.keysym(CONTROL_L, false);
    assert_eq!(
        desk.keys(),
        [
            (KEY_LEFTCTRL, true),
            (KEY_C, true),
            (KEY_C, false),
            (KEY_LEFTCTRL, false)
        ]
    );
    assert_eq!(desk.app.keymaps().len(), keymaps, "the seat's keys alone");

    for keysym in [CAPITAL_A, HIRAGANA_A] {
        let before = desk.app.keymaps().len();
        desk.keysym(keysym, true);
        desk.keysym(keysym, false);
        assert_eq!(desk.keys().len(), 2, "typed at the press");
        assert_eq!(desk.app.keymaps().len(), before + 2, "its own, the seat's");
    }
    assert!(!desk.fixture.state().agent_input_busy(), "nothing is held");
}

/// A client may name a key by what it types at its release, or as it repeats: the modifiers
/// changed since the press.
#[test]
fn a_keysyms_key_goes_up_whatever_it_types_by_then() {
    const A: u32 = 0x61;
    const CAPITAL_A: u32 = 0x41;
    const SHIFT_L: u32 = 0xffe1;
    const TAB: u32 = 0xff09;
    const ISO_LEFT_TAB: u32 = 0xfe20;
    const HIRAGANA_A: u32 = 0x0100_3042;
    let mut desk = Desk::new();
    desk.start(1);
    for (first, second, key) in [(CAPITAL_A, A, KEY_A), (ISO_LEFT_TAB, TAB, KEY_TAB)] {
        for repeats in [false, true] {
            desk.keysym(SHIFT_L, true);
            desk.keysym(first, true);
            desk.keysym(SHIFT_L, false);
            if repeats {
                desk.keysym(second, true);
            }
            desk.keysym(second, false);
            assert_eq!(
                desk.keys(),
                [
                    (KEY_LEFTSHIFT, true),
                    (key, true),
                    (KEY_LEFTSHIFT, false),
                    (key, false)
                ]
            );
        }
    }
    desk.keysym(A, true);
    desk.keysym(SHIFT_L, true);
    desk.keysym(CAPITAL_A, false);
    desk.keysym(SHIFT_L, false);
    assert_eq!(
        desk.keys(),
        [
            (KEY_A, true),
            (KEY_LEFTSHIFT, true),
            (KEY_A, false),
            (KEY_LEFTSHIFT, false)
        ]
    );
    // Text that is typed at its press is not held until a release that may never match.
    for n in 0..70 {
        desk.keysym(HIRAGANA_A + n, true);
    }
    desk.events();
    assert!(!desk.fixture.state().agent_input_busy());
    desk.keysym(A, true);
    assert_eq!(desk.keys(), [(KEY_A, true)]);
}

/// Only the key that is meant goes up with a keysym no press had: not one that types it too.
#[test]
fn a_keysyms_release_takes_no_other_key_with_it() {
    const KEY_1: u32 = 2;
    const ONE: u32 = 0x31;
    const EXCLAMATION: u32 = 0x21;
    const R: u32 = 0x72;
    const P: u32 = 0x70;
    const CAPITAL_P: u32 = 0x50;
    const SHIFT_L: u32 = 0xffe1;
    let mut desk = Desk::new();
    desk.start(1);
    // Without Shift, `!` is typed as text.
    desk.keysym(ONE, true);
    desk.keysym(EXCLAMATION, true);
    desk.events();
    desk.keysym(EXCLAMATION, false);
    assert_eq!(desk.keys(), []);
    desk.keysym(ONE, false);
    assert_eq!(desk.keys(), [(KEY_1, false)]);

    // Dvorak's `p` is on the key of `r`.
    let keyboard = KeyboardConfig {
        layout: "us,us".into(),
        variant: ",dvorak".into(),
        ..KeyboardConfig::default()
    };
    desk.fixture.state_mut().set_xkb(&keyboard).unwrap();
    for (keysym, pressed) in [
        (R, true),
        (SHIFT_L, true),
        (CAPITAL_P, true),
        (SHIFT_L, false),
    ] {
        desk.keysym(keysym, pressed);
    }
    desk.events();
    desk.keysym(P, false);
    assert_eq!(desk.keys(), [(KEY_P, false)]);
    desk.keysym(R, false);
    assert_eq!(desk.keys(), [(KEY_R, false)]);
}

/// Whatever a client calls its keys, none stays down once each press has had its release: its
/// layout may be another one than the seat's.
#[test]
fn no_keysyms_key_stays_down_after_its_release() {
    const KEY_2: u32 = 3;
    const KEY_7: u32 = 8;
    const KEY_APOSTROPHE: u32 = 40;
    const QUOTE: u32 = 0x22;
    const AMPERSAND: u32 = 0x26;
    const TWO: u32 = 0x32;
    const SIX: u32 = 0x36;
    const HIRAGANA_A: u32 = 0x0100_3042;
    const HIRAGANA_I: u32 = 0x0100_3044;
    const SHIFT_L: u32 = 0xffe1;
    const ALT_L: u32 = 0xffe9;
    let mut desk = Desk::new();
    desk.start(1);
    // On a Japanese keyboard `"` is on the key of 2, and `&` on that of 6.
    for (keysym, pressed) in [
        (SHIFT_L, true),
        (QUOTE, true),
        (AMPERSAND, true),
        (SHIFT_L, false),
    ] {
        desk.keysym(keysym, pressed);
    }
    desk.events();
    // Clients let go of modifiers they have not pressed.
    desk.keysym(ALT_L, false);
    assert_eq!(desk.keys(), []);
    desk.keysym(SIX, false);
    desk.keysym(TWO, false);
    let up = desk.keys();
    assert_eq!(up, [(KEY_APOSTROPHE, false), (KEY_7, false)]);

    // This may be the text's release or the key's: the key does not wait for another.
    desk.keysym(HIRAGANA_A, true);
    desk.events();
    desk.keysym(TWO, true);
    desk.keysym(HIRAGANA_I, false);
    desk.keysym(TWO, false);
    assert_eq!(desk.keys(), [(KEY_2, true), (KEY_2, false)]);
}

/// A sender that holds as many keys as it may can still repeat them, and let go of them.
#[test]
fn a_key_repeats_among_as_many_as_there_may_be() {
    const A: u32 = 0x61;
    const CAPITAL_A: u32 = 0x41;
    const CAPITAL_B: u32 = 0x42;
    const SHIFT_L: u32 = 0xffe1;
    let mut desk = Desk::new();
    desk.start(1);
    desk.keysym(A, true);
    desk.keysym(SHIFT_L, true);
    for code in 0x200..0x23e {
        desk.key(1, code, true);
    }
    desk.events();
    desk.keysym(CAPITAL_B, true);
    desk.keysym(CAPITAL_B, false);
    assert_eq!(desk.keys(), [], "one too many");
    desk.keysym(CAPITAL_A, true);
    desk.keysym(CAPITAL_A, false);
    assert_eq!(desk.keys(), [(KEY_A, false)]);
}

/// What a session holds goes up with it, and only that: the user's own keys and the other
/// sessions' stay down.
#[test]
fn a_stopped_session_lets_go_of_its_own_alone() {
    let mut desk = Desk::new();
    desk.start(1);
    desk.start(2);
    desk.fixture.key(KEY_A, true);
    desk.key(1, KEY_A, true);
    desk.key(1, KEY_B, true);
    desk.key(2, KEY_C, true);
    let (code, pressed) = (BTN_LEFT, true);
    desk.input(1, RemoteInput::Button { code, pressed });
    desk.events();

    desk.ask(RemoteRequest::Stop(session(1)));
    let events = desk.events();
    let up = |key| SeatEvent::Key {
        key,
        pressed: false,
    };
    assert!(events.contains(&up(KEY_B)));
    assert!(!events.contains(&up(KEY_A)) && !events.contains(&up(KEY_C)));
    assert!(events.contains(&SeatEvent::Button {
        button: BTN_LEFT,
        pressed: false
    }));

    desk.fixture.key(KEY_A, false);
    desk.ask(RemoteRequest::Stop(session(2)));
    assert_eq!(desk.keys(), [(KEY_A, false), (KEY_C, false)]);
    assert!(!desk.fixture.state().agent_input_busy());
}

/// A press that waits for the policy when its session ends goes nowhere.
#[test]
fn a_press_that_waits_goes_with_its_session() {
    let mut desk = Desk::new();
    desk.start(1);
    let awaited = desk.fixture.state_mut().policy.pretend_awaiting();
    desk.key(1, KEY_B, true);
    let (code, pressed) = (BTN_LEFT, true);
    desk.input(1, RemoteInput::Button { code, pressed });
    desk.ask(RemoteRequest::Stop(session(1)));
    desk.fixture.state_mut().policy.pretend_answered(awaited);
    crate::app::input::release_held(desk.fixture.state_mut());
    assert_eq!(desk.keys(), []);
    assert!(desk.fixture.state().input.buttons().is_empty());
}

/// Emergency combinations are the physical keyboard's alone, and a session's keys on the
/// lock go to the lock: none is held into the desktop.
#[test]
fn the_lock_and_the_emergency_keys_are_not_a_sessions() {
    let mut desk = Desk::new();
    let mut locker = desk.fixture.connect().unwrap();
    desk.start(1);
    desk.key(1, KEY_A, true);
    assert_eq!(desk.keys(), [(KEY_A, true)]);

    locker.lock_session().unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    let surface = locker.lock_surface("fixture-1").unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    locker.ack_lock_surface_and_attach(surface).unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    let output = desk.fixture.output_id();
    assert!(desk.fixture.state_mut().scene_lock(output).is_some());
    desk.fixture.state_mut().lock_frame_shown(output);
    desk.fixture.roundtrip(&mut locker).unwrap();
    assert!(locker.is_locked());
    assert!(desk.fixture.state().seat.keyboard.pressed_keys().is_empty());
    assert!(desk.keys().iter().all(|&(_, pressed)| !pressed));

    // The release of what was pressed before is not the lock's; what is typed now is.
    let held = [KEY_LEFTCTRL, KEY_LEFTALT, KEY_F1];
    desk.key(1, KEY_A, false);
    desk.key(1, KEY_B, true);
    desk.key(1, KEY_B, false);
    for code in held {
        desk.key(1, code, true);
    }
    desk.fixture.roundtrip(&mut locker).unwrap();
    let typed = [(KEY_B, true), (KEY_B, false)];
    assert_eq!(locker.keys()[..2], typed);
    assert!(!locker.keys().contains(&(KEY_A, false)));
    assert!(desk.fixture.backend().vt_switches.is_empty());

    locker.unlock_session().unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    assert!(!desk.fixture.state().session_locked());
    assert!(desk.fixture.state().seat.keyboard.pressed_keys().is_empty());
    for code in held {
        desk.key(1, code, false);
    }
    assert_eq!(desk.keys(), [], "nothing of the lock's reaches the window");
}

/// On the lock, a session's EI input is the lock's, and the user takes the control back there
/// too.
#[test]
fn the_user_takes_the_desktop_back_on_the_lock() {
    let mut desk = Desk::new();
    desk.start(1);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    ei.client.start(DeviceCapability::Keyboard);
    let mut locker = desk.fixture.connect().unwrap();
    locker.lock_session().unwrap();
    let surface = locker.lock_surface("fixture-1").unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    locker.ack_lock_surface_and_attach(surface).unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    let output = desk.fixture.output_id();
    assert!(desk.fixture.state_mut().scene_lock(output).is_some());
    desk.fixture.state_mut().lock_frame_shown(output);
    desk.fixture.roundtrip(&mut locker).unwrap();
    assert!(locker.is_locked());
    ei.client.key(KEY_B, true);
    assert!(desk.pump(&mut ei));
    desk.fixture.roundtrip(&mut locker).unwrap();
    assert_eq!(locker.keys(), [(KEY_B, true)]);

    desk.fixture
        .key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_F12]);
    assert!(!desk.fixture.state().remotely_controlled());
    assert!(!desk.pump(&mut ei), "the socket is closed");
    desk.fixture.roundtrip(&mut locker).unwrap();
    assert!(locker.keys().contains(&(KEY_B, false)));
    assert!(desk.fixture.state().session_locked());
    assert_eq!(desk.keys(), []);
}

const SHARING: &str = r#"
[bindings]
"Mod+F1" = "share-focused-window"
"Mod+F2" = { action = "share-focused-output", repeat = true }
"Mod+F3" = "share-nothing"
"Mod+F4" = "send-to-virtual-output"
"Mod+F5" = "pointer-to-virtual-output"
"#;

/// What shows others more is the user's own keys' alone to do (ADR-051): a session's key does
/// none of it, nor does the user's with a session's modifier; neither reaches the window. A
/// session may end the share.
#[test]
fn a_session_shows_nobody_more_by_a_key() {
    let [key_f2, key_f3, key_f4, key_f5] = [60, 61, 62, 63];
    let mut desk = Desk::new();
    let config = crate::config::parse(SHARING).expect("a configuration");
    let state = desk.fixture.state_mut();
    state.use_config(config);
    state.serve_casts(Box::new(FakeCastStreams::default()));
    let (answer, _reply) = Reply::channel();
    let share = CastRequest {
        id: CastId::from_raw(7),
        source: CastSource::Window { id: SWITCHABLE },
        cursor: CursorMode::Hidden,
    };
    state.start_cast(share, answer);
    let mode = crate::app::virtual_outputs::mode(1280, 720, 60).expect("a mode");
    state.want_virtual_output(mode).expect("room");
    let window = state.windows().focus().expect("a window");
    let made = desk.fixture.follow_virtual_outputs()[0];
    desk.start(1);
    let now = |desk: &Desk| {
        let state = desk.fixture.state();
        let on = state.windows().output_of(window);
        (state.switchable_shares(), on, state.pointer_output())
    };
    let before = now(&desk);
    assert_eq!(before.0, [ShareTarget::Nothing]);
    let press = |desk: &mut Desk, by_session: bool, code: u32, pressed: bool| {
        if by_session {
            desk.key(1, code, pressed);
        } else {
            desk.fixture.key(code, pressed);
        }
    };
    for (modifier, key) in [(true, true), (true, false), (false, true)] {
        for code in [KEY_F1, key_f2, key_f4, key_f5] {
            press(&mut desk, modifier, KEY_LEFTMETA, true);
            press(&mut desk, key, code, true);
            assert_eq!(now(&desk), before, "{code}: {modifier}, {key}");
            press(&mut desk, key, code, false);
            press(&mut desk, modifier, KEY_LEFTMETA, false);
            let keys = desk.keys();
            assert!(keys.iter().all(|(k, _)| *k != code), "{code}: {keys:?}");
        }
    }

    desk.fixture.key_combo(&[KEY_LEFTMETA, KEY_F1]);
    assert_eq!(now(&desk).0, [ShareTarget::Window(window)]);
    for (code, pressed) in [(KEY_LEFTMETA, true), (key_f3, true), (key_f3, false)] {
        desk.key(1, code, pressed);
    }
    assert_eq!(now(&desk).0, [ShareTarget::Nothing], "ended");
    // A session that holds the modifier too does not keep the user from it.
    desk.fixture.key_combo(&[KEY_LEFTMETA, key_f4]);
    assert_eq!(now(&desk).1, Some(made));
    desk.fixture.key_combo(&[KEY_LEFTMETA, key_f5]);
    assert_eq!(now(&desk).2, Some(made));
}

/// Mod+Shift+F12 on the user's own keyboard ends every session, whatever it holds; a
/// session's own never does. The face is told, and the window sees no F12.
#[test]
fn the_user_takes_the_desktop_back() {
    let mut desk = Desk::new();
    desk.start(1);
    desk.start(2);
    let chord = [KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_F12];
    for code in chord {
        desk.key(1, code, true);
    }
    for code in chord {
        desk.key(1, code, false);
    }
    assert!(desk.fixture.state().remotely_controlled());
    desk.key(2, KEY_B, true);
    desk.events();

    desk.fixture.key_combo(&chord);
    assert!(!desk.fixture.state().remotely_controlled());
    let closed = |n| RemoteNotice::Closed(session(n));
    assert_eq!(desk.notices.remotes(), [closed(1), closed(2)]);
    let keys = desk.keys();
    assert!(keys.contains(&(KEY_B, false)), "{keys:?}");
    assert!(keys.iter().all(|&(key, _)| key != KEY_F12), "{keys:?}");
    assert!(!desk.fixture.state().agent_input_busy());

    desk.fixture.key_combo(&chord);
    assert!(desk.keys().contains(&(KEY_F12, true)), "the user's again");
}

/// The lock keys are told at the start and as they change.
#[test]
fn a_session_hears_of_the_lock_keys() {
    let mut desk = Desk::new();
    desk.start(1);
    desk.notices.remotes();
    desk.key(1, KEY_CAPSLOCK, true);
    desk.key(1, KEY_CAPSLOCK, false);
    desk.events();
    let caps = LockKeys {
        caps: true,
        num: false,
    };
    assert_eq!(desk.notices.remotes(), [RemoteNotice::LockKeys(caps)]);
    assert_eq!(desk.start(2), caps);
}

/// An absolute motion is in what its cast shows: an output's logical pixels, or a window's.
#[test]
fn an_absolute_motion_is_in_its_casts_picture() {
    let mut desk = Desk::on(Fixture::two_outputs().unwrap());
    let streams = FakeCastStreams::default();
    let state = desk.fixture.state_mut();
    state.serve_casts(Box::new(streams));
    let window = state.portal_windows()[0].id;
    let mut replies = Vec::new();
    for (id, source) in [
        crate::app::portal::recorded(&state.outputs, "fixture-2"),
        CastSource::Window { id: window },
    ]
    .into_iter()
    .enumerate()
    {
        let (answer, reply) = Reply::channel();
        let request = CastRequest {
            id: CastId::from_raw(id as u64),
            source,
            cursor: CursorMode::Hidden,
        };
        state.start_cast(request, answer);
        replies.push(reply);
    }
    desk.start(1);
    let ids = desk.fixture.output_ids();
    let second = desk.fixture.state().output_frame(ids[1]).unwrap();
    let corner = second.logical_rect().to_f64();
    let to = |cast, x, y| RemoteInput::MotionAbsolute {
        cast: CastId::from_raw(cast),
        x,
        y,
    };
    desk.input(1, to(0, 30.0, 40.0));
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(corner.left() + 30.0, corner.top() + 40.0));

    // Past the edge of what it shows: the edge, not the output beside it.
    desk.input(1, to(0, -500.0, 40.0));
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(corner.left(), corner.top() + 40.0));

    let id = desk.fixture.state().windows().focus().unwrap();
    let shown = desk.fixture.state().share_rect(id).unwrap();
    desk.input(1, to(1, 3.0, 4.0));
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(shown.left() + 3.0, shown.top() + 4.0));

    desk.input(1, to(9, 60.0, 60.0));
    assert_eq!(desk.fixture.state().pointer_location(), at, "no such cast");
}

/// Over EI: a pointer and a keyboard for the desktop, whose input reaches the window, and
/// goes up when the client goes.
#[test]
fn an_ei_clients_input_reaches_the_window_and_goes_with_it() {
    let mut desk = Desk::new();
    desk.start(1);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    assert_eq!(desk.fixture.census().count(EI_CONNECTIONS), 1);
    let absolute = ei.client.device(DeviceCapability::PointerAbsolute).unwrap();
    let region = &absolute.regions()[0];
    assert_eq!(region.mapping_id.as_deref(), Some("fixture-1"));

    ei.client.start(DeviceCapability::PointerAbsolute);
    ei.client.start(DeviceCapability::Keyboard);
    ei.client.motion_absolute(20.0, 21.0);
    ei.client.key(KEY_A, true);
    ei.client
        .button(DeviceCapability::PointerAbsolute, BTN_LEFT, true);
    desk.pump(&mut ei);
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(20.0, 21.0));
    assert_eq!(desk.keys(), [(KEY_A, true)]);
    assert_eq!(desk.fixture.state().input.buttons(), [BTN_LEFT]);

    // A key it pressed and let go right before it left counts too.
    ei.client.key(KEY_B, true);
    ei.client.key(KEY_B, false);
    ei.client.leave();
    let Ei { id, .. } = ei;
    assert!(!desk.fixture.state_mut().dispatch_ei(id), "it is over");
    assert_eq!(desk.keys(), [(KEY_B, true), (KEY_B, false), (KEY_A, false)]);
    assert!(desk.fixture.state().input.buttons().is_empty());
    assert_eq!(desk.fixture.census().count(EI_CONNECTIONS), 0);
    // Its program can make no other connection through the portal: the session ends with it.
    assert!(!desk.fixture.state().remotely_controlled());
    assert_eq!(desk.notices.remotes(), [RemoteNotice::Closed(session(1))]);
}

/// A connection whose caller waited no more is none: the session goes on, and may have
/// another.
#[test]
fn a_connection_nobody_waits_for_is_none() {
    let mut desk = Desk::new();
    desk.start(1);
    let (answer, reply) = Reply::channel();
    drop(reply);
    let kinds = DeviceKinds::ALL;
    desk.ask(RemoteRequest::ConnectToEis(session(1), kinds, answer));
    assert_eq!(desk.fixture.census().count(EI_CONNECTIONS), 0);
    for (id, _) in desk.fixture.state_mut().take_ei_watches() {
        assert!(!desk.fixture.state_mut().dispatch_ei(id));
    }
    assert!(desk.fixture.state().remotely_controlled());
    desk.connect(1, kinds);
    assert_eq!(desk.notices.remotes(), []);
}

/// The loop tries the full socket of a client again by itself: the client may only wait for
/// the rest.
#[test]
fn a_client_that_was_behind_is_sent_the_rest() {
    let mut desk = Desk::new();
    desk.start(1);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    assert_eq!(desk.fixture.state().input_deadline(), None);
    for _ in 0..1000 {
        ei.client.ask_again(400);
        assert!(desk.fixture.state_mut().dispatch_ei(ei.id));
        desk.fixture.state_mut().refresh_published();
        if desk.fixture.state().ei_deadline().is_some() {
            break;
        }
    }
    let due = desk.fixture.state().input_deadline();
    assert!(due.is_some(), "its socket is full");
    ei.client.sync();
    assert!(desk.pump(&mut ei));
    assert_eq!(ei.client.answers().len(), 1);
    assert_eq!(desk.fixture.state().input_deadline(), None);
}

/// A connection the loop cannot watch is as one whose client went.
#[test]
fn a_connection_that_is_not_watched_ends_its_session() {
    let mut desk = Desk::new();
    desk.start(1);
    desk.start(2);
    let mut ei = desk.connect(2, DeviceKinds::ALL);
    desk.fixture.state_mut().lose_ei(ei.id);
    assert_eq!(desk.notices.remotes(), [RemoteNotice::Closed(session(2))]);
    assert!(desk.fixture.state().remotely_controlled(), "session 1");
    assert!(!desk.pump(&mut ei), "the socket is closed");
}

/// The end of a session ends its EI connections, and what they hold.
#[test]
fn a_sessions_end_closes_its_ei_connections() {
    let mut desk = Desk::new();
    desk.start(1);
    desk.start(2);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    let mut other = desk.connect(2, DeviceKinds::ALL);
    ei.client.start(DeviceCapability::Keyboard);
    ei.client.key(KEY_A, true);
    desk.pump(&mut ei);
    assert_eq!(desk.keys(), [(KEY_A, true)]);
    desk.ask(RemoteRequest::Stop(session(1)));
    assert_eq!(desk.keys(), [(KEY_A, false)]);
    assert!(!desk.pump(&mut ei), "the socket is closed");
    assert!(desk.pump(&mut other), "the other session's is not");
}

/// A session gets the devices it was allowed, and no socket past its bound.
#[test]
fn a_session_gets_the_devices_it_may_use() {
    let mut desk = Desk::new();
    desk.start(1);
    let keyboard = DeviceKinds {
        keyboard: true,
        pointer: false,
    };
    let mut ei = vec![desk.connect(1, keyboard)];
    assert!(ei[0].client.device(DeviceCapability::Keyboard).is_some());
    assert_eq!(ei[0].client.devices().len(), 1);
    for _ in 1..CONNECTIONS {
        ei.push(desk.connect(1, DeviceKinds::ALL));
    }
    for id in [1, 7] {
        let (answer, reply) = Reply::channel();
        desk.ask(RemoteRequest::ConnectToEis(
            session(id),
            DeviceKinds::ALL,
            answer,
        ));
        assert!(reply.wait_blocking(LONG).is_err(), "session {id}");
    }
}

/// The devices follow the desktop: the modifiers whoever pressed them, and the outputs'
/// layout.
#[test]
fn the_ei_devices_follow_the_desktop() {
    let mut desk = Desk::new();
    desk.start(1);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    ei.client.take_events();
    desk.fixture.key(KEY_LEFTSHIFT, true);
    desk.pump(&mut ei);
    let events = ei.client.take_events();
    let modifiers = events.iter().find_map(|event| match event {
        EiEvent::KeyboardModifiers(m) => Some(m.depressed),
        _ => None,
    });
    assert_eq!(modifiers, Some(1), "{events:?}");
    desk.fixture.key(KEY_LEFTSHIFT, false);

    let id = desk.fixture.output_id();
    let frame = desk.fixture.state().output_frame(id).unwrap();
    let turned = koke_geom::OutputFrame::new(
        frame.origin(),
        frame.mode_size(),
        frame.scale(),
        koke_geom::Transform::_90,
    )
    .unwrap();
    desk.fixture.change_output(turned);
    desk.pump(&mut ei);
    let absolute = ei.client.device(DeviceCapability::PointerAbsolute).unwrap();
    let region = &absolute.regions()[0];
    let area = turned.logical_rect();
    assert_eq!(
        (region.width, region.height),
        (area.width() as u32, area.height() as u32)
    );
}

/// The badge tells of the control in a color of its own, also when the captures' badge is
/// turned off.
#[test]
fn a_badge_shows_who_acts() {
    use crate::config::IndicatorStyle;

    let mut desk = Desk::new();
    let mut config = desk.fixture.state().config().clone();
    config.capture.indicator = IndicatorStyle::None;
    desk.fixture.state_mut().use_config(config);
    let badge = |desk: &mut Desk| {
        drop(desk.fixture.state_mut().take_redraw());
        let id = desk.fixture.output_id();
        desk.fixture.state_mut().scene_for(id).indicator
    };
    assert!(badge(&mut desk).is_none());
    desk.start(1);
    let shown = badge(&mut desk).expect("a badge");
    assert_ne!(shown.color.r(), shown.color.g());
    assert!(shown.color.g() > 0.3, "amber, not the captures' red");
    desk.ask(RemoteRequest::Stop(session(1)));
    assert!(badge(&mut desk).is_none());
}
