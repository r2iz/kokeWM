// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes against the headless fixture (m4-plan N5's L2), on the product path
//! (O4's stage 3: the default package's declared modes, `product_tests::product`): who has the
//! keyboard, the pointer and the text inputs while a mode is open, what closes it, and what
//! ends it at once (the lock, the VT, its output, the device). The mode is the default
//! package's switcher (it closes at once; today's tests opened a cube with no contents of its
//! own), and its fast switcher; the expo's and the switcher's own are in `expo_tests` and
//! `switcher_tests`. Known differences held here: the declared switcher is Opening while it
//! fades in (S3, the phase's name only); with config.toml binding the fast switcher to other
//! keys, Escape steps instead of closing it (F1).

use koke_policy::contract::OverviewModeId;

use super::open::Opening;
use super::product_tests::{FAST_SWITCHER, SWITCHER, product};
use super::{End, Mode, Phase};
use crate::app::census_keys::DRAGS;
use crate::app::focus::FocusTarget;
use crate::app::ime::InputMethodSink;
use crate::ime::relay::{InputMethodEvent, InputMethodId};
use crate::input::binding::{BindingSpec, ModKey};
use crate::testkit::client::{
    ClientSurface, ClientToplevel, SeatEvent, SourceEvent, TestClient, TextInputEvent,
    TextInputRequest,
};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_A, KEY_E, KEY_ESC, KEY_LEFTMETA};

/// An input method that takes whatever it is sent.
struct AnyInputMethod;

impl InputMethodSink for AnyInputMethod {
    fn send(&self, _: &InputMethodEvent) {}
}

/// A fixture with a client's window, focused, with its text input enabled for a live
/// input method.
fn typing() -> (
    Fixture,
    TestClient,
    ClientToplevel,
    crate::testkit::client::ClientTextInput,
) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    product(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture
        .state_mut()
        .input_method_created(InputMethodId(1), Box::new(AnyInputMethod));
    let ti = client.text_input().expect("a text input");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .text_input_requests(ti, &[TextInputRequest::Enable, TextInputRequest::Commit])
        .expect("requests");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_text_input_events(ti);
    client.take_seat_events();
    (fixture, client, toplevel, ti)
}

fn keyboard(events: &[SeatEvent]) -> Vec<SeatEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::KeyboardEnter { .. }
                    | SeatEvent::KeyboardLeave { .. }
                    | SeatEvent::Key { .. }
            )
        })
        .cloned()
        .collect()
}

/// Opens the default package's `mode` on the fixture's output, set off by the binding
/// `toggle` (which closes it when pressed again).
fn open(fixture: &mut Fixture, mode: Mode, toggle: Option<&str>) {
    let output = fixture.output_id();
    open_on(fixture, mode, output, toggle);
}

fn open_on(
    fixture: &mut Fixture,
    mode: Mode,
    output: crate::input::OutputId,
    toggle: Option<&str>,
) {
    let toggle = toggle.map(|s| BindingSpec::parse(s, ModKey::Super).expect("a binding"));
    let Mode::Declared(id) = mode else {
        panic!("a declared mode: {mode:?}");
    };
    let opening = Opening {
        toggle,
        ..Opening::default()
    };
    fixture
        .state_mut()
        .open_declared_mode(OverviewModeId(id), output, opening);
}

/// While a mode is open, the keyboard leaves the client and so do its text inputs (no
/// input method's candidates show), and no key reaches it; once the mode closed, the
/// keyboard and the text input enter the window again.
#[test]
fn a_mode_takes_the_keyboard_and_the_text_inputs_from_the_clients() {
    let (mut fixture, mut client, toplevel, ti) = typing();
    open(&mut fixture, SWITCHER, None);
    assert!(fixture.state().overview_owns_keyboard());
    // S3: the declared switcher is Opening while it fades in (today's mode was Active).
    assert_eq!(fixture.state().overview_phase(), Phase::Opening);
    assert_eq!(fixture.state().keyboard_owner(), None);
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [SeatEvent::KeyboardLeave {
            surface: Some(toplevel)
        }]
    );
    assert_eq!(
        client.take_text_input_events(ti),
        [TextInputEvent::Leave(Some(ClientSurface::Toplevel(
            toplevel
        )))]
    );

    fixture.key_combo(&[KEY_ESC]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert!(matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Window(_))
    ));
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [SeatEvent::KeyboardEnter {
            surface: Some(toplevel),
            keys: vec![]
        }]
    );
    assert_eq!(
        client.take_text_input_events(ti)[..1],
        [TextInputEvent::Enter(Some(ClientSurface::Toplevel(
            toplevel
        )))]
    );
}

/// The mode's own binding pressed again closes it; the release of a key the mode took
/// reaches no client, even once the mode closed.
#[test]
fn the_modes_own_key_closes_it_and_its_releases_stay_swallowed() {
    let (mut fixture, mut client, toplevel, _) = typing();
    open(&mut fixture, SWITCHER, Some("Mod+E"));
    fixture.key(KEY_LEFTMETA, true);
    fixture.key(KEY_E, true);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    fixture.key(KEY_E, false);
    fixture.key(KEY_LEFTMETA, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let events = keyboard(&client.take_seat_events());
    assert_eq!(
        events[..1],
        [SeatEvent::KeyboardLeave {
            surface: Some(toplevel)
        }]
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SeatEvent::Key { key, .. } if *key == KEY_E)),
        "{events:?}"
    );

    open(&mut fixture, SWITCHER, Some("Mod+E"));
    fixture.key_combo(&[KEY_E]);
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Opening,
        "E without its modifier is no toggle (S3: Opening while it fades in)"
    );
}

/// Another mode's opening while one is open is swallowed; the same mode's closes it.
#[test]
fn one_mode_at_a_time() {
    let (mut fixture, _client, _, _) = typing();
    open(&mut fixture, SWITCHER, None);
    open(&mut fixture, FAST_SWITCHER, None);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((SWITCHER, fixture.output_id()))
    );
    open(&mut fixture, SWITCHER, None);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
}

/// The lock ends the mode at once and the lock gets the keyboard; nothing opens while the
/// screen is locked.
#[test]
fn the_lock_ends_the_mode_and_takes_the_keyboard() {
    let (mut fixture, mut client, toplevel, _) = typing();
    let mut locker = fixture.connect().expect("a lock client");
    open(&mut fixture, SWITCHER, None);
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert!(!fixture.state().overview_owns_keyboard());

    open(&mut fixture, SWITCHER, None);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [SeatEvent::KeyboardLeave {
            surface: Some(toplevel)
        }],
        "the keyboard left for the mode, and never came back before the lock"
    );
}

/// Leaving the VT and a device loss end the mode at once; the window gets the keyboard
/// back.
#[test]
fn the_vt_and_the_device_end_the_mode() {
    for why in [End::VtLeft, End::Rebuilt] {
        let (mut fixture, mut client, toplevel, _) = typing();
        open(&mut fixture, SWITCHER, None);
        fixture.state_mut().end_overview(why);
        assert_eq!(fixture.state().overview_phase(), Phase::Inactive, "{why:?}");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            keyboard(&client.take_seat_events()),
            [
                SeatEvent::KeyboardLeave {
                    surface: Some(toplevel)
                },
                SeatEvent::KeyboardEnter {
                    surface: Some(toplevel),
                    keys: vec![]
                }
            ]
        );
    }
}

/// W8-R2#8 (F1-5/I4): the session pauses (`State::session_pausing`, then the TTY's two
/// resets) while an answer of the policy is awaited and a press on the mode's cover and a key
/// wait for it: they go to the mode they were made for, not to the window under the cover
/// once the mode ended, and the resets let nothing go to that window.
#[test]
fn a_vt_pause_lets_held_input_go_before_the_overview_ends() {
    use crate::input::InputEvent;

    let (mut fixture, mut client, toplevel, _) = typing();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    open(&mut fixture, SWITCHER, None);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_A, true);
    fixture.key(KEY_A, false);
    fixture.state_mut().session_pausing();
    fixture.inject(InputEvent::KeyboardReset { held: Vec::new() });
    fixture.inject(InputEvent::PointerReset);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    let paused = client.take_seat_events();
    assert!(
        !paused.iter().any(|e| matches!(e, SeatEvent::Button { .. })),
        "no click on the window under the cover: {paused:?}"
    );
    assert!(
        !paused.iter().any(|e| matches!(e, SeatEvent::Key { .. })),
        "the held key went to the mode: {paused:?}"
    );
    fixture.state_mut().policy.pretend_answered(awaited);
    crate::app::input::release_held(fixture.state_mut());
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let answered = client.take_seat_events();
    assert!(
        !answered
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. } | SeatEvent::Key { .. })),
        "nothing goes at the answer: {answered:?}"
    );
}

/// CX3-5 on the client's side (F): the user's handover to FloatingPolicy, and GiveUp, end the
/// open declared mode at once; the window gets the keyboard back with no key held, its text
/// input enters again and the pointer is on it again.
#[test]
fn after_the_fallback_the_client_gets_its_input_back() {
    for fallback in ["handover", "give up"] {
        let (mut fixture, mut client, toplevel, ti) = typing();
        fixture.pointer_at(10.0, 10.0);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        open(&mut fixture, SWITCHER, None);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.pointer_focus(), None, "{fallback}");
        client.take_seat_events();
        client.take_text_input_events(ti);

        match fallback {
            "handover" => fixture.state_mut().toggle_policy_fallback(),
            _ => fixture.state_mut().policy_given_up(),
        }
        assert_eq!(
            fixture.state().overview_phase(),
            Phase::Inactive,
            "{fallback}"
        );
        assert!(!fixture.state().overview_owns_keyboard(), "{fallback}");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            keyboard(&client.take_seat_events()),
            [SeatEvent::KeyboardEnter {
                surface: Some(toplevel),
                keys: vec![]
            }],
            "{fallback}"
        );
        assert_eq!(
            client.take_text_input_events(ti)[..1],
            [TextInputEvent::Enter(Some(ClientSurface::Toplevel(
                toplevel
            )))],
            "{fallback}"
        );
        assert_eq!(
            client.pointer_focus(),
            Some(ClientSurface::Toplevel(toplevel)),
            "{fallback}"
        );
        fixture.key_combo(&[KEY_A]);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            client
                .take_seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Key { key, .. } if *key == KEY_A)),
            "a key reaches the window again ({fallback})"
        );
    }
}

/// The output of the mode going ends it; another output's going does not.
#[test]
fn the_modes_output_going_ends_it() {
    let spec = OutputSpec {
        mode: (1920, 1080),
        scale: 120,
    };
    let mut fixture = Fixture::with_outputs(&[spec, spec, spec]).expect("a fixture");
    fixture.bypass_trial_markers();
    product(&mut fixture);
    let ids = fixture.output_ids();
    // A window on the middle output for the switcher to show.
    fixture.pointer_at(1920.0 + 960.0, 540.0);
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    open_on(&mut fixture, SWITCHER, ids[1], None);
    assert!(fixture.state().overview_owns_keyboard());
    fixture.remove_output(ids[0]);
    assert!(
        fixture.state().overview_owns_keyboard(),
        "another output's going"
    );
    fixture.remove_output(ids[1]);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
}

/// A mode opens only on an output that is there.
#[test]
fn a_mode_opens_on_an_output_that_is_there() {
    let mut fixture = Fixture::new().expect("a fixture");
    product(&mut fixture);
    let gone = crate::input::OutputId(9_999);
    open_on(&mut fixture, SWITCHER, gone, None);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
}

/// While a mode is open, the pointer is on no client: a click neither reaches the window
/// nor focuses it; once it closed, the pointer is on the window again.
#[test]
fn the_pointer_is_the_modes_while_it_is_open() {
    let (mut fixture, mut client, toplevel, _) = typing();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    client.take_seat_events();
    open(&mut fixture, SWITCHER, None);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), None);
    assert!(
        !client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "{:?}",
        client.seat_events()
    );
    fixture.state_mut().cancel_overview();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// The pointer's events among `events`.
fn pointer(events: &[SeatEvent]) -> Vec<SeatEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::PointerEnter { .. }
                    | SeatEvent::PointerLeave { .. }
                    | SeatEvent::Motion { .. }
                    | SeatEvent::Button { .. }
            )
        })
        .cloned()
        .collect()
}

/// A button held on a window when the mode opens is the mode's from then on, as the lock
/// takes it (the pointer's grab ends): the window gets neither the pointer's motion nor
/// another press while the mode is open, nor the releases once it closed.
#[test]
fn a_button_held_when_the_mode_opens_reaches_the_client_no_more() {
    let (mut fixture, mut client, toplevel, _) = typing();
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    client.take_seat_events();

    open(&mut fixture, SWITCHER, None);
    fixture.pointer_at(20.0, 20.0);
    fixture.button(BTN_RIGHT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), None);
    assert_eq!(
        pointer(&client.take_seat_events()),
        [
            // Smithay's end of the grab gives the window the pointer back where it was,
            // before the mode takes it.
            SeatEvent::Motion { x: 10.0, y: 10.0 },
            SeatEvent::PointerLeave {
                surface: Some(toplevel)
            },
        ]
    );

    fixture.state_mut().cancel_overview();
    fixture.button(BTN_RIGHT, false);
    fixture.button(BTN_LEFT, false);
    fixture.pointer_at(12.0, 12.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let events = client.take_seat_events();
    assert!(
        !events.iter().any(|e| matches!(e, SeatEvent::Button { .. })),
        "{events:?}"
    );
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel)),
        "the pointer is on the window again"
    );
}

/// A move going on when the mode opens ends there (no drop: no snap), and the window stays
/// where the move left it while the pointer goes on.
#[test]
fn a_move_in_progress_ends_when_the_mode_opens() {
    let (mut fixture, _client, _, _) = typing();
    let rect = |fixture: &Fixture| {
        let world = fixture.state().windows().world();
        assert_eq!(world.windows.len(), 1, "one mapped window");
        world.windows[0].rect
    };
    let before = rect(&fixture);
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(200.0, 200.0);
    assert!(fixture.state().interactive.is_active());
    let moved = rect(&fixture);
    assert_ne!(moved, before, "the move goes on");

    open(&mut fixture, SWITCHER, None);
    assert!(!fixture.state().interactive.is_active());
    fixture.pointer_at(400.0, 300.0);
    fixture.button(BTN_LEFT, false);
    assert_eq!(rect(&fixture), moved);
    assert!(!fixture.state().interactive.is_active());
}

/// A drag going on when the mode opens is cancelled (not dropped), and its icon goes.
#[test]
fn a_drag_ends_when_the_mode_opens() {
    let (mut fixture, mut client, toplevel, _) = typing();
    client.create_data_device().expect("a data device");
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .start_drag(toplevel, "text/plain", b"kokeWM", true)
        .expect("a drag");
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(fixture.census().count(DRAGS), 1);

    open(&mut fixture, SWITCHER, None);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.census().count(DRAGS), 0);
    assert_eq!(
        client.source_events().last(),
        Some(&SourceEvent::Cancelled),
        "{:?}",
        client.source_events()
    );
    let output = fixture.output_id();
    assert!(fixture.state_mut().scene_for(output).drag_icon.is_none());
}

/// m4-plan E14 (Wayfire's fast-switcher, `inactive_alpha = 0.7`): Alt+Escape opens the fast
/// switcher on the window behind the focused one, each Escape with Alt held goes on, with
/// Shift back; the chosen window is drawn in front as it is and the others at 0.7. Letting
/// Alt go asks the policy to activate the chosen window from the switcher (FloatingPolicy
/// allows it): it takes the keyboard, and no client gets the release of Alt.
#[test]
fn alt_escape_switches_windows_while_alt_is_held() {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_LEFTSHIFT};

    let mut fixture = Fixture::new().expect("a fixture");
    product(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    let toplevels: Vec<ClientToplevel> = (0..3)
        .map(|_| fixture.map_toplevel(&mut client).expect("a toplevel"))
        .collect();
    let stack: Vec<crate::wm::WindowId> = fixture.state().windows().world().stack.clone();
    let [front, middle, back] = stack[..] else {
        panic!("three windows: {stack:?}");
    };
    let output = fixture.output_id();
    let chosen = |fixture: &mut Fixture| {
        let scene = fixture.state_mut().scene_for(output);
        let looks: Vec<Option<f64>> = scene
            .windows
            .iter()
            .map(|w| w.visual.as_ref().map(|v| v.alpha))
            .collect();
        let windows = fixture.state().windows();
        let front = stack
            .iter()
            .copied()
            .find(|&id| windows.get(id).map(|r| r.window()) == Some(&scene.windows[0].window));
        (front, looks)
    };
    client.take_seat_events();

    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(
        fixture.state().overview_shown().map(|(m, _)| m),
        Some(FAST_SWITCHER)
    );
    assert_eq!(
        chosen(&mut fixture),
        (Some(middle), vec![None, Some(0.7), Some(0.7)])
    );
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(chosen(&mut fixture).0, Some(back));
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(chosen(&mut fixture).0, Some(front), "round again");
    fixture.key(KEY_LEFTSHIFT, true);
    fixture.key_combo(&[KEY_ESC]);
    fixture.key(KEY_LEFTSHIFT, false);
    assert_eq!(chosen(&mut fixture).0, Some(back), "back with Shift");

    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(back));
    assert_eq!(chosen(&mut fixture), (Some(back), vec![None, None, None]));
    let events = keyboard(&client.take_seat_events());
    assert!(
        !events.iter().any(|e| matches!(
            e,
            SeatEvent::Key {
                key: KEY_LEFTALT,
                pressed: false,
                ..
            }
        )),
        "{events:?}"
    );
    assert!(
        matches!(events.last(), Some(SeatEvent::KeyboardEnter { surface, keys }) if *surface == Some(toplevels[0]) && keys.is_empty()),
        "{events:?}"
    );
}

/// Three windows of a client mapped one after the other, their toplevels and their ids
/// front to back (the last mapped in front), and the window the fast switcher shows whole.
fn three_windows() -> (
    Fixture,
    TestClient,
    Vec<ClientToplevel>,
    Vec<crate::wm::WindowId>,
) {
    let mut fixture = Fixture::new().expect("a fixture");
    product(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    let toplevels: Vec<ClientToplevel> = (0..3)
        .map(|_| fixture.map_toplevel(&mut client).expect("a toplevel"))
        .collect();
    let stack = fixture.state().windows().world().stack.clone();
    assert_eq!(stack.len(), 3, "{stack:?}");
    (fixture, client, toplevels, stack)
}

/// The window the fast switcher shows whole in front, if it shows one, as the output's next
/// frame draws it (the declared fast switcher's windows in place follow its mode at each
/// frame).
fn emphasized(fixture: &mut Fixture) -> Option<crate::wm::WindowId> {
    let output = fixture.output_id();
    fixture.state_mut().scene_for(output);
    fixture
        .state_mut()
        .fx_mut()
        .in_place()
        .and_then(|in_place| in_place.front)
}

/// CP-M4-3 Q3-4: the fast switcher goes through the windows it may still choose. A window
/// that goes while it is open (destroyed, unmapped) leaves its round: the round stays on
/// the window it is on, or goes to the one after the window that went, which it shows
/// whole; letting Alt go activates a window that is there.
#[test]
fn the_fast_switcher_leaves_out_the_windows_that_went() {
    use crate::testkit::input_codes::KEY_LEFTALT;

    let (mut fixture, mut client, toplevels, stack) = three_windows();
    let [front, middle, back] = stack[..] else {
        unreachable!();
    };
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(emphasized(&mut fixture), Some(middle));

    client
        .destroy_toplevel(toplevels[1])
        .expect("the middle window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(emphasized(&mut fixture), Some(back), "on the one after it");
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(emphasized(&mut fixture), Some(front), "a round of two");

    client.unmap(toplevels[0]).expect("the back window unmaps");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.key_combo(&[KEY_ESC]);
    // F3 (J-6991): a round of one window shows no emphasis (today's showed the one whole and
    // nothing dimmed: the same picture); it stays open on it.
    assert_eq!(emphasized(&mut fixture), None, "a round of one");
    assert!(fixture.state().overview_owns_keyboard());
    client
        .destroy_toplevel(toplevels[2])
        .expect("the front window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Inactive,
        "no window left: closed without a choice"
    );
    assert_eq!(emphasized(&mut fixture), None);
    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
}

/// CP-M4-3 Q3-4: the window the fast switcher is on goes right before Alt is let go: the
/// window after it is activated, not the one that went.
#[test]
fn the_fast_switcher_chooses_a_window_that_is_there() {
    use crate::testkit::input_codes::KEY_LEFTALT;

    let (mut fixture, mut client, toplevels, stack) = three_windows();
    let back = stack[2];
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    client
        .destroy_toplevel(toplevels[1])
        .expect("the middle window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(back));
}

/// CP-M4-3 Q3-5 (J-883: Escape closes a mode): with the fast switcher bound to Alt+Tab (and
/// Alt+Escape to nothing), today's fast switcher took its first step on Alt+Tab and Escape with
/// Alt held closed it without a choice. The declared one keeps the keys it declares (F1, S4's
/// class, J-6990: config.toml's other keys open it but are not its own): Alt+Tab opens it on
/// the focused window with no first step, and Escape steps (as its default Alt+Escape does,
/// `alt_escape_switches_windows_while_alt_is_held`); letting Alt go activates the one it is on.
#[test]
fn escape_closes_a_fast_switcher_bound_to_other_keys() {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};

    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(
        dir.path().join(crate::config::CONFIG_FILE),
        "[bindings]\n\"Alt+Tab\" = \"fast-switcher\"\n\"Alt+Shift+Tab\" = \"fast-switcher-backward\"\n\
         \"Alt+Escape\" = \"none\"\n\"Alt+Shift+Escape\" = \"none\"\n",
    )
    .expect("a configuration");
    let (mut fixture, mut client, _toplevels, stack) = three_windows();
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), crate::config::ModContext::Tty);
    let [front, middle, _] = stack[..] else {
        unreachable!();
    };
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(
        fixture.state().overview_shown().map(|(m, _)| m),
        Some(FAST_SWITCHER)
    );
    assert_eq!(emphasized(&mut fixture), Some(front), "F1: no first step");
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(emphasized(&mut fixture), Some(middle), "F1: Escape steps");
    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(middle));
}

/// J-6977: the declared mode follows the windows itself, as today's switcher does: the windows
/// changing under the declared switcher open at rest (one unmapped by the window manager, the
/// follow every change of the windows ends with, and nothing else drawn: the callers' own
/// damage taken away) asks for a frame, so that its row follows on the screen. On the
/// product path every caller damages before the follow (a commit, a destroyed surface, the
/// popups dismissed, an operation's redraw), so this held there by their frames.
#[test]
fn the_windows_changing_under_the_declared_switcher_ask_for_a_frame() {
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_TAB};

    let (mut fixture, _client, _toplevels, stack) = three_windows();
    fixture.bypass_trial_markers();
    let output = fixture.output_id();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(fixture.state().overview_shown(), Some((SWITCHER, output)));
    let rest = koke_time::Clock::now(&crate::app::clock::MonotonicClock)
        .checked_add(std::time::Duration::from_secs(2))
        .expect("a time");
    fixture.state_mut().scene_at(output, rest);
    assert!(!fixture.state().overview_needs_frame(output), "at rest");
    let _ = fixture.state_mut().take_redraw();
    let state = fixture.state_mut();
    let _known = state.windows.unmap(stack[2]);
    state.switchers_follow_windows();
    assert_eq!(
        fixture.state().overview_shown(),
        Some((SWITCHER, output)),
        "two windows left"
    );
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "the switcher asks for a frame"
    );
}

/// J-6993: the emphasis of the windows in place is the open mode's: the declared fast
/// switcher's (DRAW sets it from the mode's frames) goes when the mode ends, before any frame
/// is drawn after it.
#[test]
fn the_in_place_emphasis_ends_with_the_declared_mode() {
    use crate::testkit::input_codes::KEY_LEFTALT;

    let (mut fixture, mut client, _toplevels, stack) = three_windows();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(emphasized(&mut fixture), Some(stack[1]));
    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().fx.in_place(), None, "no frame drawn since");
}

/// J-6993: one owner, so nothing is taken for another's: after the declared fast switcher
/// ended with no frame drawn, today's fast switcher (the parity tool's reference side, built-ins
/// standing in) opening on the same windows keeps its own emphasis through the next frame
/// (DRAW took that same emphasis for its own and let it go).
#[test]
fn a_mode_after_the_declared_fast_switcher_keeps_its_own_emphasis() {
    use crate::testkit::input_codes::KEY_LEFTALT;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    fixture.state_mut().hold_the_default_package();
    let mut client = fixture.connect().expect("a client");
    for _ in 0..3 {
        fixture.map_toplevel(&mut client).expect("a toplevel");
    }
    let stack = fixture.state().windows().world().stack.clone();
    let output = fixture.output_id();
    fixture.pointer_at(640.0, 400.0);
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((FAST_SWITCHER, output))
    );
    assert_eq!(emphasized(&mut fixture), Some(stack[1]));
    // Ended without its choice and no frame drawn: the focus stays.
    fixture.state_mut().end_overview(End::VtLeft);
    fixture.key(KEY_LEFTALT, false);
    fixture.key(KEY_LEFTALT, true);
    fixture.state_mut().fast_switch(false);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((Mode::FastSwitcher, output))
    );
    assert_eq!(emphasized(&mut fixture), Some(stack[1]), "today's, kept");
    fixture.key(KEY_LEFTALT, false);
    drop(client);
}

/// CP-M7-4 verify (J-6993 through the lock and a device loss): the declared fast switcher's
/// emphasis goes with the mode the lock or the device's loss ends, with no frame drawn after.
#[test]
fn the_lock_and_a_device_loss_end_the_declared_emphasis() {
    use crate::testkit::input_codes::KEY_LEFTALT;

    for lose_the_device in [false, true] {
        let (mut fixture, _client, _toplevels, stack) = three_windows();
        fixture.key(KEY_LEFTALT, true);
        fixture.key_combo(&[KEY_ESC]);
        assert_eq!(emphasized(&mut fixture), Some(stack[1]));
        let _locker = if lose_the_device {
            fixture.state_mut().effects_device_lost();
            None
        } else {
            let mut locker = fixture.connect().expect("a lock client");
            locker.lock_session().expect("a lock");
            fixture.roundtrip(&mut locker).expect("a roundtrip");
            Some(locker)
        };
        assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
        assert_eq!(
            fixture.state().fx.in_place(),
            None,
            "lost the device: {lose_the_device}"
        );
        fixture.key(KEY_LEFTALT, false);
    }
}

/// P4 (judgment-log 146.5): a mode draws windows away from where they rest from its opening
/// to its end: the expo's opening, the open switcher; at rest none does.
#[test]
fn modes_draw_windows_while_any_shows() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let output = fixture.output_id();
    assert!(!fixture.state().modes_draw_windows(), "at rest");

    fixture.state_mut().open_overview(Mode::Expo, output, None);
    assert_eq!(fixture.state().overview_phase(), Phase::Opening);
    assert!(fixture.state().modes_draw_windows(), "the expo opens");
    fixture.state_mut().end_overview(End::Superseded);
    assert!(!fixture.state().modes_draw_windows(), "ended");

    fixture.state_mut().switch(false);
    assert!(fixture.state().overview_shown().is_some(), "the switcher");
    assert!(fixture.state().modes_draw_windows(), "the switcher is open");
    fixture.state_mut().cancel_overview();
    assert!(!fixture.state().modes_draw_windows(), "closed");
}
