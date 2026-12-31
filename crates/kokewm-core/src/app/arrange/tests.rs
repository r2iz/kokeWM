// SPDX-License-Identifier: GPL-3.0-or-later
//! The window states and the batches that wait for new sizes against the headless fixture
//! (m2-plan 5, stage 1, A4): maximize and back, a place with a new size, the 100 ms
//! deadline, the client's requests and the policy's bindings.

use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_policy::contract::{
    self, ChangeReason, Command, Event, GridCell, GroupDecl, GroupId, HeadIdentity, HoverCause,
    PolicyOutputId, WindowState,
};
use koke_time::MonoTime;

use crate::app::policy::bridge::{self, Effect, Placement};
use crate::app::transitions::TransitionChoice;
use crate::decor::Mode;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient, ToplevelConfigure};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    BTN_RIGHT, KEY_DOWN, KEY_F, KEY_LEFTALT, KEY_LEFTMETA, KEY_TAB, KEY_UP,
};
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::ops::{WindowMode, WmOp};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
}

/// The ids of the windows, in the order they were added.
fn window_ids(fixture: &Fixture) -> Vec<WindowId> {
    fixture.state().windows().iter().map(|(id, _)| id).collect()
}

/// Where window `id`'s geometry is, as the window manager has it.
fn rect_of(fixture: &Fixture, id: WindowId) -> Rect<f64, GlobalLogical> {
    fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| w.id == id)
        .expect("a mapped window")
        .rect
}

/// The frontmost window.
fn front(fixture: &Fixture) -> WindowId {
    fixture.state().windows().world().stack[0]
}

/// Two windows of one client, both 64x48: the back one at the origin, the front one (with
/// the focus) at (32, 32). Their activation configures are acknowledged.
fn two_windows() -> (Fixture, TestClient, [ClientToplevel; 2], [WindowId; 2]) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let back = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let front = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    for toplevel in [back, front] {
        if client.is_configured(toplevel) {
            client.ack_configure_and_attach(toplevel).expect("acked");
        }
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let ids = window_ids(&fixture);
    (fixture, client, [back, front], [ids[0], ids[1]])
}

/// The configure `toplevel` received last, with its serial.
fn last_configure(client: &TestClient, toplevel: ClientToplevel) -> (u32, ToplevelConfigure) {
    *client
        .configures(toplevel)
        .last()
        .expect("a configure was received")
}

/// Acknowledges the latest configure of `toplevel` and commits a buffer of its size.
fn take_configured_size(client: &mut TestClient, toplevel: ClientToplevel) {
    let (serial, configure) = last_configure(client, toplevel);
    let (width, height) = configure.size;
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
}

fn maximized(size: (i32, i32)) -> ToplevelConfigure {
    ToplevelConfigure {
        size,
        fullscreen: false,
        maximized: true,
    }
}

/// Presses Mod (Super) with `key`.
fn mod_key(fixture: &mut Fixture, key: u32) {
    fixture.key_combo(&[KEY_LEFTMETA, key]);
}

/// A maximized window that its client unmaps (a null buffer) stays maximized: the configure
/// that answers the unmapping commit (xdg-shell's initial configure again, from a state
/// Smithay reset) asks for the state and the usable area again, and it maps there.
#[test]
fn an_unmapped_maximized_window_maps_maximized_again() {
    let (mut fixture, mut client, [_, toplevel], [_, id]) = two_windows();
    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));

    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );
}

#[test]
fn a_maximized_window_moves_and_takes_its_size_in_the_same_dispatch() {
    let (mut fixture, mut client, [_, toplevel], [_, id]) = two_windows();

    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        last_configure(&client, toplevel).1,
        maximized((1280, 800)),
        "the usable part of its output"
    );
    assert_eq!(
        rect_of(&fixture, id),
        rect(32.0, 32.0, 64.0, 48.0),
        "nothing moves before the client takes the size"
    );

    take_configured_size(&mut client, toplevel);
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(
        rect_of(&fixture, id),
        rect(0.0, 0.0, 1280.0, 800.0),
        "the position and the size change with the same commit"
    );
    assert_eq!(fixture.state().txn_deadline(), None);
}

#[test]
fn a_maximize_the_client_does_not_answer_applies_after_100_ms() {
    let (mut fixture, mut client, _, [_, id]) = two_windows();
    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let deadline = fixture.state().txn_deadline().expect("a batch waits");
    let before = MonoTime::from_since_origin(deadline.since_origin() - Duration::from_millis(1));
    fixture.state_mut().apply_due_batches(before);
    assert_eq!(rect_of(&fixture, id), rect(32.0, 32.0, 64.0, 48.0));

    fixture.state_mut().apply_due_batches(deadline);
    assert_eq!(
        rect_of(&fixture, id),
        rect(0.0, 0.0, 64.0, 48.0),
        "placed without the size its client did not take"
    );
    assert_eq!(fixture.state().txn_deadline(), None);
}

#[test]
fn the_batch_waits_for_the_configure_that_asked_for_the_size() {
    let (mut fixture, mut client, [_, toplevel], [_, id]) = two_windows();
    // Focusing the other window sends this one a configure it does not acknowledge yet.
    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let older = last_configure(&client, toplevel).0;
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_ne!(last_configure(&client, toplevel).0, older);

    client.ack_configure(toplevel, older).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: 1280,
                height: 800,
            },
        )
        .expect("committed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        rect_of(&fixture, id).origin(),
        Point::new(32.0, 32.0),
        "an older configure's commit is not the maximize"
    );

    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
}

#[test]
fn a_restored_window_goes_back_where_it_was_at_its_size() {
    let (mut fixture, mut client, [_, toplevel], [_, id]) = two_windows();
    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    mod_key(&mut fixture, KEY_DOWN);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        last_configure(&client, toplevel).1,
        ToplevelConfigure {
            size: (64, 48),
            fullscreen: false,
            maximized: false
        }
    );
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(32.0, 32.0, 64.0, 48.0));

    mod_key(&mut fixture, KEY_DOWN);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        !client.is_configured(toplevel),
        "a window of its own size is left as it is"
    );
}

#[test]
fn a_place_with_a_new_size_and_its_stacking_wait_for_the_commit() {
    let (mut fixture, mut client, [back, _], [back_id, front_id]) = two_windows();

    fixture.state_mut().apply_batch(vec![
        Effect::Wm(WmOp::Place(back_id, rect(200.0, 100.0, 300.0, 200.0))),
        Effect::Wm(WmOp::Raise(back_id)),
    ]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, back).1.size, (300, 200));
    assert_eq!(rect_of(&fixture, back_id), rect(0.0, 0.0, 64.0, 48.0));
    assert_eq!(front(&fixture), front_id, "the raise waits with the place");

    take_configured_size(&mut client, back);
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, back_id), rect(200.0, 100.0, 300.0, 200.0));
    assert_eq!(front(&fixture), back_id);
}

#[test]
fn a_move_and_a_raise_without_a_new_size_apply_at_once() {
    let (mut fixture, _client, _, [back_id, _]) = two_windows();

    fixture.state_mut().apply_batch(vec![
        Effect::Wm(WmOp::Place(back_id, rect(200.0, 100.0, 64.0, 48.0))),
        Effect::Wm(WmOp::Raise(back_id)),
    ]);

    assert_eq!(rect_of(&fixture, back_id), rect(200.0, 100.0, 64.0, 48.0));
    assert_eq!(front(&fixture), back_id);
    assert_eq!(fixture.state().txn_deadline(), None);
}

/// A place on a third of a px (a px of an output at scale 1.5) keeps the window's size though
/// its rectangle's edges round it (64 there is 64.00000000000001): the client is asked for
/// nothing and the window goes there at once.
#[test]
fn a_move_to_a_fraction_of_a_px_is_no_new_size() {
    let (mut fixture, mut client, [back, _], [back_id, _]) = two_windows();
    let there = rect(100.0 / 1.5, 100.0 / 1.5, 64.0, 48.0);
    assert_ne!(
        there.size(),
        Size::new(64.0, 48.0).expect("a size"),
        "the premise: the edges round the size"
    );
    let asked = client.configures(back).len();

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(back_id, there)));

    assert_eq!(rect_of(&fixture, back_id).origin(), there.origin());
    assert_eq!(fixture.state().txn_deadline(), None);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.configures(back).len(), asked);
}

#[test]
fn a_clients_maximize_request_goes_the_policys_way() {
    let (mut fixture, mut client, [_, toplevel], [_, id]) = two_windows();

    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    let told = fixture.state().policy_events().iter().any(|e| {
        matches!(e, Event::WindowChanged { info, reason: ChangeReason::Client, snap_zone: None, overview: None }
            if info.state == WindowState::Maximized)
    });
    assert!(told, "the policy is told the client maximized its window");

    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(32.0, 32.0, 64.0, 48.0));
}

#[test]
fn unmaximize_and_unfullscreen_leave_only_their_own_state() {
    let (mut fixture, mut client, [_, toplevel], _) = two_windows();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(
        last_configure(&client, toplevel).1.fullscreen,
        "a fullscreen window stays fullscreen, and is answered"
    );
    assert!(client.is_configured(toplevel));
}

#[test]
fn a_maximize_request_before_the_initial_commit_comes_with_the_initial_configure() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.is_configured(toplevel));

    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.last_configure(toplevel),
        Some(maximized((1280, 800)))
    );

    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&fixture)[0];
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
}

#[test]
fn a_maximized_window_follows_its_output() {
    let (mut fixture, mut client, [_, toplevel], _) = two_windows();
    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1920, 1200).expect("a valid size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("a valid frame");
    fixture.change_output(frame);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(last_configure(&client, toplevel).1, maximized((1920, 1200)));
}

/// A window maximized on the second output fills that output: its own, not the first. When
/// that output goes, the window fills the remaining one.
#[test]
fn a_window_maximized_on_the_second_output_fills_it() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = window_ids(&fixture)[0];
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(1300.0, 100.0, 64.0, 48.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(1280.0, 0.0, 1280.0, 800.0));

    let right = fixture.output_ids()[1];
    fixture.remove_output(right);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
}

#[test]
fn a_minimized_window_goes_and_alt_tab_brings_it_back() {
    let (mut fixture, mut client, [_, toplevel], [back_id, front_id]) = two_windows();

    client.set_minimized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let shown: Vec<WindowId> = fixture
        .state()
        .windows()
        .shown()
        .map(|(id, _, _)| id)
        .collect();
    assert_eq!(shown, [back_id], "the minimized window is not drawn");
    assert_eq!(fixture.state().window_focus(), Some(back_id));

    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(fixture.state().window_focus(), Some(front_id));
    assert_eq!(front(&fixture), front_id);
    assert!(
        fixture
            .state()
            .windows()
            .world()
            .windows
            .iter()
            .all(|w| !w.minimized)
    );
}

#[test]
fn alt_mod_f_makes_the_focused_window_fullscreen_and_back() {
    let (mut fixture, mut client, [_, toplevel], _) = two_windows();

    fixture.key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_F]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(last_configure(&client, toplevel).1.fullscreen);

    fixture.key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_F]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!last_configure(&client, toplevel).1.fullscreen);
}

fn fullscreen(size: (i32, i32)) -> ToplevelConfigure {
    ToplevelConfigure {
        size,
        fullscreen: true,
        maximized: false,
    }
}

fn normal(size: (i32, i32)) -> ToplevelConfigure {
    ToplevelConfigure {
        size,
        fullscreen: false,
        maximized: false,
    }
}

/// [`two_windows`], the front one moved to (100, 100).
fn front_at_100() -> (Fixture, TestClient, ClientToplevel, WindowId) {
    let (mut fixture, client, [_, toplevel], [_, id]) = two_windows();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(100.0, 100.0, 64.0, 48.0))));
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
    (fixture, client, toplevel, id)
}

/// Note 4 (2026-11-16): a fullscreen window covers its output with the commit that brings
/// the output's size, as a maximize does: its old picture is not drawn in the output's
/// corner meanwhile.
#[test]
fn a_fullscreen_window_moves_and_takes_its_size_in_the_same_dispatch() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();

    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, fullscreen((1280, 800)));
    assert_eq!(
        rect_of(&fixture, id),
        rect(100.0, 100.0, 64.0, 48.0),
        "nothing moves before the client takes the size"
    );

    take_configured_size(&mut client, toplevel);
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(fixture.state().txn_deadline(), None);
}

/// Note 4: a fullscreen the client does not answer still covers the output, at the
/// transaction's deadline.
#[test]
fn a_fullscreen_the_client_does_not_answer_applies_after_100_ms() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let deadline = fixture.state().txn_deadline().expect("a batch waits");
    let before = MonoTime::from_since_origin(deadline.since_origin() - Duration::from_millis(1));
    fixture.state_mut().apply_due_batches(before);
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));

    fixture.state_mut().apply_due_batches(deadline);
    assert_eq!(
        rect_of(&fixture, id),
        rect(0.0, 0.0, 64.0, 48.0),
        "placed without the size its client did not take"
    );
}

/// Note 3 (2026-11-16): leaving fullscreen asks for the size the window had, and puts it
/// back where it was with the commit that brings that size.
#[test]
fn leaving_fullscreen_goes_back_where_the_window_was_at_its_size() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));
    assert_eq!(
        rect_of(&fixture, id),
        rect(0.0, 0.0, 1280.0, 800.0),
        "nothing moves before the client takes the size"
    );

    take_configured_size(&mut client, toplevel);
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
    assert_eq!(fixture.state().windows().mode(id), Some(WindowMode::Normal));
}

/// Note 3: a window that started fullscreen (it has no place of its own to go back to)
/// leaves it at the size its client chooses, centered in the usable part of its output.
#[test]
fn a_window_that_started_fullscreen_leaves_it_inside_the_usable_area() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("a request");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, fullscreen((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&fixture)[0];
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, configure) = last_configure(&client, toplevel);
    assert_eq!(configure, normal((0, 0)), "the client chooses its size");
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: 640,
                height: 360,
            },
        )
        .expect("committed");
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, id), rect(320.0, 220.0, 640.0, 360.0));
}

/// Note 2 (2026-11-16): a maximized window leaves fullscreen maximized, and its unmaximize
/// still goes back to where it was before both.
#[test]
fn a_maximized_window_leaves_fullscreen_maximized_then_unmaximizes_to_its_place() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    for request in [TestClient::set_maximized, TestClient::set_fullscreen] {
        request(&mut client, toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );

    let seen = fixture.state().policy_events().len();
    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
    let told = fixture.state().policy_events()[seen..].iter().any(|e| {
        matches!(e, Event::WindowChanged { info, reason: ChangeReason::Client, .. }
            if info.state == WindowState::Maximized)
    });
    assert!(told, "the policy is told the window is maximized");

    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
}

/// Note 2: a maximize request while fullscreen keeps the window fullscreen (it is answered)
/// and is what it leaves fullscreen to; an unmaximize request takes that back.
#[test]
fn maximize_requests_while_fullscreen_change_only_what_it_leaves_to() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(toplevel), "the request is answered");
    assert_eq!(last_configure(&client, toplevel).1, fullscreen((1280, 800)));
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );

    for request in [TestClient::set_fullscreen, TestClient::unset_maximized] {
        request(&mut client, toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Fullscreen),
        "an unmaximize while fullscreen keeps it fullscreen"
    );
    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
}

/// Note 2: the policy's normal state for a fullscreen window (Alt+Mod+F's toggle) leaves
/// fullscreen to the mode the window had too.
#[test]
fn the_policys_toggle_out_of_fullscreen_goes_back_to_the_maximize() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_F]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );

    fixture.key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_F]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );

    mod_key(&mut fixture, KEY_DOWN);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
}

/// A window that asked for fullscreen before its initial configure and that the policy
/// maps normal stays where the policy put it (it has no size to be centered at yet).
#[test]
fn a_fullscreen_request_the_policy_maps_normal_keeps_the_policys_place() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&fixture)[0];
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );

    fixture.state_mut().place_new(
        id,
        Placement {
            at: Point::new(200.0, 100.0),
            size: None,
            mode: WindowMode::Normal,
            focus: true,
            decoration: Mode::Client,
            open: TransitionChoice::Configured,
            group: None,
            tiled: crate::wm::ops::TiledEdges::NONE,
        },
    );

    assert_eq!(
        fixture.state().windows().rect(id).map(|r| r.origin()),
        Some(Point::new(200.0, 100.0))
    );
    assert_eq!(fixture.state().windows().mode(id), Some(WindowMode::Normal));
}

/// The policy's maximize of a fullscreen window (Mod+Up) maximizes it, and its normal state
/// (Mod+Down) then goes back to where the window was before both.
#[test]
fn the_policys_maximize_of_a_fullscreen_window_then_normal_goes_back_to_its_place() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    mod_key(&mut fixture, KEY_UP);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().mode(id),
        Some(WindowMode::Maximized)
    );

    mod_key(&mut fixture, KEY_DOWN);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
}

/// A fullscreen its client leaves before it took the fullscreen size ends where the window
/// was, at its size, whichever configure the client acknowledges.
#[test]
fn a_fullscreen_left_before_it_was_taken_ends_where_the_window_was() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));

    take_configured_size(&mut client, toplevel);
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
    assert_eq!(fixture.state().windows().mode(id), Some(WindowMode::Normal));
    assert_eq!(fixture.state().txn_deadline(), None);
}

/// A window that asked to be maximized, then fullscreen, before its initial configure
/// leaves fullscreen maximized.
#[test]
fn a_window_that_started_maximized_and_fullscreen_leaves_fullscreen_maximized() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_maximized(toplevel).expect("a request");
    client.set_fullscreen(toplevel).expect("a request");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, fullscreen((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&fixture)[0];

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
}

/// CXM2-1: a second fullscreen request naming another output of the same size, sent before
/// the client answered the first, ends on that output, whether the client commits the latest
/// configure or lets the batches' deadline pass.
#[test]
fn a_second_fullscreen_on_another_output_before_the_answer_ends_there() {
    for answered in [true, false] {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let id = window_ids(&fixture)[0];
        client
            .set_fullscreen_on(toplevel, "fixture-2")
            .expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .set_fullscreen_on(toplevel, "fixture-1")
            .expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        if answered {
            take_configured_size(&mut client, toplevel);
            fixture.dispatch_requests(&client).expect("dispatched");
            assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));
        }
        while let Some(deadline) = fixture.state().txn_deadline() {
            fixture.state_mut().apply_due_batches(deadline);
        }
        let at = rect_of(&fixture, id);
        assert_eq!(
            (at.left(), at.top()),
            (0.0, 0.0),
            "answered: {answered}: it covers the output it named last"
        );
    }
}

/// CXMR-1: a second fullscreen naming another output of the same size, sent after the
/// client acked the first configure but before it committed it, ends on that output too,
/// whether the client commits the latest configure or lets the batches' deadline pass.
#[test]
fn a_second_fullscreen_after_the_first_was_acked_but_not_committed_ends_there() {
    let ends = [true, false].map(|committed| {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let id = window_ids(&fixture)[0];
        client
            .set_fullscreen_on(toplevel, "fixture-2")
            .expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let (first, _) = last_configure(&client, toplevel);
        client.ack_configure(toplevel, first).expect("acked");
        fixture.dispatch_requests(&client).expect("dispatched");
        client
            .set_fullscreen_on(toplevel, "fixture-1")
            .expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        if committed {
            let (latest, configure) = last_configure(&client, toplevel);
            if latest != first {
                client.ack_configure(toplevel, latest).expect("acked");
            }
            let (width, height) = configure.size;
            client
                .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
                .expect("committed");
            fixture.dispatch_requests(&client).expect("dispatched");
        }
        while let Some(deadline) = fixture.state().txn_deadline() {
            fixture.state_mut().apply_due_batches(deadline);
        }
        let at = rect_of(&fixture, id);
        (committed, at.left(), at.top())
    });
    assert_eq!(
        ends,
        [(true, 0.0, 0.0), (false, 0.0, 0.0)],
        "it covers the output it named last, committed or past the deadline"
    );
}

/// CXM2-2: a window entering fullscreen again before its client took the configure that
/// left it leaves the second time to its own place and size, not to the fullscreen rect.
#[test]
fn a_fullscreen_entered_again_before_its_leave_was_taken_leaves_to_the_windows_place() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
}

/// CXM2-2's maximize: a window maximized again before its client took the configure that
/// unmaximized it unmaximizes the second time to its own place and size.
#[test]
fn a_maximize_again_before_its_unmaximize_was_taken_goes_back_to_the_windows_place() {
    let (mut fixture, mut client, toplevel, id) = front_at_100();
    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((64, 48)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 100.0, 64.0, 48.0));
}

/// CXM2-3: a window that asked to be maximized, then fullscreen, then to leave fullscreen,
/// all before its initial commit, starts maximized.
#[test]
fn a_window_that_left_fullscreen_before_its_initial_commit_starts_maximized() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_maximized(toplevel).expect("a request");
    client.set_fullscreen(toplevel).expect("a request");
    client.unset_fullscreen(toplevel).expect("a request");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, maximized((1280, 800)));
}

/// MF-v (CXM2-2's `going_back`): a window that started fullscreen leaves it centered (it had
/// no place of its own); a maximize and unmaximize after that go back to where it is then, at
/// its size, not to where it was before its first commit.
#[test]
fn a_window_that_started_fullscreen_unmaximizes_to_where_it_left_fullscreen() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("a request");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&fixture)[0];

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, _) = last_configure(&client, toplevel);
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: 640,
                height: 360,
            },
        )
        .expect("committed");
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, id), rect(320.0, 220.0, 640.0, 360.0));

    client.set_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((640, 360)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(320.0, 220.0, 640.0, 360.0));
}

/// MF-v: the same with a fullscreen again in place of the maximize: it leaves the second
/// fullscreen to where it left the first, at its size.
#[test]
fn a_window_that_started_fullscreen_leaves_a_second_fullscreen_to_its_place() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("a request");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = window_ids(&fixture)[0];

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, _) = last_configure(&client, toplevel);
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: 640,
                height: 360,
            },
        )
        .expect("committed");
    fixture.dispatch_requests(&client).expect("dispatched");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(100.0, 60.0, 640.0, 360.0))));
    assert_eq!(rect_of(&fixture, id), rect(100.0, 60.0, 640.0, 360.0));

    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1, normal((640, 360)));
    take_configured_size(&mut client, toplevel);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect_of(&fixture, id), rect(100.0, 60.0, 640.0, 360.0));
}

// --- What applies without the policy's batch tells the focus it moves (HOVER#4). ---

/// Three windows of one client on the left of two outputs, each output showing its own
/// group (the left one group 1, theirs): `b` at (100, 100) with the pointer on it (told),
/// `c` at (300, 100), and `a` at `a_x`, mapped last (it has the focus; `c` is next in the
/// focus history). All 64x48.
struct ThreeOnTheLeft {
    fixture: Fixture,
    client: TestClient,
    a_toplevel: ClientToplevel,
    c_toplevel: ClientToplevel,
    ids: [WindowId; 3],
    right_x: f64,
}

impl ThreeOnTheLeft {
    fn new(a_x: impl FnOnce(f64) -> f64) -> Self {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let mut toplevels = Vec::new();
        for _ in 0..3 {
            let toplevel = fixture
                .map_toplevel(&mut client)
                .expect("a mapped toplevel");
            if client.is_configured(toplevel) {
                client.ack_configure_and_attach(toplevel).expect("acked");
            }
            fixture.roundtrip(&mut client).expect("a roundtrip");
            toplevels.push(toplevel);
        }
        let [b, c, a] = window_ids(&fixture)[..] else {
            panic!("three windows");
        };
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let right_x = fixture
            .state()
            .output_frame(right)
            .expect("a frame")
            .logical_rect()
            .to_f64()
            .left();
        let group = |id: u32, connector: &str| GroupDecl {
            id: GroupId(id),
            name: format!("{id}"),
            output: Some(HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: connector.into(),
            }),
            cell: Some(GridCell { column: 0, row: 0 }),
        };
        let mut commands = vec![Command::DeclareGroups(vec![
            group(1, "fixture-1"),
            group(3, "fixture-2"),
        ])];
        for (id, x) in [(b, 100.0), (c, 300.0), (a, a_x(right_x))] {
            commands.push(Command::SetGroup {
                id: bridge::policy_window(id),
                group: Some(GroupId(1)),
            });
            commands.push(placed(id, x, 64.0, 48.0));
        }
        for (output, group) in [(left, 1), (right, 3)] {
            commands.push(Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(group),
                transition: None,
            });
        }
        fixture.state_mut().apply_commands(commands, 5);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(fixture.state().window_focus(), Some(a));
        fixture.pointer_at(120.0, 120.0);
        assert_eq!(
            hovers_since(&fixture, 0).last(),
            Some(&(Some(b), HoverCause::Motion))
        );
        Self {
            fixture,
            client,
            a_toplevel: toplevels[2],
            c_toplevel: toplevels[1],
            ids: [a, b, c],
            right_x,
        }
    }

    fn told(&self) -> usize {
        self.fixture.state().policy_events().len()
    }
}

/// The policy's place of window `id` at (`x`, 100) at size `w`x`h`.
fn placed(id: WindowId, x: f64, w: f64, h: f64) -> Command {
    Command::Place {
        id: bridge::policy_window(id),
        rect: contract::Rect {
            x,
            y: 100.0,
            width: w,
            height: h,
        },
        transition: None,
    }
}

/// The focus changes the policy was told since event `from`.
fn focus_told_since(fixture: &Fixture, from: usize) -> Vec<Event> {
    fixture.state().policy_events()[from..]
        .iter()
        .filter(|event| matches!(event, Event::FocusChanged(_)))
        .cloned()
        .collect()
}

/// The windows under the pointer the policy was told since event `from`, and why.
fn hovers_since(fixture: &Fixture, from: usize) -> Vec<(Option<WindowId>, HoverCause)> {
    fixture.state().policy_events()[from..]
        .iter()
        .filter_map(|event| match event {
            Event::PointerHover { window, cause, .. } => Some((window.map(bridge::window), *cause)),
            _ => None,
        })
        .collect()
}

/// HOVER#4: the policy places the focused `a` onto the other output, whose group hides it,
/// with a new size its client does not take: at the batch's deadline the focus steps aside to
/// `c`, and that is told as the policy's batches tell it (the policy, the keyboard, and one
/// motion within the unfocused window under the pointer).
#[test]
fn a_deadline_batch_that_moves_the_focus_tells_it() {
    let mut s = ThreeOnTheLeft::new(|_| 500.0);
    let [a, b, c] = s.ids;
    let from = s.told();
    let away = placed(a, s.right_x + 100.0, 128.0, 96.0);
    s.fixture.state_mut().apply_commands(vec![away], 5);
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");
    assert_eq!(s.fixture.state().window_focus(), Some(a), "the batch waits");
    let deadline = s.fixture.state().txn_deadline().expect("a batch waits");

    let ((), log) = capture(|| {
        s.fixture.state_mut().apply_due_batches(deadline);
        s.fixture.roundtrip(&mut s.client).expect("a roundtrip");
    });

    assert_eq!(s.fixture.state().window_focus(), Some(c));
    assert_eq!(
        focus_told_since(&s.fixture, from),
        [Event::FocusChanged(Some(bridge::policy_window(c)))]
    );
    assert_eq!(s.client.keyboard_focus(), Some(s.c_toplevel.into()));
    let from = s.told();
    s.fixture.pointer_at(122.0, 122.0);
    s.fixture.pointer_at(124.0, 124.0);
    assert_eq!(
        hovers_since(&s.fixture, from),
        [(Some(b), HoverCause::MotionUnfocused)]
    );
    assert!(
        log.lines("a motion of the pointer was observed inside a policy batch")
            .is_empty()
    );
}

/// ELH-R1 of chapter 151's CP2 review and the user's answer to it (J-12670): the client of the
/// focused `a` grows it past the line between the outputs, onto the output whose ワークスペース
/// hides it (a user's resize across monitors commits so too): the focus does not step aside,
/// and the keyboard stays with `a`. The window manager's rules allow a focus hidden by its own
/// size until the focus is next settled (`wm::Windows::verify_invariants`). The policy is told
/// the new geometry (`GeometryTaken`), and the SDK's `GroupWorkspaces` takes the window into
/// the ワークスペース shown there, where it is shown with the focus, as before chapter 151.
#[test]
fn a_window_hidden_by_its_own_resize_keeps_the_focus() {
    let mut s = ThreeOnTheLeft::new(|right_x| right_x - 40.0);
    let [a, ..] = s.ids;
    let from = s.told();
    assert_eq!(s.fixture.state().window_focus(), Some(a));

    let a_toplevel = s.a_toplevel;
    s.client
        .attach_shm(
            a_toplevel,
            ShmContents::SizedPattern {
                width: 200,
                height: 48,
            },
        )
        .expect("a wider buffer");
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");

    assert!(
        !s.fixture.state().windows().is_shown(a),
        "the premise: the output it is on now shows another ワークスペース"
    );
    assert_eq!(
        focus_told_since(&s.fixture, from),
        [],
        "the resize moves no focus"
    );
    assert_eq!(s.fixture.state().window_focus(), Some(a));
    assert_eq!(s.client.keyboard_focus(), Some(a_toplevel.into()));

    let regroup = Command::SetGroup {
        id: bridge::policy_window(a),
        group: Some(GroupId(3)),
    };
    s.fixture.state_mut().apply_commands(vec![regroup], 5);
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");

    assert!(s.fixture.state().windows().is_shown(a));
    assert_eq!(s.fixture.state().window_focus(), Some(a));
    assert_eq!(focus_told_since(&s.fixture, from), []);
    assert_eq!(s.client.keyboard_focus(), Some(a_toplevel.into()));
    s.fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("a shown focus");
}

/// PN-1 of chapter 151's CP3 review (J-12670 with the window manager's note present): the
/// client of the focused `a` grows it onto the output whose ワークスペース hides it, and the
/// focus stays (noted as hidden by its own size); then the policy places `a` further right at
/// that size, which hides it as well but is not its own size. The batch settles the focus,
/// which steps aside to `c`, and the rules hold: the note allows only the hide the size made
/// (red without the batch's settle: the rules' check breaks with the note present).
#[test]
fn a_place_after_the_own_resize_hides_the_focus_settles_it() {
    let mut s = ThreeOnTheLeft::new(|right_x| right_x - 40.0);
    let [a, _, c] = s.ids;
    let a_toplevel = s.a_toplevel;
    s.client
        .attach_shm(
            a_toplevel,
            ShmContents::SizedPattern {
                width: 200,
                height: 48,
            },
        )
        .expect("a wider buffer");
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");
    assert!(
        !s.fixture.state().windows().is_shown(a),
        "the premise: hidden by its own size"
    );
    assert_eq!(s.fixture.state().window_focus(), Some(a), "the premise");
    s.fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("the premise: the own-size note allows this hidden focus");

    let further = placed(a, s.right_x + 100.0, 200.0, 48.0);
    s.fixture.state_mut().apply_commands(vec![further], 5);
    assert_eq!(
        s.fixture.state().txn_deadline(),
        None,
        "the premise: the place is at the window's size, applied at once"
    );
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");

    assert!(
        !s.fixture.state().windows().is_shown(a),
        "the premise: hidden there too"
    );
    s.fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("the invariants hold");
    assert_eq!(s.fixture.state().window_focus(), Some(c));
}

/// J-12670 with the user's resize (FP-5 of chapter 151's CP2 verification): Mod+right-drag
/// grows the focused `a` across the line between the outputs, onto the one whose ワークスペース
/// hides it. While the button is held, the focus stays with `a`; at the release the focus is
/// settled, as at the end of every move or resize, and steps aside to `c` while `a` is still
/// hidden (the policy here takes it into no ワークスペース). The release tells that step: the
/// policy hears `FocusChanged` for `c` and the keyboard goes to `c` with it.
#[test]
fn a_window_still_hidden_by_the_users_resize_loses_the_focus_at_the_release() {
    let mut s = ThreeOnTheLeft::new(|right_x| right_x - 40.0);
    let [a, _, c] = s.ids;
    let from = s.told();
    let a_toplevel = s.a_toplevel;
    let x = s.right_x;

    s.fixture.key(KEY_LEFTMETA, true);
    s.fixture.pointer_at(x + 10.0, 140.0);
    s.fixture.button(BTN_RIGHT, true);
    s.fixture.key(KEY_LEFTMETA, false);
    s.fixture.pointer_at(x + 146.0, 140.0);
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");
    let (serial, configure) = *s.client.configures(a_toplevel).last().expect("a configure");
    assert_eq!(configure.size, (200, 48));
    s.client.ack_configure(a_toplevel, serial).expect("acked");
    s.client
        .attach_shm(
            a_toplevel,
            ShmContents::SizedPattern {
                width: 200,
                height: 48,
            },
        )
        .expect("the new size");
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");

    assert!(
        !s.fixture.state().windows().is_shown(a),
        "the premise: hidden by its new size"
    );
    assert_eq!(s.fixture.state().window_focus(), Some(a), "while held");
    assert_eq!(focus_told_since(&s.fixture, from), []);

    let at_release = s.told();
    s.fixture.button(BTN_RIGHT, false);
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");

    assert_eq!(s.fixture.state().window_focus(), Some(c), "at the release");
    assert_eq!(
        focus_told_since(&s.fixture, at_release),
        [Event::FocusChanged(Some(bridge::policy_window(c)))]
    );
    assert_eq!(s.client.keyboard_focus(), Some(s.c_toplevel.into()));
    s.fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("the invariants hold");
}

/// A place back at the size a window has, while an older batch still waits for the window to
/// take another: it waits on a configure of its own (asking for that size again), so the
/// older batch's place applies first and cannot take the window back from it.
#[test]
fn a_place_at_the_shown_size_waits_behind_an_older_resize() {
    let (mut fixture, mut client, [_, toplevel], [_, id]) = two_windows();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 640.0, 400.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(5.0, 5.0, 64.0, 48.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        last_configure(&client, toplevel).1.size,
        (64, 48),
        "asked for its size again"
    );
    assert_eq!(rect_of(&fixture, id), rect(32.0, 32.0, 64.0, 48.0));

    take_configured_size(&mut client, toplevel);
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(rect_of(&fixture, id), rect(5.0, 5.0, 64.0, 48.0));
    assert_eq!(fixture.state().txn_deadline(), None);
}
