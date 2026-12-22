// SPDX-License-Identifier: GPL-3.0-or-later
use std::os::unix::net::UnixStream;

use super::*;
use crate::app::agent::Scroll;
use crate::app::client::ClientCaps;
use crate::testkit::client::{SeatChoice, SeatEvent, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_A};

impl State {
    pub(in crate::app) fn agent_seat_of(&self, grant: u64) -> &Seat<State> {
        &self.agent_seats.live[&grant].seat
    }

    pub(in crate::app) fn client_of(&self, window: WindowId) -> Client {
        self.agent_root(window).unwrap().client().unwrap()
    }
}

#[test]
fn only_the_target_can_decode_text_and_no_code_is_physical() {
    use smithay::input::keyboard::xkb;

    let (mut fixture, mut client, id) = mapped();
    bind(&mut fixture, &mut client, Scope::Window(id));
    let mut observer = fixture.connect().unwrap();
    fixture.roundtrip(&mut observer).unwrap();
    let before = observer.keymaps().len();
    assert!(before > 0);
    let original = client.keymaps().len();
    let text = format!("文Aé{}🦀", "字".repeat(243));
    fixture
        .state_mut()
        .agent_deliver(1, Scope::Window(id), Action::Text(text.clone()))
        .unwrap();
    fixture.roundtrip(&mut observer).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(observer.keymaps().len(), before);
    assert!(observer.keys().is_empty());
    assert_eq!(client.keymaps().len(), original + 2);
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_string(
        &context,
        client.keymaps()[original].clone(),
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .unwrap();
    let state = xkb::State::new(&keymap);
    let keys = client.keys();
    assert_eq!(keys.len(), 2 * text.chars().count());
    for (&pair, ch) in keys.as_chunks::<2>().0.iter().zip(text.chars()) {
        let code = pair[0].0;
        assert!(code > 0x2ff);
        assert_eq!(pair, [(code, true), (code, false)]);
        assert_eq!(state.key_get_utf8(Keycode::new(code + 8)), ch.to_string());
    }
}

#[test]
fn oversized_text_is_rejected_before_focus_or_partial_delivery() {
    let (mut fixture, mut client, id) = mapped();
    let scope = Scope::Window(id);
    bind(&mut fixture, &mut client, scope);
    let before = client.keymaps().len();
    assert!(
        fixture
            .state_mut()
            .agent_deliver(1, scope, Action::Text("文".repeat(248)))
            .is_err()
    );
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.keymaps().len(), before);
    assert!(client.keyboard_focus().is_none());
    assert!(client.keys().is_empty());
}

#[test]
fn serials_on_agent_seats_cannot_authorize_activation() {
    use crate::testkit::client::TokenSpec;
    use smithay::wayland::xdg_activation::XdgActivationHandler;

    for input in [vec![key(true)], vec![at(12., 12.), button(true)]] {
        let (mut fixture, mut client, id) = mapped();
        bind(&mut fixture, &mut client, Scope::Window(id));
        for action in input {
            let state = fixture.state_mut();
            state.agent_deliver(1, Scope::Window(id), action).unwrap();
        }
        fixture.roundtrip(&mut client).unwrap();
        client
            .request_activation_token(TokenSpec {
                surface: None,
                serial: true,
            })
            .unwrap();
        fixture.roundtrip(&mut client).unwrap();
        assert_eq!(fixture.state_mut().activation_state().tokens().count(), 0);
    }
}

/// Some clients name the newest seat they saw, whoever's it is.
#[test]
fn virtual_devices_on_an_agent_seat_act_for_the_user_but_a_text_input_does_not() {
    let (mut fixture, mut client, id) = mapped();
    bind(&mut fixture, &mut client, Scope::Window(id));
    client.text_input().unwrap();
    client.create_virtual_keyboard().unwrap();
    let keymap = client.keymaps()[0].clone();
    client.virtual_keyboard_keymap(&keymap).unwrap();
    client.virtual_key(KEY_A, true).unwrap();
    let pointer = client.virtual_pointer(None).unwrap();
    pointer.motion_absolute(0, 1, 1, 2, 2);
    pointer.frame();
    let before = fixture.state().pointer_location();
    fixture.roundtrip(&mut client).unwrap();
    let state = fixture.state();
    assert_eq!(state.text_inputs_known(), 0);
    assert_eq!(state.seat.keyboard.pressed_keys().len(), 1);
    assert!(
        state.agent_seats.live[&1]
            .keyboard
            .pressed_keys()
            .is_empty()
    );
    assert_ne!(state.pointer_location(), before);
}

#[test]
fn the_input_method_has_no_virtual_keyboard_on_an_agent_seat() {
    let (mut fixture, mut client, id) = mapped();
    bind(&mut fixture, &mut client, Scope::Window(id));
    let (server, socket) = UnixStream::pair().unwrap();
    let caps = ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD;
    fixture
        .state_mut()
        .insert_client_with(server, caps)
        .unwrap();
    let mut method = TestClient::new(socket).unwrap();
    for _ in 0..3 {
        fixture.roundtrip(&mut method).unwrap();
    }
    method.create_virtual_keyboard().unwrap();
    let keymap = client.keymaps()[0].clone();
    method.virtual_keyboard_keymap(&keymap).unwrap();
    method.virtual_key(KEY_A, true).unwrap();
    fixture.roundtrip(&mut method).unwrap();
    assert!(fixture.state().seat.keyboard.pressed_keys().is_empty());
}

/// Firefox names the newest seat in its tokens, with the serial of the user's own press.
#[test]
fn a_token_naming_an_idle_agent_seat_counts_as_one_without_a_serial() {
    use crate::testkit::client::TokenSpec;
    use smithay::wayland::xdg_activation::XdgActivationHandler;

    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect_choosing(SeatChoice::Shared).unwrap();
    fixture.map_toplevel(&mut client).unwrap();
    let id = fixture.state().windows.world().stack[0];
    bind(&mut fixture, &mut client, Scope::Window(id));
    fixture.state_mut().agent_release(1);
    fixture.key(KEY_A, true);
    fixture.key(KEY_A, false);
    fixture.roundtrip(&mut client).unwrap();
    let ask = |fixture: &mut Fixture, client: &mut TestClient| {
        client
            .request_activation_token(TokenSpec {
                surface: None,
                serial: true,
            })
            .unwrap();
        fixture.roundtrip(client).unwrap();
        fixture.state_mut().activation_state().tokens().count()
    };
    assert_eq!(ask(&mut fixture, &mut client), 1);

    // While an agent uses the client's own devices, only a serial of the user's own will do.
    let state = fixture.state_mut();
    state
        .agent_prepare_existing(2, Scope::Window(id))
        .expect("the client is free");
    assert_eq!(ask(&mut fixture, &mut client), 1);
}

#[test]
fn a_taskbar_activates_a_window_with_whichever_seat_it_saw_last() {
    use crate::testkit::client::TaskbarRequest;

    let (mut fixture, mut client, id) = mapped();
    fixture.map_toplevel(&mut client).unwrap();
    bind(&mut fixture, &mut client, Scope::Window(id));
    let front = fixture.state().windows.world().stack[0];
    assert_ne!(front, id);
    let bar = client.bind_taskbar(3).unwrap();
    for _ in 0..3 {
        fixture.roundtrip(&mut client).unwrap();
    }
    client
        .taskbar_request(bar, 0, TaskbarRequest::Activate)
        .unwrap();
    for _ in 0..3 {
        fixture.roundtrip(&mut client).unwrap();
    }
    assert_eq!(fixture.state().windows.world().stack[0], id);
}

/// SDL 2 and Firefox drop the user's devices when any seat loses its own.
#[test]
fn an_agent_seat_keeps_its_devices_between_grants() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect_choosing(SeatChoice::Shared).unwrap();
    fixture.map_toplevel(&mut client).unwrap();
    let id = fixture.state().windows.world().stack[0];
    for grant in 1..=2 {
        let state = fixture.state_mut();
        state.agent_prepare(grant, Scope::Window(id)).unwrap();
        for _ in 0..3 {
            fixture.roundtrip(&mut client).unwrap();
        }
        fixture.state_mut().agent_release(grant);
        for _ in 0..3 {
            fixture.roundtrip(&mut client).unwrap();
        }
        fixture.key(KEY_A, true);
        fixture.key(KEY_A, false);
        fixture.roundtrip(&mut client).unwrap();
        let keys = client.keys_received();
        assert_eq!(keys, 2 * grant as usize, "the user still types");
    }
    assert_eq!(client.announced_globals("wl_seat"), 2);
}

#[test]
fn a_cursor_shape_of_an_agent_pointer_can_come_after_its_grant() {
    use crate::testkit::client::CursorShape;

    let (mut fixture, mut client, id) = mapped();
    let scope = Scope::Window(id);
    bind(&mut fixture, &mut client, scope);
    let state = fixture.state_mut();
    state.agent_deliver(1, scope, at(12., 12.)).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    fixture.state_mut().agent_release(1);
    client.set_cursor_shape(CursorShape::Text).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    fixture.roundtrip(&mut client).expect("still connected");
}

#[test]
fn a_locked_key_does_not_reach_the_next_grant() {
    use crate::testkit::input_codes::KEY_CAPSLOCK;

    let (mut fixture, mut client, id) = mapped();
    let scope = Scope::Window(id);
    let locked = |fixture: &Fixture, grant| {
        let keyboard = &fixture.state().agent_seats.live[&grant].keyboard;
        keyboard.modifier_state().caps_lock
    };
    bind(&mut fixture, &mut client, scope);
    for pressed in [true, false] {
        let action = Action::Key {
            code: KEY_CAPSLOCK,
            pressed,
        };
        fixture.state_mut().agent_deliver(1, scope, action).unwrap();
    }
    assert!(locked(&fixture, 1));
    fixture.roundtrip(&mut client).unwrap();
    let keymaps = client.keymaps().len();
    fixture.state_mut().agent_release(1);
    fixture.state_mut().agent_prepare(2, scope).unwrap();
    assert!(!locked(&fixture, 2));
    let state = fixture.state_mut();
    state.agent_deliver(2, scope, key(true)).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.keymaps().len(), keymaps, "the keymap is the same");
}

/// swaylock and others keep one keymap and one repeat for all seats: the last they were told.
#[test]
fn an_agent_seat_has_the_keymap_and_the_repeat_of_the_users_seat() {
    use crate::config::KeyboardConfig;
    use crate::input::repeat::RepeatInfo;
    use smithay::input::keyboard::xkb;

    let configured = |layout: &str, rate_hz| KeyboardConfig {
        layout: layout.into(),
        repeat: RepeatInfo {
            delay: std::time::Duration::from_millis(400),
            rate_hz,
        },
        ..KeyboardConfig::default()
    };
    let told = |client: &TestClient| {
        let keymap = client.keymaps().last().unwrap().clone();
        (keymap, *client.repeat_infos().last().unwrap())
    };
    // What a client that comes now has of the user's seat, and of the last of all.
    let late = |fixture: &mut Fixture| {
        let mut user = fixture.connect().unwrap();
        let mut all = fixture.connect_choosing(SeatChoice::Each).unwrap();
        for client in [&mut user, &mut all] {
            fixture.roundtrip(client).unwrap();
        }
        assert_eq!(user.keymaps().len(), 1);
        assert_eq!(all.keymaps().len(), 2);
        (told(&user), told(&all))
    };
    let types = |keymap: &str, code: u32| {
        let keymap = super::text::compile(keymap.to_owned()).unwrap();
        xkb::State::new(&keymap).key_get_utf8(Keycode::new(code + 8))
    };

    let mut fixture = Fixture::new().unwrap();
    let state = fixture.state_mut();
    state.set_xkb(&configured("jp", 40)).unwrap();
    let mut client = fixture.connect_choosing(SeatChoice::Each).unwrap();
    fixture.map_toplevel(&mut client).unwrap();
    let scope = Scope::Window(fixture.state().windows.world().stack[0]);
    bind(&mut fixture, &mut client, scope);
    let (user, all) = late(&mut fixture);
    assert!(
        all == user,
        "while the grant is live: {:?} {:?}",
        all.1,
        user.1
    );
    assert_eq!(user.1, (40, 400));
    // Right of P.
    assert_eq!(types(&all.0, 26), "@");
    fixture.state_mut().agent_release(1);
    let (user, all) = late(&mut fixture);
    assert!(all == user, "after the grant");

    // A change of the configuration reaches the seats that are there, used or not.
    for (grant, layout, code, text) in [(None, "de", 26, "ü"), (Some(2), "fr", 16, "a")] {
        let state = fixture.state_mut();
        if let Some(grant) = grant {
            state.agent_prepare(grant, scope).unwrap();
        }
        state.set_xkb(&configured(layout, 30)).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        let (user, all) = late(&mut fixture);
        assert!(all == user, "{layout}");
        assert!(told(&client) == user, "{layout}");
        assert_eq!(types(&user.0, code), text);
    }
    fixture.state_mut().agent_release(2);

    // A layout that does not compile changes the repeat alone, on every seat.
    let broken = configured("no-such-layout", 20);
    assert!(fixture.state_mut().set_xkb(&broken).is_err());
    let (user, all) = late(&mut fixture);
    assert!(all == user);
    assert_eq!(user.1, (20, 400));
    assert_eq!(types(&user.0, 16), "a", "still the French one");
}

#[test]
fn a_fifth_agent_seat_is_never_made() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect_choosing(SeatChoice::Each).unwrap();
    for grant in 1..=5 {
        fixture.map_toplevel(&mut client).unwrap();
        let state = fixture.state_mut();
        let id = state.windows.world().stack[0];
        let prepared = state.agent_prepare(grant, Scope::Window(id));
        assert_eq!(prepared.is_ok(), grant <= 4);
    }
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.announced_globals("wl_seat"), 5);
}

/// xwayland-satellite takes the newest seat's clipboard for X11's, and it would be an agent's
/// from then on, however often it is started again.
#[test]
fn xwayland_never_hears_of_an_agent_seat() {
    let mut fixture = Fixture::new().unwrap();
    let xwayland = |fixture: &mut Fixture| {
        let (server, socket) = UnixStream::pair().unwrap();
        let caps = ClientCaps::ORDINARY | ClientCaps::XWAYLAND;
        let state = fixture.state_mut();
        state.insert_client_with(server, caps).unwrap();
        TestClient::new(socket).unwrap()
    };
    let mut early = xwayland(&mut fixture);
    let mut other = fixture.connect().unwrap();
    fixture.state_mut().agent_make_seat().unwrap();
    let mut late = xwayland(&mut fixture);
    for client in [&mut early, &mut late, &mut other] {
        for _ in 0..3 {
            fixture.roundtrip(client).unwrap();
        }
    }
    assert_eq!(early.announced_globals("wl_seat"), 1, "the user's seat");
    assert_eq!(late.announced_globals("wl_seat"), 1, "the user's seat");
    assert_eq!(other.announced_globals("wl_seat"), 2);
}

fn mapped() -> (Fixture, TestClient, WindowId) {
    let mut fixture = Fixture::new().unwrap();
    // TestClient binds devices from the first seat only. Expose the agent's seat
    // first without changing the compositor's physical devices or focus.
    let state = fixture.state();
    state
        .display
        .disable_global::<State>(state.seat.seat.global().unwrap());
    let mut client = fixture.connect().unwrap();
    fixture.map_toplevel(&mut client).unwrap();
    let id = fixture.state().windows.world().stack[0];
    (fixture, client, id)
}

fn bind(fixture: &mut Fixture, client: &mut TestClient, scope: Scope) {
    fixture.state_mut().agent_prepare(1, scope).unwrap();
    for _ in 0..3 {
        fixture.roundtrip(client).unwrap();
    }
}

fn at(x: f64, y: f64) -> Action {
    Action::Move { x, y }
}
fn button(pressed: bool) -> Action {
    Action::Button {
        button: BTN_LEFT,
        pressed,
    }
}
fn key(pressed: bool) -> Action {
    Action::Key {
        code: KEY_A,
        pressed,
    }
}

#[test]
fn a_client_ignoring_the_agent_seat_never_gets_user_seat_input() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    fixture.map_toplevel(&mut client).unwrap();
    let scope = Scope::Window(fixture.state().windows.world().stack[0]);
    bind(&mut fixture, &mut client, scope);
    assert_eq!(client.announced_globals("wl_seat"), 2);
    let id = fixture.state().windows.world().stack[0];
    assert!(!fixture.state().agent_devices_ready(1, id));
    let state = fixture.state_mut();
    for action in [at(12., 12.), key(true), Action::Text("hi".into())] {
        assert!(state.agent_deliver(1, scope, action).is_err());
    }
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.keys().is_empty());
}

#[test]
fn delivery_and_revoke_stay_on_the_bound_seat_and_the_original_window() {
    let (mut fixture, mut client, id) = mapped();
    let scope = Scope::Window(id);
    let front = fixture.map_toplevel(&mut client).unwrap();
    bind(&mut fixture, &mut client, scope);
    let state = fixture.state_mut();
    assert!(state.agent_devices_ready(1, id));
    assert!(!state.agent_devices_ready(2, id));
    assert!(!state.agent_devices_ready(1, state.windows.world().stack[0]));
    let user = state.pointer_location();
    let focus = state.seat.keyboard.current_focus();
    let stack = state.windows.world().stack;
    assert!(state.agent_deliver(2, scope, key(true)).is_err());
    assert!(state.agent_deliver(1, Scope::Desktop, key(true)).is_err());
    assert!(state.agent_deliver(1, scope, button(false)).is_err());
    for action in [
        at(12., 12.),
        Action::Scroll(Scroll {
            x: 2.,
            y: 0.,
            unit: ScrollUnit::Pixel,
        }),
        button(true),
        at(72., 72.),
        Action::Text("文".into()),
        key(true),
    ] {
        state.agent_deliver(1, scope, action).unwrap();
    }
    assert!(state.agent_deliver(1, scope, key(true)).is_err());
    state.agent_release(1);
    assert!(!state.agent_devices_ready(1, id));
    assert!(state.agent_deliver(1, scope, key(true)).is_err());
    assert_eq!(state.pointer_location(), user);
    assert_eq!(state.seat.keyboard.current_focus(), focus);
    assert_eq!(state.windows.world().stack, stack);
    assert!(state.seat.keyboard.pressed_keys().is_empty());
    assert!(!state.seat.pointer.is_grabbed());
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.is_activated(front));
    let keys = client.keys();
    let code = keys[0].0;
    assert!(code > 0x2ff);
    assert_eq!(keys, [(code, true), (code, false), (KEY_A, true)]);
    let events = client.seat_events();
    assert!(events.contains(&SeatEvent::Button {
        button: BTN_LEFT,
        pressed: true
    }));
    assert!(events.contains(&SeatEvent::Axis {
        horizontal: true,
        value: 2.
    }));
    assert!(events.contains(&SeatEvent::Motion { x: 72., y: 72. }));
    assert!(client.pointer_focus().is_none());
    assert!(client.keyboard_focus().is_none());
}

#[test]
fn revoking_a_grab_leaves_without_committing_a_click_or_releasing_a_key() {
    let (mut fixture, mut client, id) = mapped();
    let scope = Scope::Window(id);
    bind(&mut fixture, &mut client, scope);
    for action in [at(12., 12.), button(true), key(true)] {
        fixture.state_mut().agent_deliver(1, scope, action).unwrap();
    }
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.pointer_focus().is_some());
    assert!(client.keyboard_focus().is_some());
    assert_eq!(client.keys(), [(KEY_A, true)]);
    assert!(client.take_seat_events().contains(&SeatEvent::Button {
        button: BTN_LEFT,
        pressed: true,
    }));
    fixture.state_mut().agent_release(1);
    fixture.roundtrip(&mut client).unwrap();
    let events = client.seat_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SeatEvent::PointerLeave { .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SeatEvent::KeyboardLeave { .. }))
    );
    assert!(!events.iter().any(|event| matches!(
        event,
        SeatEvent::Button { .. }
            | SeatEvent::Key { .. }
            | SeatEvent::PointerEnter { .. }
            | SeatEvent::KeyboardEnter { .. }
    )));
}

#[test]
fn a_button_uses_the_current_surface_offset_even_without_a_move() {
    let (mut fixture, mut client, _) = mapped();
    let top = fixture.map_toplevel(&mut client).unwrap();
    let id = fixture.state().windows.world().stack[0];
    let scope = Scope::Window(id);
    bind(&mut fixture, &mut client, scope);
    fixture
        .state_mut()
        .agent_deliver(1, scope, at(10., 12.))
        .unwrap();
    client.set_window_geometry(top, [4, 6, 50, 35]).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    fixture
        .state_mut()
        .agent_deliver(1, scope, button(true))
        .unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.pointer_position(), Some((Some(top), (14., 18.))));
}

#[test]
fn desktop_rechecks_the_scene_and_never_transfers_a_held_key() {
    let (mut fixture, mut client, _) = mapped();
    bind(&mut fixture, &mut client, Scope::Desktop);
    let state = fixture.state_mut();
    assert!(state.agent_deliver(1, Scope::Desktop, key(true)).is_err());
    state
        .agent_deliver(1, Scope::Desktop, at(40., 40.))
        .unwrap();
    state.agent_deliver(1, Scope::Desktop, key(true)).unwrap();
    let front = fixture.map_toplevel(&mut client).unwrap();
    let state = fixture.state_mut();
    state.agent_deliver(1, Scope::Desktop, key(false)).unwrap();
    state.agent_deliver(1, Scope::Desktop, key(true)).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.seat_events().contains(&SeatEvent::KeyboardEnter {
        surface: Some(front),
        keys: vec![]
    }));
    assert_eq!(
        client.keys(),
        [(KEY_A, true), (KEY_A, false), (KEY_A, true)]
    );
}

#[test]
fn independent_seats_can_hold_the_same_key_and_button() {
    let (mut fixture, mut first, id) = mapped();
    bind(&mut fixture, &mut first, Scope::Window(id));
    let state = fixture.state();
    let first_global = state.agent_seats.live[&1].seat.global().unwrap();
    state.display.disable_global::<State>(first_global);
    let mut second = fixture.connect().unwrap();
    fixture.map_toplevel(&mut second).unwrap();
    let id2 = fixture.state().windows.world().stack[0];
    fixture
        .state_mut()
        .agent_prepare(2, Scope::Window(id2))
        .unwrap();
    for _ in 0..3 {
        fixture.roundtrip(&mut second).unwrap();
    }
    let state = fixture.state_mut();
    for (peer, window) in [(1, id), (2, id2)] {
        for action in [at(12., 12.), button(true), key(true)] {
            state
                .agent_deliver(peer, Scope::Window(window), action)
                .unwrap();
        }
    }
    state.agent_release(1);
    fixture.roundtrip(&mut first).unwrap();
    fixture.roundtrip(&mut second).unwrap();
    assert_eq!(first.keys(), [(KEY_A, true)]);
    assert_eq!(second.keys(), [(KEY_A, true)]);
    assert!(fixture.state().agent_seats.live[&2].pointer.is_grabbed());
    fixture.state_mut().agent_release(2);
    fixture.roundtrip(&mut second).unwrap();
    assert_eq!(second.keys(), [(KEY_A, true)]);
}

#[test]
fn a_grab_does_not_bypass_a_target_becoming_protected() {
    let (mut fixture, mut client, _) = mapped();
    let front = fixture.map_toplevel(&mut client).unwrap();
    bind(&mut fixture, &mut client, Scope::Desktop);
    for action in [at(40., 40.), button(true), key(true)] {
        fixture
            .state_mut()
            .agent_deliver(1, Scope::Desktop, action)
            .unwrap();
    }
    client.set_title(front, "Authentication").unwrap();
    client.commit(front).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let state = fixture.state_mut();
    assert!(state.agent_deliver(1, Scope::Desktop, at(5., 5.)).is_err());
    assert!(!state.agent_seats.live[&1].pointer.is_grabbed());
    assert!(
        state.agent_seats.live[&1]
            .keyboard
            .pressed_keys()
            .is_empty()
    );
    state
        .agent_deliver(1, Scope::Desktop, at(10., 10.))
        .unwrap();
}

#[test]
fn protected_connections_cannot_opt_in_with_an_ordinary_app_id() {
    for caps in [
        ClientCaps::PORTAL_DIALOG,
        ClientCaps::INPUT_METHOD,
        ClientCaps::listening(true),
    ] {
        let mut fixture = Fixture::new().unwrap();
        let (server, client) = UnixStream::pair().unwrap();
        fixture
            .state_mut()
            .insert_client_with(server, caps)
            .unwrap();
        let mut client = TestClient::new(client).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        let top = fixture.map_toplevel(&mut client).unwrap();
        client.set_app_id(top, "org.example.Editor").unwrap();
        client.commit(top).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        let state = fixture.state_mut();
        let id = state.windows.world().stack[0];
        assert!(!state.agent_eligible(id));
        assert!(state.agent_prepare(1, Scope::Window(id)).is_err());
    }
}

#[test]
fn a_motion_refused_mid_drag_keeps_the_place_to_release_at() {
    use smithay::reexports::wayland_server::protocol::wl_seat::Capability;

    let (mut fixture, mut client, id) = mapped();
    let scope = Scope::Window(id);
    bind(&mut fixture, &mut client, scope);
    let state = fixture.state_mut();
    state.agent_deliver(1, scope, at(12., 12.)).unwrap();
    state.agent_deliver(1, scope, button(true)).unwrap();
    let owner = state.agent_root(id).unwrap().client().unwrap();
    let seat = (state.agent_seats.live[&1].seat.client_seats(&owner))
        .pop()
        .unwrap();
    seat.capabilities(Capability::Pointer);
    for _ in 0..2 {
        fixture.roundtrip(&mut client).unwrap();
    }
    assert_eq!(
        fixture.state_mut().agent_deliver(1, scope, at(20., 20.)),
        Err("agent devices not bound")
    );
    seat.capabilities(Capability::Pointer | Capability::Keyboard);
    for _ in 0..3 {
        fixture.roundtrip(&mut client).unwrap();
    }
    client.take_seat_events();
    fixture
        .state_mut()
        .agent_deliver(1, scope, button(false))
        .unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(client.take_seat_events().contains(&SeatEvent::Button {
        button: BTN_LEFT,
        pressed: false,
    }));
    assert_eq!(
        fixture.state().agent_seats.live[&1].position,
        Some(Point::new(12., 12.))
    );
}
