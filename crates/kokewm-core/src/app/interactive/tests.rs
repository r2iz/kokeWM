// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's moves and resizes against the headless fixture (m2-plan 5, stage 1, A4):
//! Mod+drag and the client's requests, the configures and acks of a resize, the size limits,
//! the outputs a moving window crosses, and the policy's part.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::{
    ChangeReason, Event, InteractiveKind, PolicyWindowId, ResizeEdges, WindowInfo,
};

use crate::app::policy::bridge::Effect;
use crate::assert_census_eq;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientToplevel, ResizeEdge, SeatEvent, ShmContents, TestClient, ToplevelConfigure,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R};
use crate::wm::WindowId;
use crate::wm::interactive::Interaction;
use crate::wm::ops::{WindowMode, WmOp};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().expect("one window")
}

/// Where the only window's geometry is, as the window manager has it.
fn window_rect(fixture: &Fixture) -> Rect<f64, GlobalLogical> {
    let world = fixture.state().windows().world();
    assert_eq!(world.windows.len(), 1, "one mapped window");
    world.windows[0].rect
}

/// A fixture with one client and its window (64x48), moved to (`x`, `y`).
fn one_window_at(x: f64, y: f64) -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(x, y, 64.0, 48.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    // The window was configured as activated when it took the focus.
    client.ack_configure_and_attach(toplevel).expect("acked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    (fixture, client, toplevel)
}

/// The pointer's events among `events`.
fn pointer_events(events: &[SeatEvent]) -> Vec<SeatEvent> {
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

fn buttons(events: &[SeatEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, SeatEvent::Button { .. }))
        .count()
}

/// Presses `button` at `from` with Mod (Super) held, moves the pointer through `path`, and
/// leaves the button down.
fn mod_press(fixture: &mut Fixture, button: u32, from: (f64, f64), path: &[(f64, f64)]) {
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(from.0, from.1);
    fixture.button(button, true);
    fixture.key(KEY_LEFTMETA, false);
    for &(x, y) in path {
        fixture.pointer_at(x, y);
    }
}

/// The configure `toplevel` received last, with its serial.
fn last_configure(client: &TestClient, toplevel: ClientToplevel) -> (u32, ToplevelConfigure) {
    *client
        .configures(toplevel)
        .last()
        .expect("a configure was received")
}

/// Acknowledges the configure of `serial` and commits a `w` x `h` buffer.
fn take_size(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    serial: u32,
    (w, h): (i32, i32),
) {
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: w,
                height: h,
            },
        )
        .expect("committed");
    fixture.roundtrip(client).expect("a roundtrip");
}

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

/// The events the policy was told that are about moves and resizes.
fn interactive_events(fixture: &Fixture) -> Vec<Event> {
    fixture
        .state()
        .policy_events()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::InteractiveStarted { .. }
                    | Event::WindowChanged {
                        reason: ChangeReason::Interactive,
                        ..
                    }
            )
        })
        .cloned()
        .collect()
}

/// The window of an interactive WindowChanged event.
fn changed(event: &Event) -> &WindowInfo {
    match event {
        Event::WindowChanged { info, .. } => info,
        other => panic!("not a window change: {other:?}"),
    }
}

#[test]
fn mod_left_drag_moves_the_window_and_its_client_sees_no_press() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (110.0, 110.0),
        &[(150.0, 130.0), (310.0, 260.0)],
    );
    assert_eq!(
        window_rect(&fixture),
        rect(300.0, 250.0, 64.0, 48.0),
        "the window follows the pointer while the button is down"
    );
    fixture.button(BTN_LEFT, false);
    fixture.pointer_at(320.0, 260.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(window_rect(&fixture), rect(300.0, 250.0, 64.0, 48.0));
    assert_eq!(
        pointer_events(client.seat_events()),
        [
            SeatEvent::PointerEnter {
                surface: Some(toplevel),
                x: 10.0,
                y: 10.0
            },
            SeatEvent::PointerLeave {
                surface: Some(toplevel)
            },
            SeatEvent::PointerEnter {
                surface: Some(toplevel),
                x: 10.0,
                y: 10.0
            },
            SeatEvent::Motion { x: 20.0, y: 10.0 },
        ],
        "the client leaves when the drag starts, sees neither its press nor its release, and \
         gets the pointer back where it dropped the window"
    );
}

#[test]
fn the_policy_is_told_that_a_drag_starts_and_where_it_ends() {
    let (mut fixture, _client, _toplevel) = one_window_at(100.0, 100.0);
    let id = policy_window(only_window(&fixture));

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(160.0, 130.0)]);
    fixture.button(BTN_LEFT, false);

    let events = interactive_events(&fixture);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(
        events[0],
        Event::InteractiveStarted {
            id,
            kind: InteractiveKind::Move,
            pointer: Some(koke_policy::contract::Point { x: 110.0, y: 110.0 })
        }
    );
    assert_eq!(changed(&events[1]).id, id);
    assert_eq!(
        (changed(&events[1]).rect.x, changed(&events[1]).rect.y),
        (150.0, 120.0)
    );
}

/// m2-plan 3.17: a window's surfaces enter and leave the outputs it crosses as it moves,
/// with the button still down; the drop tells them nothing more.
#[test]
fn a_moving_window_enters_the_outputs_it_crosses_as_it_moves() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    assert_eq!(client.entered_output_names(toplevel), ["fixture-1"]);

    mod_press(&mut fixture, BTN_LEFT, (10.0, 10.0), &[(700.0, 100.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.entered_output_names(toplevel), ["fixture-1"]);

    fixture.pointer_at(1270.0, 100.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.entered_output_names(toplevel),
        ["fixture-1", "fixture-2"],
        "across the border"
    );

    fixture.pointer_at(1310.0, 100.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.entered_output_names(toplevel), ["fixture-2"]);
    let entered = client.output_events();

    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.entered_output_names(toplevel), ["fixture-2"]);
    assert_eq!(client.output_events(), entered, "nothing more at the drop");
}

#[test]
fn mod_right_drag_resizes_from_the_corner_nearest_the_pointer() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);

    // The top-left quarter: the bottom-right corner stays.
    mod_press(&mut fixture, BTN_RIGHT, (110.0, 105.0), &[(90.0, 95.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (84, 58));
    assert!(client.is_resizing(toplevel));
    assert_eq!(
        window_rect(&fixture),
        rect(100.0, 100.0, 64.0, 48.0),
        "nothing moves before the client takes the size"
    );

    take_size(&mut fixture, &mut client, toplevel, serial, (84, 58));
    assert_eq!(window_rect(&fixture), rect(80.0, 90.0, 84.0, 58.0));

    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.is_resizing(toplevel), "the last configure ends it");
    assert_eq!(buttons(client.seat_events()), 0);
}

#[test]
fn mod_right_resizes_the_visually_nearest_corner_of_a_turned_window() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .fx_mut()
        .set_rotation(id, std::f64::consts::FRAC_PI_2);

    // The frame's top left is now at the screen's top right.
    mod_press(&mut fixture, BTN_RIGHT, (148.0, 108.0), &[(158.0, 88.0)]);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (84, 58));
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    assert_eq!(window_rect(&fixture), rect(95.0, 85.0, 84.0, 58.0));
}

#[test]
fn resizing_the_back_of_a_window_tracks_the_mirrored_corner_until_reset() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    let tilt = crate::wm::turn::Tilt::default().rotated(std::f64::consts::PI, 0.0);
    fixture.state_mut().fx_mut().set_tilt(id, tilt);
    mod_press(&mut fixture, BTN_RIGHT, (150.0, 108.0), &[(170.0, 98.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (84, 58));
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    assert_eq!(window_rect(&fixture), rect(100.0, 90.0, 84.0, 58.0));

    fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R]);
    fixture.pointer_at(160.0, 94.0);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (94, 62));
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    assert_eq!(window_rect(&fixture), rect(90.0, 86.0, 94.0, 62.0));
}

#[test]
fn straightening_mid_resize_rebases_the_drag_and_anchor_only_once() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .fx_mut()
        .set_rotation(id, std::f64::consts::FRAC_PI_2);
    mod_press(&mut fixture, BTN_RIGHT, (148.0, 108.0), &[(158.0, 88.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    assert_eq!(window_rect(&fixture), rect(95.0, 85.0, 84.0, 58.0));

    // The next size is still pending when the axes change.
    fixture.pointer_at(162.0, 82.0);
    fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R]);
    fixture.pointer_at(155.0, 79.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (91, 61));

    fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R]);
    fixture.pointer_at(152.0, 76.0);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (94, 64));
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    assert_eq!(window_rect(&fixture), rect(85.0, 79.0, 94.0, 64.0));
}

/// A turned window its client unmaps as it is resized maps again straight: that resize, held or
/// let go, places it, and goes on, along its own axes, as one's that was never turned.
#[test]
fn a_turned_window_unmapped_as_it_is_resized_maps_again_as_an_upright_one() {
    let maps_again = |turn: f64, from: (f64, f64), to: (f64, f64), held: bool| {
        let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
        let id = only_window(&fixture);
        fixture.state_mut().fx_mut().set_rotation(id, turn);
        mod_press(&mut fixture, BTN_RIGHT, from, &[to]);
        if !held {
            fixture.button(BTN_RIGHT, false);
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let asked = last_configure(&client, toplevel).1.size;
        assert_eq!(asked, (84, 58), "the premise: its top left corner");
        client.unmap(toplevel).expect("unmapped");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!fixture.state().windows().is_mapped(id));
        let (serial, _) = last_configure(&client, toplevel);
        take_size(&mut fixture, &mut client, toplevel, serial, asked);
        assert!(fixture.state().windows().is_mapped(id));
        let placed = window_rect(&fixture);
        if held {
            fixture.pointer_by(-3.0, 0.0);
            fixture.roundtrip(&mut client).expect("a roundtrip");
            let asked = last_configure(&client, toplevel).1.size;
            assert_eq!(asked, (87, 58), "on from there");
            fixture.button(BTN_RIGHT, false);
        }
        placed
    };
    for held in [true, false] {
        let upright = maps_again(0.0, (108.0, 108.0), (88.0, 98.0), held);
        let quarter = std::f64::consts::FRAC_PI_2;
        let turned = maps_again(quarter, (148.0, 108.0), (158.0, 88.0), held);
        assert_eq!(turned, upright, "held: {held}");
    }
}

#[test]
fn a_resize_follows_the_size_the_client_acked_and_committed() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    fixture.pointer_at(110.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .request_resize(toplevel, ResizeEdge::Left)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_resizing(toplevel));

    fixture.pointer_at(90.0, 110.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (first, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (84, 48));
    fixture.pointer_at(70.0, 110.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (second, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (104, 48));

    // The client takes the older size first: the right edge stays at 164 either way.
    take_size(&mut fixture, &mut client, toplevel, first, (84, 48));
    assert_eq!(window_rect(&fixture), rect(80.0, 100.0, 84.0, 48.0));
    take_size(&mut fixture, &mut client, toplevel, second, (104, 48));
    assert_eq!(window_rect(&fixture), rect(60.0, 100.0, 104.0, 48.0));

    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (last, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (104, 48));
    assert!(!client.is_resizing(toplevel));
    take_size(&mut fixture, &mut client, toplevel, last, (104, 48));
    assert_eq!(window_rect(&fixture), rect(60.0, 100.0, 104.0, 48.0));
}

#[test]
fn a_resize_keeps_the_clients_minimum_and_maximum_size() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    client.set_min_size(toplevel, 50, 40).expect("a request");
    client.set_max_size(toplevel, 120, 100).expect("a request");
    client.commit(toplevel).expect("committed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    mod_press(&mut fixture, BTN_RIGHT, (160.0, 140.0), &[(900.0, 700.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (120, 100));

    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (50, 40));
    fixture.button(BTN_RIGHT, false);
}

#[test]
fn a_client_moves_its_window_from_its_own_press() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    fixture.pointer_at(110.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let press = client.press_serial().expect("the client got the press");

    client
        .request_move_with_serial(toplevel, press.wrapping_sub(1))
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(130.0, 110.0);
    assert_eq!(
        window_rect(&fixture),
        rect(100.0, 100.0, 64.0, 48.0),
        "not with another press's serial"
    );

    client.request_move(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(150.0, 160.0);
    fixture.button(BTN_LEFT, false);
    assert_eq!(window_rect(&fixture), rect(120.0, 150.0, 64.0, 48.0));
    assert_eq!(
        interactive_events(&fixture).first(),
        Some(&Event::InteractiveStarted {
            id: policy_window(only_window(&fixture)),
            kind: InteractiveKind::Move,
            pointer: Some(koke_policy::contract::Point { x: 130.0, y: 110.0 })
        })
    );
}

#[test]
fn a_released_press_starts_no_move() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    fixture.click(110.0, 110.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.request_move(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(150.0, 160.0);

    assert_eq!(window_rect(&fixture), rect(100.0, 100.0, 64.0, 48.0));
    assert_eq!(interactive_events(&fixture), []);
}

#[test]
fn a_client_resize_request_names_the_edges() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    fixture.pointer_at(110.0, 110.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client
        .request_resize(toplevel, ResizeEdge::BottomRight)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        interactive_events(&fixture),
        [Event::InteractiveStarted {
            id: policy_window(only_window(&fixture)),
            kind: InteractiveKind::Resize(ResizeEdges {
                top: false,
                bottom: true,
                left: false,
                right: true
            }),
            pointer: Some(koke_policy::contract::Point { x: 110.0, y: 110.0 })
        }]
    );
    fixture.button(BTN_LEFT, false);
}

#[test]
fn cancel_interactive_ends_the_drag_and_swallows_the_rest_of_the_click() {
    let (mut fixture, mut client, _toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(130.0, 110.0)]);

    fixture
        .state_mut()
        .apply_effect(Effect::CancelInteractive(id));
    fixture.pointer_at(200.0, 200.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        window_rect(&fixture),
        rect(120.0, 100.0, 64.0, 48.0),
        "it stays where the drag ended"
    );
    assert_eq!(
        buttons(client.seat_events()),
        0,
        "no release without a press"
    );
    let events = interactive_events(&fixture);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(
        (changed(&events[1]).rect.x, changed(&events[1]).rect.y),
        (120.0, 100.0)
    );

    // The next press is the client's again.
    fixture.click(150.0, 120.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(buttons(client.seat_events()), 2);
}

/// With the button of a move the policy ended down still, another button moves the window: the
/// grab it takes over from does not end it.
#[test]
fn a_move_starts_while_the_click_of_a_cancelled_one_goes_on() {
    let (mut fixture, _client, _toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    mod_press(&mut fixture, BTN_RIGHT, (110.0, 110.0), &[]);
    fixture
        .state_mut()
        .apply_effect(Effect::CancelInteractive(id));
    fixture.button(BTN_LEFT, true);
    assert!(
        fixture
            .state_mut()
            .begin_interactive(id, Interaction::Move, BTN_LEFT)
    );
    fixture.pointer_at(120.0, 115.0);
    fixture.pointer_at(140.0, 130.0);

    assert_eq!(window_rect(&fixture), rect(130.0, 120.0, 64.0, 48.0));
    assert!(fixture.state().interactive.is_active());
    fixture.button(BTN_LEFT, false);
    fixture.button(BTN_RIGHT, false);
    assert!(!fixture.state().interactive.is_active());
}

/// A window maximized while the user drags it (Mod+Up during a Mod+drag, or its client's
/// request) is let go: it stays on the usable area, and the rest of the drag moves nothing.
#[test]
fn a_window_maximized_while_dragged_is_let_go() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(150.0, 150.0)]);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (1280, 800));
    take_size(&mut fixture, &mut client, toplevel, serial, (1280, 800));

    fixture.pointer_at(300.0, 300.0);
    fixture.button(BTN_LEFT, false);

    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    let told: Vec<(&str, PolicyWindowId)> = interactive_events(&fixture)
        .iter()
        .map(|e| match e {
            Event::InteractiveStarted { id, .. } => ("started", *id),
            Event::WindowChanged {
                info: WindowInfo { id, .. },
                ..
            } => ("ended", *id),
            other => panic!("not about a drag: {other:?}"),
        })
        .collect();
    let window = policy_window(id);
    assert_eq!(told, [("started", window), ("ended", window)]);
}

#[test]
fn a_client_that_goes_while_its_window_is_dragged_is_let_go() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    mod_press(&mut fixture, BTN_RIGHT, (60.0, 40.0), &[(80.0, 60.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.disconnect(client).expect("disconnected");
    assert_census_eq!(base, fixture.census());

    fixture.pointer_at(100.0, 100.0);
    fixture.button(BTN_RIGHT, false);
    assert_eq!(fixture.state().windows().len(), 0);
}

#[test]
fn a_maximize_from_fullscreen_goes_back_to_the_place_before_both() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    for mode in [WindowMode::Fullscreen, WindowMode::Maximized] {
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMode(id, mode)));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let (serial, configure) = last_configure(&client, toplevel);
        take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    }

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (64, 48));
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);

    assert_eq!(window_rect(&fixture), rect(100.0, 100.0, 64.0, 48.0));
}

#[test]
fn a_place_of_the_policy_wins_over_a_resize_that_still_places_the_window() {
    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    mod_press(&mut fixture, BTN_RIGHT, (110.0, 105.0), &[(90.0, 95.0)]);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (last, configure) = last_configure(&client, toplevel);
    assert_eq!(configure.size, (84, 58));

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(400.0, 300.0, 64.0, 48.0))));
    // The client takes the size the resize asked for after the policy's place: the place
    // stays, the size is the client's.
    take_size(&mut fixture, &mut client, toplevel, last, (84, 58));

    assert_eq!(window_rect(&fixture).origin(), Point::new(400.0, 300.0));
}

/// Seeds and starts grid's crossfade of window `id` from `from` to where it rests now, as
/// a command's release does (300 ms, linear); the time it started.
fn crossfading(
    fixture: &mut Fixture,
    id: WindowId,
    from: Rect<f64, GlobalLogical>,
) -> koke_time::MonoTime {
    use koke_time::Clock as _;

    let now = crate::app::clock::MonotonicClock.now();
    let rest = fixture.state().windows().rect(id).expect("its frame");
    let spec = crate::fx::TransitionSpec {
        effect: crate::fx::EffectKind::Crossfade,
        duration: std::time::Duration::from_millis(300),
        curve: koke_anim::Curve::Linear,
        params: None,
    };
    let fx = fixture.state_mut().fx_mut();
    fx.seed_crossfade(id, from, &spec, now).expect("seeded");
    fx.start_crossfade(id, rest, now);
    now
}

/// How window `id` is drawn on the fixture's output at `target`.
fn look_at(
    fixture: &mut Fixture,
    id: WindowId,
    target: koke_time::MonoTime,
) -> crate::fx::VisualState {
    let output = fixture.output_id();
    let window = fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    let scene = fixture.state_mut().scene_at(output, target);
    let drawn = scene
        .windows
        .iter()
        .find(|w| w.window == window)
        .expect("the window drawn");
    let rest = fixture.state().windows().rect(id).expect("its frame");
    drawn
        .visual
        .clone()
        .unwrap_or_else(|| crate::fx::VisualState::identity(rest))
}

fn after_ms(t: koke_time::MonoTime, ms: u64) -> koke_time::MonoTime {
    t.checked_add(std::time::Duration::from_millis(ms))
        .expect("a time")
}

/// CP-M4-4 R2's review: the user's move of a window during grid's crossfade ends the
/// crossfade as the move starts (a place at once, as a snap's): the window follows the
/// pointer where it rests, not drawn on the crossfade's way behind it.
#[test]
fn a_drag_ends_the_crossfade_on_its_way() {
    let (mut fixture, _client, _toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    let start = crossfading(&mut fixture, id, rect(400.0, 300.0, 64.0, 48.0));
    let on_its_way = look_at(&mut fixture, id, after_ms(start, 150));
    assert!(on_its_way.crossfade.is_some(), "{on_its_way:?}");

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (110.0, 110.0),
        &[(130.0, 120.0), (150.0, 130.0)],
    );
    let rest = window_rect(&fixture);
    assert_eq!(
        rest,
        rect(140.0, 120.0, 64.0, 48.0),
        "it followed the pointer"
    );
    let dragged = look_at(&mut fixture, id, after_ms(start, 160));
    assert_eq!(dragged.crossfade, None, "{dragged:?}");
    assert_eq!(dragged.drawn, rest, "where it rests");
    fixture.button(BTN_LEFT, false);
}

/// CP-M4-4 R2's review: a snapped window the user drags out of its snap during grid's
/// crossfade (`unsnap`, which no command seeds) is drawn under the pointer, its crossfade
/// ended.
#[test]
fn an_unsnap_ends_the_crossfade_on_its_way() {
    let (mut fixture, _client, _toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    let usable = rect(0.0, 0.0, 1280.0, 800.0);
    let mut batch = crate::app::arrange::Batch::default();
    fixture.state_mut().snap_to(
        id,
        rect(0.0, 0.0, 640.0, 800.0),
        (OutputId(0), usable),
        rect(100.0, 100.0, 64.0, 48.0),
        &mut batch,
    );
    fixture.state_mut().commit_batch(batch);
    if let Some(due) = fixture.state().txn_deadline() {
        fixture.state_mut().apply_due_batches(due);
    }
    assert!(fixture.state().windows().is_snapped(id));
    // Its client keeps its size: the snap put it in the zone's corner.
    assert_eq!(window_rect(&fixture).origin(), Point::new(0.0, 0.0));
    let start = crossfading(&mut fixture, id, rect(400.0, 300.0, 64.0, 48.0));

    let path: Vec<(f64, f64)> = (1..=6)
        .map(|i| (10.0 + 40.0 * f64::from(i), 300.0))
        .collect();
    mod_press(&mut fixture, BTN_LEFT, (10.0, 10.0), &path);
    assert!(!fixture.state().windows().is_snapped(id), "out of its snap");
    let dragged = look_at(&mut fixture, id, after_ms(start, 150));
    assert_eq!(dragged.crossfade, None, "{dragged:?}");
    assert_eq!(dragged.drawn, window_rect(&fixture), "where it rests");
    fixture.button(BTN_LEFT, false);
}

/// J-1255: a window the user drags to another output while its group slides on the output
/// it left is drawn where it rests on the new one: it leaves the slide (as a place on
/// another output does, CP-M4-3 Q2-3).
#[test]
fn a_window_dragged_to_another_output_during_a_slide_leaves_it() {
    use koke_time::Clock as _;

    use crate::fx::{EffectKind, GroupSwitch, TransitionSpec};

    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(1100.0, 100.0, 64.0, 48.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let size = fixture
        .state()
        .output_frame(left)
        .expect("a frame")
        .logical_rect()
        .to_f64()
        .size();
    let start = crate::app::clock::MonotonicClock.now();
    let spec = TransitionSpec {
        effect: EffectKind::Slide,
        duration: std::time::Duration::from_millis(300),
        curve: koke_anim::Curve::Linear,
        params: None,
    };
    fixture.state_mut().fx_mut().slide(
        GroupSwitch {
            output: left,
            cells: (1, 0),
            size,
            hidden: Vec::new(),
            shown: vec![id],
            stays: Vec::new(),
        },
        &spec,
        start,
    );

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (1110.0, 110.0),
        &[(1300.0, 110.0), (1500.0, 120.0)],
    );
    let rest = window_rect(&fixture);
    assert_eq!(
        fixture.state().windows().output_of(id),
        Some(right),
        "{rest:?}"
    );
    let target = after_ms(start, 100);
    let scene = fixture.state_mut().scene_at(right, target);
    let drawn = scene.windows[0]
        .visual
        .as_ref()
        .map_or(rest, |visual| visual.drawn);
    assert_eq!(drawn, rest, "not on the left output's wall");
    fixture.button(BTN_LEFT, false);
}

/// m7-plan 4.4: the effects that follow a move learn how fast the pointer takes the window,
/// from the input's times: 10 px a millisecond while it holds the window and at the release;
/// a cancel (the policy's) hands them none.
#[test]
fn a_move_hands_its_pointer_velocity_to_the_effects_that_follow_it() {
    use super::velocity::FollowPhase;
    let (mut fixture, _client, _) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    let path = [(120.0, 110.0), (130.0, 110.0), (140.0, 110.0)];
    let fast = |v: [f64; 2]| (v[0] - 10_000.0).abs() < 1.0 && v[1].abs() < 1.0;

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &path);
    let held = fixture.state().interaction_following(id).expect("held");
    assert!(
        held.phase == FollowPhase::Held && fast(held.velocity),
        "{held:?}"
    );
    fixture.button(BTN_LEFT, false);
    let released = fixture.state().interaction_following(id).expect("released");
    assert!(
        released.phase == FollowPhase::Released && fast(released.velocity),
        "{released:?}"
    );

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (150.0, 110.0),
        &[(160.0, 110.0), (170.0, 110.0)],
    );
    fixture.state_mut().cancel_interactive(id);
    let cancelled = fixture
        .state()
        .interaction_following(id)
        .expect("cancelled");
    assert_eq!(
        (cancelled.phase, cancelled.velocity),
        (FollowPhase::Cancelled, [0.0, 0.0])
    );
    fixture.button(BTN_LEFT, false);
}

/// A declared effect that follows a move (or `source`'s resize): user channel 1 bound to its
/// X through a map (100 px is 1), resting at 0 on a smooth spring; the frame draws it as the
/// rotation.
fn following_effect(source: koke_ui::BindingSource) -> crate::fx::declared::DeclaredEffect {
    use koke_ui::{Animation, InputComponent, SpringSpec, Stage};

    use crate::fx::declared::kir::Kir;
    use crate::fx::declared::{
        BindingParts, CaseParts, Channel, DeclaredEffect, EffectParts, Kind, Motion, Output,
        ProgramParts, Source, ValueParts,
    };

    let mut start = Kir::new(2, 0);
    let zero = start.constant(0.0);
    start.store(0, zero);
    start.store(1, zero);
    let mut frame = Kir::new(1, 1);
    let value = frame.input(0);
    frame.store(0, value);
    let parts = EffectParts {
        kinds: vec![Kind::Move],
        atoms: Vec::new(),
        cases: vec![CaseParts {
            mask: 0,
            start: ProgramParts {
                code: start.bytes("start"),
                inputs: Vec::new(),
            },
            values: vec![ValueParts {
                channel: Channel::User(1),
                precision: koke_ui::animate::Precision::Fraction,
                from: 0,
                to: 1,
                velocity: None,
                motion: Motion::Animation(Animation::Spring(SpringSpec::SMOOTH)),
            }],
            frame: ProgramParts {
                code: frame.bytes("frame"),
                inputs: vec![Source::Driven(0)],
            },
            outputs: vec![Output::Rotation],
        }],
        reach: 0.0,
        fallback: None,
        bindings: vec![BindingParts {
            channel: Channel::User(1),
            source,
            component: InputComponent::X,
            stages: vec![Stage::Map {
                in0: 0.0,
                in1: 100.0,
                out0: 0.0,
                out1: 1.0,
            }],
        }],
        shader: None,
    };
    DeclaredEffect::compile(5, 1, parts).expect("the effect compiles")
}

/// m7-plan 4.4's Interaction (E4; J-6146): a window's declared effect bound to the move holds
/// its channel where the move is (30 px: 0.3) while the pointer holds the window, and returns
/// from the release at the release's velocity (10,000 px a second: 100 a second), read as the
/// move ends, so that it first goes on up; a cancel returns it still, so that it goes down.
#[test]
fn a_move_holds_the_declared_effect_and_releases_it_at_its_velocity() {
    use koke_time::{Clock as _, MonoTime};

    use crate::app::clock::MonotonicClock;
    use crate::fx::declared::{Kind, StartContext};
    use crate::fx::{DeclaredChoice, TransitionChoice};

    for cancel in [false, true] {
        let (mut fixture, _client, _) = one_window_at(100.0, 100.0);
        let id = only_window(&fixture);
        let output = fixture.output_id();
        let rest = window_rect(&fixture);
        let state = fixture.state_mut();
        state
            .fx_mut()
            .declare_effect(following_effect(koke_ui::BindingSource::WindowDrag));
        let choice = TransitionChoice::Declared(DeclaredChoice {
            effect: 5,
            otherwise: Box::new(TransitionChoice::AtOnce),
            timing: None,
            context: Some(Box::new(StartContext::new(Kind::Move, true, rest, rest))),
        });
        state.fx_mut().show(id, &choice, MonotonicClock.now());
        let path = [(120.0, 110.0), (130.0, 110.0), (140.0, 110.0)];
        mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &path);
        let rotation = |fixture: &mut Fixture, t: MonoTime| {
            let rest = window_rect(fixture);
            let fx = fixture.state_mut().fx_mut();
            fx.begin_frame(output, t);
            fx.sample(output, id, rest, t).rotation
        };
        let held = rotation(&mut fixture, MonotonicClock.now());
        assert!((held - 0.3).abs() < 1e-9, "held at the move: {held}");
        if cancel {
            fixture.state_mut().cancel_interactive(id);
        } else {
            fixture.button(BTN_LEFT, false);
        }
        let ended = MonotonicClock.now();
        let soon = ended
            .checked_add(std::time::Duration::from_millis(30))
            .unwrap();
        let after = rotation(&mut fixture, soon);
        if cancel {
            assert!(after < held, "still: it heads back at once ({after})");
            fixture.button(BTN_LEFT, false);
        } else {
            assert!(
                after > held,
                "at the release's velocity: on up first ({after})"
            );
        }
    }
}

/// A resize's reading is the window's size from the resize's start, and its velocity the
/// size's rate (as the decorations' `WindowResize` reads it): a resize from the left edge
/// that widens the window as the pointer goes left holds a growing value, and the release
/// carries it on up first, not back down at the pointer's leftward speed.
#[test]
fn a_resize_from_the_left_edge_releases_at_the_rate_its_size_grows() {
    use koke_time::{Clock as _, MonoTime};

    use crate::app::clock::MonotonicClock;
    use crate::fx::declared::{Kind, StartContext};
    use crate::fx::{DeclaredChoice, TransitionChoice};

    let (mut fixture, mut client, toplevel) = one_window_at(100.0, 100.0);
    let id = only_window(&fixture);
    let output = fixture.output_id();
    let rest = window_rect(&fixture);
    let state = fixture.state_mut();
    state
        .fx_mut()
        .declare_effect(following_effect(koke_ui::BindingSource::WindowResize));
    let choice = TransitionChoice::Declared(DeclaredChoice {
        effect: 5,
        otherwise: Box::new(TransitionChoice::AtOnce),
        timing: None,
        context: Some(Box::new(StartContext::new(Kind::Move, true, rest, rest))),
    });
    state.fx_mut().show(id, &choice, MonotonicClock.now());
    // The top-left quarter: the left and top edges move.
    let path = [(100.0, 105.0), (90.0, 105.0), (80.0, 105.0)];
    mod_press(&mut fixture, BTN_RIGHT, (110.0, 105.0), &path);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    take_size(&mut fixture, &mut client, toplevel, serial, configure.size);
    let rotation = |fixture: &mut Fixture, t: MonoTime| {
        let rest = window_rect(fixture);
        let fx = fixture.state_mut().fx_mut();
        fx.begin_frame(output, t);
        fx.sample(output, id, rest, t).rotation
    };
    let held = rotation(&mut fixture, MonotonicClock.now());
    assert!((held - 0.3).abs() < 1e-9, "held at the size: {held}");
    fixture.button(BTN_RIGHT, false);
    let soon = MonotonicClock
        .now()
        .checked_add(std::time::Duration::from_millis(30))
        .unwrap();
    let after = rotation(&mut fixture, soon);
    assert!(
        after > held,
        "at the size's rate: on up first ({after} after {held})"
    );
}

#[test]
fn a_policy_warp_cannot_steer_an_interactive_move_or_resize() {
    use koke_policy::contract::{Command, Point};
    for button in [BTN_LEFT, BTN_RIGHT] {
        let (mut fixture, _client, _) = one_window_at(100.0, 100.0);
        mod_press(&mut fixture, button, (110.0, 110.0), &[]);
        assert!(fixture.state().interactive.is_active());
        let before = fixture.state().pointer_location();
        fixture
            .state_mut()
            .apply_commands(vec![Command::WarpCursor(Point { x: 400.0, y: 300.0 })], 6);
        assert_eq!(fixture.state().pointer_location(), before);
        fixture.button(button, false);
    }
}
