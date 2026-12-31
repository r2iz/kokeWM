// SPDX-License-Identifier: GPL-3.0-or-later
//! The size modes a move changes, against the headless fixture (the user's request of
//! 2026-10-07): a drop at the top edge of an output maximizes the window there, with a
//! preview while the pointer is at the edge; a maximized window dragged by its title bar, with
//! Mod, or by its client goes back to its own size under the pointer and moves on.

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_policy::contract::{
    ChangeReason, Command, Event, FractionRect, GroupDecl, GroupId, HeadIdentity, PolicyOutputId,
    PolicyWindowId, SnapEdge, SnapResult, SnapTrigger, SnapZone, SnapZoneId, WindowState,
};

use crate::app::policy::bridge::Effect;
use crate::config::{CONFIG_FILE, ModContext};
use crate::input::{InputEvent, OutputId};
use crate::testkit::client::{
    ClientToplevel, DecorationMode, SeatEvent, ShmContents, TestClient, ToplevelConfigure,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_DOWN, KEY_LEFTMETA};
use crate::wm::WindowId;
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

/// Where the only window's frame is, as the window manager has it.
fn window_rect(fixture: &Fixture) -> Rect<f64, GlobalLogical> {
    let world = fixture.state().windows().world();
    assert_eq!(world.windows.len(), 1, "one mapped window");
    world.windows[0].rect
}

fn mode(fixture: &Fixture) -> Option<WindowMode> {
    fixture.state().windows().mode(only_window(fixture))
}

/// Maps a 64x48 window (decorated by kokeWM if `decorated`) of a new client, and moves it
/// to (`x`, `y`). Its activation configure is acknowledged.
fn window_at(
    mut fixture: Fixture,
    decorated: bool,
    (x, y): (f64, f64),
) -> (Fixture, TestClient, ClientToplevel) {
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    if decorated {
        client
            .decorate(toplevel, Some(DecorationMode::Server))
            .expect("a decoration");
    }
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = only_window(&fixture);
    let size = window_rect(&fixture).size();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(x, y, size.w(), size.h()))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    if client.is_configured(toplevel) {
        client.ack_configure_and_attach(toplevel).expect("acked");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, toplevel)
}

/// The configure `toplevel` received last, with its serial.
fn last_configure(client: &TestClient, toplevel: ClientToplevel) -> (u32, ToplevelConfigure) {
    *client
        .configures(toplevel)
        .last()
        .expect("a configure was received")
}

/// Acknowledges the configure `toplevel` received last and commits a buffer of the size it
/// asked for (`frame`: less kokeWM's decoration).
fn take_configure(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    let (serial, configure) = last_configure(client, toplevel);
    let (width, height) = configure.size;
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Maximizes the only window as Mod+Up does, and lets its client take the size.
fn maximize(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    let id = only_window(fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    fixture.roundtrip(client).expect("a roundtrip");
    assert!(last_configure(client, toplevel).1.maximized);
    take_configure(fixture, client, toplevel);
    assert_eq!(mode(fixture), Some(WindowMode::Maximized));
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

/// The preview that output `id` shows, if any: the area a drop now would fill.
fn preview(fixture: &mut Fixture, id: OutputId) -> Option<Rect<f64, GlobalLogical>> {
    fixture
        .state_mut()
        .scene_for(id)
        .snap_preview
        .map(|preview| preview.rect)
}

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

/// What the policy was told of moves and resizes: that they started, and the size mode of
/// the window and where its frame was when they ended.
fn told(fixture: &Fixture) -> Vec<(&'static str, WindowState, (f64, f64))> {
    fixture
        .state()
        .policy_events()
        .iter()
        .filter_map(|e| match e {
            Event::InteractiveStarted { .. } => Some(("started", WindowState::Normal, (0.0, 0.0))),
            Event::WindowChanged {
                reason: ChangeReason::Interactive,
                info,
                ..
            } => Some(("ended", info.state, (info.rect.x, info.rect.y))),
            _ => None,
        })
        .collect()
}

/// The user's request: a window dropped against the top edge of an output fills that
/// output's usable area, there even while most of the window is still on the other output
/// (its own output then). A preview shows the area while the pointer is at the edge, on that
/// output only. The policy is told once the window is there; Mod+Down takes the window back
/// to where the move began.
#[test]
fn a_window_dropped_at_the_top_edge_is_maximized_on_that_output() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (1200.0, 300.0));
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };

    // Held 60 px from its left edge: 55 px of it stay on the left output.
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (1260.0, 310.0),
        &[(1270.0, 100.0), (1285.0, 3.0)],
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(1225.0, -7.0, 64.0, 48.0));
    let id = only_window(&fixture);
    assert_eq!(
        fixture.state().window_output(id),
        Some(left),
        "its own output"
    );
    assert_eq!(
        preview(&mut fixture, right),
        Some(rect(1280.0, 0.0, 1280.0, 800.0))
    );
    assert_eq!(
        preview(&mut fixture, left),
        None,
        "on the right output only"
    );

    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(preview(&mut fixture, right), None, "gone with the drop");
    let (_, asked) = last_configure(&client, toplevel);
    assert!(asked.maximized);
    assert_eq!(asked.size, (1280, 800));
    assert_eq!(
        window_rect(&fixture),
        rect(1225.0, -7.0, 64.0, 48.0),
        "nothing moves before the client takes the size"
    );
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(1280.0, 0.0, 1280.0, 800.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Maximized));
    assert_eq!(client.entered_output_names(toplevel), ["fixture-2"]);
    assert_eq!(
        told(&fixture),
        [
            ("started", WindowState::Normal, (0.0, 0.0)),
            ("ended", WindowState::Maximized, (1280.0, 0.0)),
        ]
    );

    fixture.key_combo(&[KEY_LEFTMETA, KEY_DOWN]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (64, 48));
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(
        window_rect(&fixture),
        rect(1200.0, 300.0, 64.0, 48.0),
        "back where the move began"
    );
}

/// The preview goes when the pointer leaves the edge, and a drop away from it only moves the
/// window.
#[test]
fn a_window_dropped_away_from_the_top_edge_only_moves() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    let output = fixture.output_id();
    let configures = client.configures(toplevel).len();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    assert_eq!(
        preview(&mut fixture, output),
        Some(rect(0.0, 0.0, 1280.0, 800.0))
    );
    fixture.pointer_at(300.0, 200.0);
    assert_eq!(preview(&mut fixture, output), None);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(window_rect(&fixture), rect(290.0, 190.0, 64.0, 48.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(
        client.configures(toplevel).len(),
        configures,
        "no configure"
    );
}

/// m4-plan E10: the preview looks as config.toml's `[effects.snap_preview]` says,
/// premultiplied: Wayfire's `#8080FF80` with a border of `#404080CC` 3 pixels wide by
/// default, and another after a reload that sets one, from the pointer's next motion.
#[test]
fn the_preview_looks_as_the_configuration_says() {
    let dir = tempfile::tempdir().expect("a directory");
    let (mut fixture, _client, _toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    let output = fixture.output_id();
    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    let look = |fixture: &mut Fixture| {
        let preview = fixture
            .state_mut()
            .scene_for(output)
            .snap_preview
            .expect("a preview");
        (
            preview.color.components(),
            preview.border.components(),
            preview.border_width,
        )
    };
    let premultiplied = |[r, g, b, a]: [u8; 4]| {
        let a = f32::from(a) / 255.0;
        [r, g, b]
            .map(|c| f32::from(c) / 255.0 * a)
            .into_iter()
            .chain([a])
            .collect::<Vec<_>>()
    };
    let (color, border, width) = look(&mut fixture);
    assert_eq!(color.to_vec(), premultiplied([0x80, 0x80, 0xFF, 0x80]));
    assert_eq!(border.to_vec(), premultiplied([0x40, 0x40, 0x80, 0xCC]));
    assert_eq!(width, 3.0);

    std::fs::write(
        dir.path().join(CONFIG_FILE),
        "[effects.snap_preview]\ncolor = \"#FF000080\"\nborder = \"#00FF00\"\nborder_width = 1\n",
    )
    .expect("written");
    fixture.state_mut().reload_config().expect("reloaded");
    fixture.pointer_at(301.0, 5.0);
    let (color, border, width) = look(&mut fixture);
    assert_eq!(color.to_vec(), premultiplied([0xFF, 0, 0, 0x80]));
    assert_eq!(border.to_vec(), premultiplied([0, 0xFF, 0, 0xFF]));
    assert_eq!(width, 1.0);
}

/// A press near the top edge that the pointer hardly leaves (a click on a title bar at the
/// top of the screen) does not maximize the window.
#[test]
fn a_drag_that_has_not_gone_far_does_not_snap() {
    let (mut fixture, mut client, _toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 0.0));
    let output = fixture.output_id();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 5.0), &[(115.0, 3.0)]);
    assert_eq!(preview(&mut fixture, output), None);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(window_rect(&fixture), rect(105.0, -2.0, 64.0, 48.0));
}

/// The policy ends the move while the preview shows: the preview goes, and the release that
/// follows maximizes nothing.
#[test]
fn a_cancelled_move_takes_the_preview_away_and_does_not_snap() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    let output = fixture.output_id();
    let configures = client.configures(toplevel).len();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    assert!(preview(&mut fixture, output).is_some());
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::CancelInteractive(id));
    assert_eq!(preview(&mut fixture, output), None);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(window_rect(&fixture), rect(290.0, -5.0, 64.0, 48.0));
    assert_eq!(client.configures(toplevel).len(), configures);
}

/// The window goes while the preview shows: the preview goes with it.
#[test]
fn the_preview_goes_with_the_window() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    let output = fixture.output_id();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    assert!(preview(&mut fixture, output).is_some());
    client.destroy_toplevel(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(preview(&mut fixture, output), None);
    fixture.button(BTN_LEFT, false);
}

/// The output the preview shows on goes while the pointer stays: no other output shows it,
/// and the drop maximizes nothing.
#[test]
fn a_drop_after_the_previews_output_went_does_not_snap() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (1400.0, 300.0));
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };

    mod_press(&mut fixture, BTN_LEFT, (1410.0, 310.0), &[(1600.0, 5.0)]);
    assert!(preview(&mut fixture, right).is_some());
    fixture.remove_output(right);
    assert_eq!(preview(&mut fixture, left), None);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert!(!last_configure(&client, toplevel).1.maximized);
}

/// The session pauses (a VT switch) while the preview shows: the buttons go up there, but
/// that is not the user's drop (as for a drag between clients, B5): the move ends where it
/// is, maximizing nothing, and the preview goes.
#[test]
fn a_move_ended_by_a_pause_does_not_snap() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    let output = fixture.output_id();
    let configures = client.configures(toplevel).len();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    assert!(preview(&mut fixture, output).is_some());
    fixture.inject(InputEvent::PointerReset);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(preview(&mut fixture, output), None);
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(window_rect(&fixture), rect(290.0, -5.0, 64.0, 48.0));
    assert_eq!(client.configures(toplevel).len(), configures);
}

/// The session locks while the preview shows: the lock takes the pointer's grab away, which
/// is not the user's drop either.
#[test]
fn a_move_ended_by_the_lock_does_not_snap() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    let mut locker = fixture.connect().expect("a lock client");
    let configures = client.configures(toplevel).len();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(window_rect(&fixture), rect(290.0, -5.0, 64.0, 48.0));
    assert_eq!(client.configures(toplevel).len(), configures);
}

/// The pointer at the top of an output with another output right above it goes on into that
/// one: that edge does not snap (the top of the output above does).
#[test]
fn the_top_edge_under_another_output_does_not_snap() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [top, below] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let frame = OutputFrame::new(
        Point::new(0, 800),
        Size::new(1280, 800).expect("a valid size"),
        Scale120::from_wire(120).expect("a valid scale"),
        Transform::Normal,
    )
    .expect("a valid output frame");
    fixture.change_output_of(below, frame);
    let (mut fixture, mut client, _toplevel) = window_at(fixture, false, (100.0, 1000.0));

    mod_press(&mut fixture, BTN_LEFT, (110.0, 1010.0), &[(300.0, 805.0)]);
    assert_eq!(preview(&mut fixture, below), None);
    assert_eq!(preview(&mut fixture, top), None);
    fixture.pointer_at(300.0, 3.0);
    assert_eq!(
        preview(&mut fixture, top),
        Some(rect(0.0, 0.0, 1280.0, 800.0))
    );
    fixture.pointer_at(300.0, 805.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(window_rect(&fixture), rect(290.0, 795.0, 64.0, 48.0));
}

/// The user's request: a maximized window dragged by its title bar goes back to its own
/// size once the pointer went 10 px, held where the pointer held it (as far across, as far
/// down from its top), and moves on. It stays where it is until its client takes the size:
/// the restored window shows where the pointer is when it comes, not where it was asked for.
#[test]
fn a_maximized_window_dragged_by_its_title_bar_goes_back_to_its_size_under_the_pointer() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), true, (200.0, 150.0));
    maximize(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    let configures = client.configures(toplevel).len();

    fixture.pointer_at(640.0, 16.0);
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(645.0, 20.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.configures(toplevel).len(),
        configures,
        "not 10 px yet"
    );
    assert_eq!(mode(&fixture), Some(WindowMode::Maximized));

    fixture.pointer_at(640.0, 40.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, asked) = last_configure(&client, toplevel);
    assert!(!asked.maximized);
    assert_eq!(asked.size, (64, 48), "the size it had");
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    fixture.pointer_at(700.0, 60.0);
    assert_eq!(
        window_rect(&fixture),
        rect(0.0, 0.0, 1280.0, 800.0),
        "it waits for its client"
    );

    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(
        window_rect(&fixture),
        rect(665.0, 44.0, 70.0, 79.0),
        "half across and 16 px down, under the pointer"
    );
    fixture.pointer_at(800.0, 100.0);
    assert_eq!(window_rect(&fixture), rect(765.0, 84.0, 70.0, 79.0));
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(window_rect(&fixture), rect(765.0, 84.0, 70.0, 79.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    let id = policy_window(only_window(&fixture));
    let ended: Vec<&Event> = fixture
        .state()
        .policy_events()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::WindowChanged {
                    reason: ChangeReason::Interactive,
                    ..
                }
            )
        })
        .collect();
    let [Event::WindowChanged { info, .. }] = ended[..] else {
        panic!("one end: {ended:?}");
    };
    assert_eq!(
        (info.id, info.state, info.rect.x, info.rect.y),
        (id, WindowState::Normal, 765.0, 84.0)
    );
}

/// Mod+drag takes a maximized window out of its maximize too. Held deeper than the restored
/// window is tall, the pointer holds it as far down its height.
#[test]
fn a_maximized_window_dragged_with_mod_goes_back_to_its_size_under_the_pointer() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    mod_press(&mut fixture, BTN_LEFT, (320.0, 400.0), &[(320.0, 420.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (64, 48));
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(
        window_rect(&fixture),
        rect(304.0, 396.0, 64.0, 48.0),
        "a quarter across, half down"
    );

    fixture.pointer_at(340.0, 430.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(324.0, 406.0, 64.0, 48.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
}

/// A client that draws its own title bar asks to move its maximized window from a press on
/// it: the window goes back to its size under the pointer as well.
#[test]
fn a_client_moves_its_maximized_window_out_of_the_maximize() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    fixture.pointer_at(640.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.request_move(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(640.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    fixture.button(BTN_LEFT, false);

    assert_eq!(window_rect(&fixture), rect(608.0, 20.0, 64.0, 48.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
}

/// A client that leaves its maximize itself as it asks to move its window: the window, at
/// the size its client took, goes under the pointer once the pointer went 10 px, and
/// follows it.
#[test]
fn a_window_whose_client_leaves_the_maximize_itself_follows_the_pointer() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    fixture.pointer_at(640.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.request_move(toplevel).expect("a request");
    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(window_rect(&fixture), rect(100.0, 100.0, 64.0, 48.0));

    fixture.pointer_at(640.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(608.0, 20.0, 64.0, 48.0));
    fixture.pointer_at(650.0, 40.0);
    assert_eq!(window_rect(&fixture), rect(618.0, 30.0, 64.0, 48.0));
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(618.0, 30.0, 64.0, 48.0));
}

/// A press and release that the pointer does not take 10 px leaves a maximized window as it
/// is.
#[test]
fn a_click_on_a_maximized_window_leaves_it_maximized() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), true, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);
    let configures = client.configures(toplevel).len();

    fixture.drag((640.0, 16.0), (646.0, 22.0));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(mode(&fixture), Some(WindowMode::Maximized));
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(client.configures(toplevel).len(), configures);
}

/// A held window's rectangle has its size from its edges, which round it at a fraction of a px:
/// a commit of its client that keeps its size does not put it under the pointer anew.
#[test]
fn a_commit_that_keeps_a_held_windows_size_leaves_it_where_it_is() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);
    mod_press(&mut fixture, BTN_LEFT, (641.0, 400.0), &[(530.0, 420.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    let held_at = |fixture: &Fixture| {
        let dragging = fixture.state().interactive.drag.expect("a move");
        dragging.drag.start()
    };
    let start = held_at(&fixture);
    assert_ne!(
        start.size(),
        Size::new(64.0, 48.0).expect("a size"),
        "the premise: the edges round the size"
    );

    fixture.pointer_at(600.0, 450.0);
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(held_at(&fixture), start, "held from where it was");
    fixture.button(BTN_LEFT, false);
}

/// A client that does not take its own size within the batch's 100 ms: the window follows
/// the pointer at the size it has, held as it was held.
#[test]
fn a_maximized_window_whose_client_does_not_answer_follows_the_pointer_after_100_ms() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    mod_press(&mut fixture, BTN_LEFT, (640.0, 400.0), &[(640.0, 420.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(650.0, 430.0);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));

    let deadline = fixture.state().txn_deadline().expect("a batch waits");
    fixture.state_mut().apply_due_batches(deadline);
    assert_eq!(window_rect(&fixture), rect(10.0, 30.0, 1280.0, 800.0));
    fixture.pointer_at(660.0, 440.0);
    assert_eq!(window_rect(&fixture), rect(20.0, 40.0, 1280.0, 800.0));
    fixture.button(BTN_LEFT, false);
}

/// A client that takes its own size after the batch's 100 ms: the window, which followed the
/// pointer at its maximized size, goes under the pointer at the size it took, held as it
/// was held, and follows the pointer from there.
#[test]
fn a_maximized_window_whose_client_answers_late_goes_under_the_pointer_at_its_size() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    mod_press(&mut fixture, BTN_LEFT, (640.0, 400.0), &[(640.0, 420.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let deadline = fixture.state().txn_deadline().expect("a batch waits");
    fixture.state_mut().apply_due_batches(deadline);
    fixture.pointer_at(660.0, 440.0);
    assert_eq!(window_rect(&fixture), rect(20.0, 40.0, 1280.0, 800.0));

    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(
        window_rect(&fixture),
        rect(628.0, 416.0, 64.0, 48.0),
        "half across and half down, under the pointer"
    );
    fixture.pointer_at(670.0, 450.0);
    assert_eq!(window_rect(&fixture), rect(638.0, 426.0, 64.0, 48.0));
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(638.0, 426.0, 64.0, 48.0));
}

/// A client that leaves its maximize itself as it asks to move its window, and takes its
/// size only after the pointer went 10 px: the window does not jump to where its client's
/// request put it, and goes under the pointer at the size it took.
#[test]
fn a_window_whose_client_leaves_the_maximize_late_goes_under_the_pointer_at_its_size() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    fixture.pointer_at(640.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.request_move(toplevel).expect("a request");
    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(640.0, 30.0);
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(
        window_rect(&fixture),
        rect(608.0, 20.0, 64.0, 48.0),
        "half across and 10 px down, under the pointer"
    );

    fixture.pointer_at(650.0, 40.0);
    assert_eq!(window_rect(&fixture), rect(618.0, 30.0, 64.0, 48.0));
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(618.0, 30.0, 64.0, 48.0));
}

/// A window with no place of its own to go back to (its client left the maximize itself),
/// dragged back to the top edge: from that maximize it goes back to where it came out of the
/// first one, not to where it was dropped (its top above the output's).
#[test]
fn a_window_with_no_place_to_go_back_to_goes_back_where_it_came_out_of_the_maximize() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    fixture.pointer_at(640.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.request_move(toplevel).expect("a request");
    client.unset_maximized(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    fixture.pointer_at(640.0, 30.0);
    assert_eq!(window_rect(&fixture), rect(608.0, 20.0, 64.0, 48.0));
    fixture.pointer_at(700.0, 5.0);
    assert_eq!(window_rect(&fixture), rect(668.0, -5.0, 64.0, 48.0));
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));

    fixture.key_combo(&[KEY_LEFTMETA, KEY_DOWN]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(608.0, 20.0, 64.0, 48.0));
}

/// Dropped before its client took its size, the window comes where the pointer left the
/// maximize.
#[test]
fn a_maximized_window_dropped_before_it_has_its_size_comes_where_it_left() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    mod_press(&mut fixture, BTN_LEFT, (640.0, 400.0), &[(640.0, 420.0)]);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);

    assert_eq!(window_rect(&fixture), rect(608.0, 396.0, 64.0, 48.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
}

/// CX review of eb2faac9 and of c960a093: a maximized window dragged out of its maximize
/// across onto the other output in its first motion and dropped before its client took its own
/// size, goes into the group of the output that size lands it on, as the batch applies at the
/// commit: shown there, with the focus and the keyboard. At the batch's deadline it goes into
/// the group of the output the size it still has puts it on (from the right, its maximized
/// frame is still mostly there); the size its client takes later is the client's own resize,
/// which hides it from the left output's group but leaves it the focus and the keyboard
/// (J-12670). Either way the policy hears once that the move ended, in the group the window
/// is in then.
#[test]
fn a_maximized_window_dropped_on_another_output_before_it_has_its_size_joins_its_group() {
    for from_left in [true, false] {
        for answers in [true, false] {
            let case = format!("from left {from_left}, answers {answers}");
            let mut r = RestoredAcross::dropped(from_left, None);
            r.watch.kept(&mut r.fixture, &mut r.client, r.toplevel);
            place_the_snap(&mut r.fixture, &mut r.client, r.toplevel, answers);
            r.watch.kept(&mut r.fixture, &mut r.client, r.toplevel);
            assert_eq!(mode(&r.fixture), Some(WindowMode::Normal), "{case}");
            if answers {
                r.arrived(&case);
                continue;
            }
            r.in_the_group_of_its_output(&case);
            take_configure(&mut r.fixture, &mut r.client, r.toplevel);
            r.fixture.roundtrip(&mut r.client).expect("a roundtrip");
            let state = r.fixture.state();
            assert_eq!(state.window_output(r.id), Some(r.to), "{case}");
            assert_eq!(state.window_focus(), Some(r.id), "{case}");
            assert_eq!(r.client.keyboard_focus(), Some(r.toplevel.into()), "{case}");
            assert_eq!(state.windows().is_shown(r.id), from_left, "{case}");
            assert_eq!(r.told_ends(), 1, "{case}: told once");
        }
    }
}

/// CX review of b17373e2: dropped as above from the right with a size of its own wider than
/// the room the pointer leaves on the left output (the place for it is still mostly on the
/// right one), the window's client takes a narrower size than it was asked for, which lands it
/// on the left output: it goes into that output's group with the batch, keeping the focus.
#[test]
fn a_restored_window_joins_the_group_where_the_size_its_client_took_lands_it() {
    let mut r = RestoredAcross::dropped(false, Some(600.0));
    r.watch.kept(&mut r.fixture, &mut r.client, r.toplevel);
    let (serial, configure) = last_configure(&r.client, r.toplevel);
    assert_eq!(
        configure.size,
        (600, 48),
        "the premise: asked for its own size"
    );
    r.client.ack_configure(r.toplevel, serial).expect("acked");
    r.client
        .attach_shm(
            r.toplevel,
            ShmContents::SizedPattern {
                width: 64,
                height: 48,
            },
        )
        .expect("committed");
    r.fixture.roundtrip(&mut r.client).expect("a roundtrip");
    r.watch.kept(&mut r.fixture, &mut r.client, r.toplevel);
    r.arrived("narrower");
}

/// The policy hears that the move ended before it hears the size the window took for it
/// (`GeometryTaken`), as for any batch that waits for a size (CX review of b17373e2).
#[test]
fn the_end_of_a_move_is_told_before_the_size_it_waited_for() {
    let mut r = RestoredAcross::dropped(false, None);
    take_configure(&mut r.fixture, &mut r.client, r.toplevel);
    let window = policy_window(r.id);
    let told: Vec<&str> = r.fixture.state().policy_events()[r.watch.told_before..]
        .iter()
        .filter_map(|event| match event {
            Event::WindowChanged {
                info,
                reason: ChangeReason::Interactive,
                ..
            } if info.id == window => Some("ended"),
            Event::GeometryTaken { id, .. } if *id == window => Some("size"),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["ended", "size"]);
}

/// A new move of a window whose last one still waits for its size, back from a maximize: the
/// policy hears that the last one ended before it hears that the new one started, and only
/// once (CX review of b17373e2).
#[test]
fn a_move_that_waits_for_its_size_ends_before_the_next_starts() {
    let mut r = RestoredAcross::dropped(true, None);
    assert!(
        r.fixture.state().txn_deadline().is_some(),
        "the premise: it waits"
    );
    let window = policy_window(r.id);
    mod_press(&mut r.fixture, BTN_LEFT, (600.0, 400.0), &[(620.0, 420.0)]);
    r.fixture.button(BTN_LEFT, false);
    place_the_snap(&mut r.fixture, &mut r.client, r.toplevel, false);
    let told: Vec<&str> = r.fixture.state().policy_events()[r.watch.told_before..]
        .iter()
        .filter_map(|event| match event {
            Event::WindowChanged {
                info,
                reason: ChangeReason::Interactive,
                ..
            } if info.id == window => Some("ended"),
            Event::InteractiveStarted { id, .. } if *id == window => Some("started"),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["ended", "started", "ended"]);
}

/// CX review of c960a093: the same drop from the left, then the window is put into group 3
/// before its client took its size: the drop's join into the right output's group does not
/// take it out of group 3 again, at the commit, at the deadline, or at a late commit.
#[test]
fn a_group_given_while_a_dropped_restore_waits_stays() {
    for answers in [true, false] {
        let mut r = RestoredAcross::dropped(true, None);
        r.watch.kept(&mut r.fixture, &mut r.client, r.toplevel);
        r.fixture
            .state_mut()
            .apply_batch(vec![Effect::Wm(WmOp::SetGroup(
                r.id,
                Some(crate::wm::groups::GroupId(3)),
            ))]);
        let in_group_3 = |r: &mut RestoredAcross| {
            r.fixture.roundtrip(&mut r.client).expect("a roundtrip");
            assert_eq!(
                r.fixture.state().windows().group(r.id),
                Some(crate::wm::groups::GroupId(3)),
                "answers {answers}"
            );
            assert!(
                !r.fixture.state().windows().is_shown(r.id),
                "answers {answers}"
            );
            assert_eq!(r.fixture.state().window_focus(), None, "answers {answers}");
        };
        in_group_3(&mut r);
        place_the_snap(&mut r.fixture, &mut r.client, r.toplevel, answers);
        in_group_3(&mut r);
        if !answers {
            take_configure(&mut r.fixture, &mut r.client, r.toplevel);
            in_group_3(&mut r);
        }
    }
}

/// A window (64x48, or `width` wide) maximized on one output (the left one if `from_left`, in
/// group 1; else the right one, in group 2), dragged out of its maximize onto the other output
/// in the first motion and dropped there before its client took its own size.
struct RestoredAcross {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    to: OutputId,
    watch: FocusWatch,
}

impl RestoredAcross {
    fn dropped(from_left: bool, width: Option<f64>) -> Self {
        let fixture = Fixture::two_outputs().expect("a fixture");
        let at = if from_left { 100.0 } else { 1500.0 };
        let (mut fixture, mut client, toplevel) = window_at(fixture, false, (at, 100.0));
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let id = only_window(&fixture);
        if let Some(width) = width {
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, rect(at, 100.0, width, 48.0))));
            fixture.roundtrip(&mut client).expect("a roundtrip");
            take_configure(&mut fixture, &mut client, toplevel);
            assert_eq!(window_rect(&fixture), rect(at, 100.0, width, 48.0));
        }
        group_per_output(&mut fixture, id);
        if !from_left {
            fixture.state_mut().apply_batch(vec![
                Effect::Wm(WmOp::SetGroup(id, Some(crate::wm::groups::GroupId(2)))),
                Effect::Wm(WmOp::Focus(Some(id))),
            ]);
            fixture.roundtrip(&mut client).expect("a roundtrip");
        }
        maximize(&mut fixture, &mut client, toplevel);
        let (press, to) = if from_left {
            ((1270.0, 400.0), (1400.0, 420.0))
        } else {
            assert_eq!(window_rect(&fixture), rect(1280.0, 0.0, 1280.0, 800.0));
            ((1290.0, 400.0), (1180.0, 420.0))
        };
        mod_press(&mut fixture, BTN_LEFT, press, &[to]);
        let watch = FocusWatch::start(&mut fixture, &mut client, id);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        Self {
            fixture,
            client,
            toplevel,
            id,
            to: if from_left { right } else { left },
            watch,
        }
    }

    /// The window is on the output it was dropped on, at its own size, in the group that
    /// output shows, and the policy heard the move end there.
    fn arrived(&self, case: &str) {
        let state = self.fixture.state();
        assert_eq!(state.window_output(self.id), Some(self.to), "{case}");
        assert_eq!(
            window_rect(&self.fixture).size(),
            rect(0.0, 0.0, 64.0, 48.0).size()
        );
        let group = state.windows().shown_group(self.to);
        assert_eq!(state.windows().group(self.id), group, "{case}");
        assert_eq!(
            told_group(&self.fixture),
            Some(group.map(|g| GroupId(g.0))),
            "{case}"
        );
        assert_eq!(self.told_ends(), 1, "{case}");
    }

    /// How often the policy heard, since the drop, that a move of the window ended.
    fn told_ends(&self) -> usize {
        let window = policy_window(self.id);
        self.fixture.state().policy_events()[self.watch.told_before..]
            .iter()
            .filter(|event| {
                matches!(event, Event::WindowChanged {
                    info,
                    reason: ChangeReason::Interactive,
                    ..
                } if info.id == window)
            })
            .count()
    }

    /// The window, at the size it still has, is in the group of the output it is on, and the
    /// policy heard once that the move ended there.
    fn in_the_group_of_its_output(&self, case: &str) {
        let state = self.fixture.state();
        let on = state.window_output(self.id).expect("on an output");
        let group = state.windows().shown_group(on);
        assert_eq!(state.windows().group(self.id), group, "{case}");
        assert_eq!(
            told_group(&self.fixture),
            Some(group.map(|g| GroupId(g.0))),
            "{case}"
        );
        assert_eq!(self.told_ends(), 1, "{case}");
    }
}

/// Dragged out of its maximize and back against the top edge, a window is maximized again,
/// and Mod+Down still takes it back to where it was before the first maximize.
#[test]
fn a_window_dragged_out_and_back_to_the_top_goes_back_where_it_was_first() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);

    mod_press(&mut fixture, BTN_LEFT, (640.0, 400.0), &[(640.0, 420.0)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    fixture.pointer_at(640.0, 5.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (1280, 800));
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));

    fixture.key_combo(&[KEY_LEFTMETA, KEY_DOWN]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(100.0, 100.0, 64.0, 48.0));
}

/// A fullscreen window is not moved, and a maximized one is not resized.
#[test]
fn fullscreen_windows_do_not_move_and_maximized_ones_do_not_resize() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    maximize(&mut fixture, &mut client, toplevel);
    let configures = client.configures(toplevel).len();
    mod_press(&mut fixture, BTN_RIGHT, (640.0, 400.0), &[(300.0, 300.0)]);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(client.configures(toplevel).len(), configures);

    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Fullscreen)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (640.0, 400.0),
        &[(640.0, 500.0), (900.0, 600.0)],
    );
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Fullscreen));
    assert_eq!(told(&fixture), [], "nothing started");
}

/// A snap zone of the policy's along `edge` of every output, taking `to`, 10 px deep with
/// corners of 100 px, snapping at inner edges too.
fn zone(id: u32, edge: SnapEdge, to: SnapResult) -> SnapZone {
    SnapZone {
        id: SnapZoneId(id),
        outputs: Vec::new(),
        trigger: SnapTrigger {
            edge,
            depth: 10.0,
            corner: 100.0,
            inner_edges: true,
        },
        result: to,
        transition: None,
    }
}

fn half_left() -> SnapResult {
    SnapResult::Rect(FractionRect {
        x: 0.0,
        y: 0.0,
        width: 0.5,
        height: 1.0,
    })
}

/// The policy (a host of version 2, in one batch) declares `zones`.
fn declare_zones(fixture: &mut Fixture, zones: Vec<SnapZone>) {
    fixture
        .state_mut()
        .apply_commands(vec![Command::DeclareSnapZones(zones)], 2);
}

/// The zone the policy was told the last move's drop snapped to.
fn snapped_zone(fixture: &Fixture) -> Option<Option<SnapZoneId>> {
    fixture
        .state()
        .policy_events()
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::WindowChanged {
                reason: ChangeReason::Interactive,
                snap_zone,
                ..
            } => Some(*snap_zone),
            _ => None,
        })
}

/// ADR-022 decision 11: a drop in the policy's zone at the left edge puts the window on the
/// left half of the usable area, at its own size mode, tiled at the edges it touches; the
/// policy is told the zone; moved again, it goes back to its size under the pointer.
#[test]
fn a_window_dropped_in_a_zone_snaps_to_its_part_and_back() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (300.0, 300.0));
    declare_zones(&mut fixture, vec![zone(4, SnapEdge::Left, half_left())]);
    let output = fixture.output_id();

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (310.0, 310.0),
        &[(100.0, 300.0), (3.0, 400.0)],
    );
    assert_eq!(
        preview(&mut fixture, output),
        Some(rect(0.0, 0.0, 640.0, 800.0))
    );
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, asked) = last_configure(&client, toplevel);
    assert_eq!(asked.size, (640, 800));
    assert!(!asked.maximized);
    assert_eq!(
        client.tiled(toplevel),
        [true, false, true, true],
        "left, top, bottom"
    );
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 640.0, 800.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(snapped_zone(&fixture), Some(Some(SnapZoneId(4))));

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (320.0, 10.0),
        &[(340.0, 30.0), (360.0, 60.0)],
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, asked) = last_configure(&client, toplevel);
    assert_eq!(asked.size, (64, 48), "its own size again");
    assert_eq!(client.tiled(toplevel), [false; 4]);
    take_configure(&mut fixture, &mut client, toplevel);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(snapped_zone(&fixture), Some(None));
    assert_eq!(
        window_rect(&fixture).size(),
        Size::new(64.0, 48.0).expect("a size")
    );
}

/// A window the policy tiled (`SetTiled`) is told the snap's edges while a drop snaps it,
/// and the policy's again once the user moves it out: a move keeps the policy's edges.
#[test]
fn a_policy_tiled_window_snaps_and_gets_the_policys_edges_back() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (300.0, 300.0));
    let id = only_window(&fixture);
    let right = crate::wm::ops::TiledEdges {
        right: true,
        ..crate::wm::ops::TiledEdges::NONE
    };
    fixture.state_mut().apply_effect(Effect::Tiled(id, right));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (serial, _) = last_configure(&client, toplevel);
    client.ack_configure(toplevel, serial).expect("acked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.tiled(toplevel), [false, true, false, false]);
    declare_zones(&mut fixture, vec![zone(4, SnapEdge::Left, half_left())]);

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (310.0, 310.0),
        &[(250.0, 300.0), (200.0, 300.0)],
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.tiled(toplevel),
        [false, true, false, false],
        "moving"
    );
    fixture.pointer_at(100.0, 300.0);
    fixture.pointer_at(3.0, 400.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (640, 800));
    assert_eq!(
        client.tiled(toplevel),
        [true, false, true, true],
        "the snap's"
    );
    take_configure(&mut fixture, &mut client, toplevel);

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (320.0, 10.0),
        &[(340.0, 30.0), (360.0, 60.0)],
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(last_configure(&client, toplevel).1.size, (64, 48));
    assert_eq!(
        client.tiled(toplevel),
        [false, true, false, false],
        "the policy's again"
    );
    take_configure(&mut fixture, &mut client, toplevel);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().windows().tiled(id), right);
}

/// ADR-022 decision 11: the policy's empty declaration snaps nowhere, not even at the top.
#[test]
fn no_zones_declared_snap_nowhere() {
    let (mut fixture, mut client, _toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    declare_zones(&mut fixture, Vec::new());
    let output = fixture.output_id();

    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    assert_eq!(preview(&mut fixture, output), None);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    assert_eq!(snapped_zone(&fixture), Some(None));
}

/// kokeWM's own zone at the top maximizes, and the policy is told its id (0), once the window
/// is where it snapped.
#[test]
fn kokewms_own_zone_is_told_by_its_id() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (100.0, 100.0));
    mod_press(&mut fixture, BTN_LEFT, (110.0, 110.0), &[(300.0, 5.0)]);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(last_configure(&client, toplevel).1.maximized);
    assert_eq!(snapped_zone(&fixture), None, "not there yet");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(snapped_zone(&fixture), Some(Some(SnapZoneId(0))));
}

/// m4-stage2-freeze 7.1: a window dragged onto another output goes into the group that
/// output shows (not hidden on its way), and the policy is told so.
#[test]
fn a_window_dropped_on_another_output_joins_its_group() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, _toplevel) = window_at(fixture, false, (100.0, 100.0));
    let id = only_window(&fixture);
    group_per_output(&mut fixture, id);

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (110.0, 110.0),
        &[(800.0, 200.0), (1500.0, 300.0)],
    );
    assert!(
        fixture.state().windows().is_shown(id),
        "shown while dragged"
    );
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(fixture.state().windows().is_shown(id));
    let world = fixture.state_mut().policy_world_now();
    assert_eq!(world.windows[0].group, Some(GroupId(2)));
    assert_eq!(told_group(&fixture), Some(Some(GroupId(2))));
}

/// The user's report of 2026-12-17: a window dragged onto another output kept no focus (its
/// drop let its old group hide it on the new output, which took the focus away, before it
/// joined the group shown there). It keeps the focus and the keyboard, and the policy is told
/// no other focus.
#[test]
fn a_window_dropped_on_another_output_keeps_the_focus() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (100.0, 100.0));
    let id = only_window(&fixture);
    group_per_output(&mut fixture, id);
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (110.0, 110.0),
        &[(800.0, 200.0), (1500.0, 300.0)],
    );
    let watch = FocusWatch::start(&mut fixture, &mut client, id);

    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    watch.kept(&mut fixture, &mut client, toplevel);
}

/// A move the policy ends (`CancelInteractive`) over another output leaves the window there,
/// in that output's group, with the focus it had.
#[test]
fn a_move_cancelled_over_another_output_keeps_the_focus() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (100.0, 100.0));
    let id = only_window(&fixture);
    group_per_output(&mut fixture, id);
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (110.0, 110.0),
        &[(800.0, 200.0), (1500.0, 300.0)],
    );
    let watch = FocusWatch::start(&mut fixture, &mut client, id);

    fixture
        .state_mut()
        .apply_batch(vec![Effect::CancelInteractive(id)]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().group(id),
        Some(crate::wm::groups::GroupId(2))
    );
    watch.kept(&mut fixture, &mut client, toplevel);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    watch.kept(&mut fixture, &mut client, toplevel);
}

/// A window snapped back onto the output the move started on, still waiting for its size:
/// held 5 px from its left edge, at the drop 8 px of it are on the left output, in whose right
/// zone (the right half) the pointer is. The client has not taken the size yet.
struct SnappedBack {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    watch: FocusWatch,
}

impl SnappedBack {
    fn new() -> Self {
        let fixture = Fixture::two_outputs().expect("a fixture");
        let (mut fixture, mut client, toplevel) = window_at(fixture, false, (1100.0, 300.0));
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let id = only_window(&fixture);
        let half_right = SnapResult::Rect(FractionRect {
            x: 0.5,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        });
        declare_zones(&mut fixture, vec![zone(4, SnapEdge::Right, half_right)]);
        group_per_output(&mut fixture, id);
        mod_press(
            &mut fixture,
            BTN_LEFT,
            (1105.0, 310.0),
            &[(1200.0, 350.0), (1277.0, 400.0)],
        );
        assert_eq!(fixture.state().window_output(id), Some(right));
        assert!(preview(&mut fixture, left).is_some());
        let watch = FocusWatch::start(&mut fixture, &mut client, id);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        Self {
            fixture,
            client,
            toplevel,
            id,
            watch,
        }
    }

    fn kept(&mut self) {
        self.watch
            .kept(&mut self.fixture, &mut self.client, self.toplevel);
    }
}

/// A drop snapped onto the output the move started on, while most of the window is on the
/// other output: the window stays shown where it is until the snap places it (its group
/// would hide it on the other output), and keeps the focus.
#[test]
fn a_window_snapped_back_from_another_output_keeps_the_focus() {
    let mut s = SnappedBack::new();
    assert!(
        s.fixture.state().windows().is_shown(s.id),
        "shown where it was until it is placed"
    );
    s.kept();
    take_configure(&mut s.fixture, &mut s.client, s.toplevel);

    assert_eq!(window_rect(&s.fixture), rect(640.0, 0.0, 640.0, 800.0));
    assert_eq!(
        s.fixture.state().windows().group(s.id),
        Some(crate::wm::groups::GroupId(1))
    );
    s.kept();
}

/// CX review of eb2faac9: a place of the policy's (at the window's size) while the snap back
/// waits does not end the window's arrival: it keeps the focus until the batches apply. The
/// policy's place is the newer: it waits behind the snap's batch and takes the place of the
/// snap's, which never applies after it (Codex's review of the tiled edges, J-12836; before,
/// the snap's place applied last and took the window back). On the output the snap brings
/// the window back to, it keeps the focus after; on the other output, whose group it is not
/// in, it stays in its group (the superseded drop does not move it into the snap's group).
#[test]
fn a_place_while_a_snap_back_waits_keeps_the_focus() {
    for (x, same_output) in [(300.0, true), (1300.0, false)] {
        let mut s = SnappedBack::new();
        let group = s.fixture.state().windows().group(s.id);
        s.fixture
            .state_mut()
            .apply_batch(vec![Effect::Wm(WmOp::Place(
                s.id,
                rect(x, 300.0, 64.0, 48.0),
            ))]);
        assert!(s.fixture.state().txn_deadline().is_some(), "the snap waits");
        s.kept();
        take_configure(&mut s.fixture, &mut s.client, s.toplevel);
        assert_eq!(window_rect(&s.fixture), rect(x, 300.0, 64.0, 48.0));
        assert_eq!(s.fixture.state().txn_deadline(), None);
        assert_eq!(s.fixture.state().windows().group(s.id), group, "x = {x}");
        if same_output {
            s.kept();
        }
    }
}

/// Codex's re-review of dfb8ac37: the client acked the snap back's configure before the
/// policy's place, and commits the snap's size after it. The snap's batch no longer places
/// the window: its arrival and the move's end go with the policy's place, so the window stays
/// shown with the focus where it waits, and the policy hears that the move ended where the
/// place put it.
#[test]
fn a_place_after_the_snap_back_was_acked_takes_the_arrival_with_it() {
    let mut s = SnappedBack::new();
    let (serial, configure) = last_configure(&s.client, s.toplevel);
    s.client.ack_configure(s.toplevel, serial).expect("acked");
    s.fixture.roundtrip(&mut s.client).expect("a roundtrip");
    s.fixture
        .state_mut()
        .apply_batch(vec![Effect::Wm(WmOp::Place(
            s.id,
            rect(300.0, 300.0, 64.0, 48.0),
        ))]);
    let (width, height) = configure.size;
    s.client
        .attach_shm(s.toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
    s.kept();
    assert!(
        s.fixture.state().txn_deadline().is_some(),
        "the place waits"
    );

    take_configure(&mut s.fixture, &mut s.client, s.toplevel);
    assert_eq!(window_rect(&s.fixture), rect(300.0, 300.0, 64.0, 48.0));
    assert_eq!(s.fixture.state().txn_deadline(), None);
    s.kept();
    let ends: Vec<(f64, f64)> = told(&s.fixture)
        .into_iter()
        .filter(|&(what, ..)| what == "ended")
        .map(|(.., at)| at)
        .collect();
    assert_eq!(ends, [(300.0, 300.0)]);
}

/// CX review of eb2faac9 (its must-fix): the output a snap back waits to take the window to
/// switches to another (empty) ワークスペース before the client took the size: the window is
/// hidden at once, the keyboard leaves it and the policy is told the focus went; the snap's
/// place, at the commit or at the deadline, gives neither back.
#[test]
fn a_switch_while_a_snap_back_waits_hides_the_window_at_once() {
    for answers in [true, false] {
        let mut s = SnappedBack::new();
        let told = s.fixture.state().policy_events().len();
        switch_left_to_the_empty_group(&mut s.fixture);
        switched_away(&mut s.fixture, &mut s.client, s.toplevel, s.id, told, true);
        place_the_snap(&mut s.fixture, &mut s.client, s.toplevel, answers);
        switched_away(&mut s.fixture, &mut s.client, s.toplevel, s.id, told, false);
    }
}

/// The same switch and a switch back before the client took the size: the switch ended the
/// arrival, so the window, still on the right output, stays hidden and out of the keyboard's
/// reach until the snap's place brings it back into its ワークスペース, which gives it no focus.
#[test]
fn a_switch_back_while_a_snap_back_waits_does_not_bring_the_window_back() {
    for answers in [true, false] {
        let mut s = SnappedBack::new();
        let group = s.fixture.state().windows().group(s.id).expect("a group");
        let told = s.fixture.state().policy_events().len();
        switch_left_to_the_empty_group(&mut s.fixture);
        switched_away(&mut s.fixture, &mut s.client, s.toplevel, s.id, told, true);
        switch_left_to(&mut s.fixture, GroupId(group.0));
        switched_away(&mut s.fixture, &mut s.client, s.toplevel, s.id, told, false);

        place_the_snap(&mut s.fixture, &mut s.client, s.toplevel, answers);
        s.fixture.roundtrip(&mut s.client).expect("a roundtrip");
        assert!(
            s.fixture.state().windows().is_shown(s.id),
            "back in its group"
        );
        assert_eq!(s.fixture.state().window_focus(), None);
        assert_eq!(s.client.keyboard_focus(), None);
    }
}

/// CX review of eb2faac9 (its must-fix): a window snapped to another size on the output it
/// is on, whose output switches to another (empty) ワークスペース before the client took the
/// size, is hidden at once and loses the focus and the keyboard, at the commit and at the
/// deadline as well.
#[test]
fn a_switch_while_a_snap_on_the_same_output_waits_hides_the_window_at_once() {
    for answers in [true, false] {
        let fixture = Fixture::two_outputs().expect("a fixture");
        let (mut fixture, mut client, toplevel) = window_at(fixture, false, (300.0, 300.0));
        let id = only_window(&fixture);
        declare_zones(&mut fixture, vec![zone(4, SnapEdge::Left, half_left())]);
        group_per_output(&mut fixture, id);
        mod_press(
            &mut fixture,
            BTN_LEFT,
            (310.0, 310.0),
            &[(100.0, 300.0), (3.0, 400.0)],
        );
        let _watch = FocusWatch::start(&mut fixture, &mut client, id);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(fixture.state().txn_deadline().is_some(), "the snap waits");
        let told = fixture.state().policy_events().len();

        switch_left_to_the_empty_group(&mut fixture);
        switched_away(&mut fixture, &mut client, toplevel, id, told, true);
        place_the_snap(&mut fixture, &mut client, toplevel, answers);
        let placed = window_rect(&fixture);
        assert_eq!(placed.origin(), rect(0.0, 0.0, 640.0, 800.0).origin());
        if answers {
            assert_eq!(placed.size(), rect(0.0, 0.0, 640.0, 800.0).size());
        }
        switched_away(&mut fixture, &mut client, toplevel, id, told, false);
    }
}

/// CX review of 61c2d987: a window of the right output's group 2, snapped by zone onto the
/// left output, whose group 1 it joins with the snap's place (ADR-022, CP-M4-3 Q2-4), while its
/// body is still mostly on the right at the drop. The join is the drop's, whatever happens to
/// the groups the outputs show meanwhile: a switch of the left output to group 3 before the
/// client takes the size hides it there in group 1 (at the commit, at the deadline, or after
/// a late commit), and it shows when the left output shows group 1 again; a switch and a
/// switch back leave it shown there with the focus. At the deadline a wide window still
/// mostly on the right joins group 1 all the same, and its late narrow commit shows it on the
/// left (as before the branch, it lost the focus at the deadline). A place of the policy's
/// at the snap's part before the client took the size still brings it there in group 1
/// (Codex's re-review of dfb8ac37).
#[test]
fn a_window_snapped_onto_another_output_joins_its_group_whatever_the_switches() {
    for scenario in [
        "control",
        "control_place",
        "switch",
        "switch_back",
        "switch_timeout",
        "wide_timeout",
    ] {
        let fixture = Fixture::two_outputs().expect("a fixture");
        let (mut fixture, mut client, toplevel) = window_at(fixture, false, (1400.0, 100.0));
        let id = only_window(&fixture);
        let wide = scenario == "wide_timeout";
        if wide {
            fixture.state_mut().apply_effect(Effect::Wm(WmOp::Place(
                id,
                rect(1400.0, 100.0, 900.0, 600.0),
            )));
            fixture.roundtrip(&mut client).expect("a roundtrip");
            take_configure(&mut fixture, &mut client, toplevel);
        }
        let ratio = if wide { 0.25 } else { 0.5 };
        let part = SnapResult::Rect(FractionRect {
            x: 1.0 - ratio,
            y: 0.0,
            width: ratio,
            height: 1.0,
        });
        declare_zones(&mut fixture, vec![zone(4, SnapEdge::Right, part)]);
        group_per_output(&mut fixture, id);
        let group = |n: u32| Some(crate::wm::groups::GroupId(n));
        fixture.state_mut().apply_batch(vec![
            Effect::Wm(WmOp::SetGroup(id, group(2))),
            Effect::Wm(WmOp::Focus(Some(id))),
        ]);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        mod_press(
            &mut fixture,
            BTN_LEFT,
            (1405.0, 110.0),
            &[(1300.0, 350.0), (1277.0, 400.0)],
        );
        assert_eq!(fixture.state().window_output(id), Some(right), "{scenario}");
        assert!(preview(&mut fixture, left).is_some(), "{scenario}");
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            fixture.state().txn_deadline().is_some(),
            "{scenario}: it waits"
        );

        if scenario.starts_with("switch") {
            switch_left_to_the_empty_group(&mut fixture);
        }
        if scenario == "switch_back" {
            switch_left_to(&mut fixture, GroupId(1));
        }
        assert_eq!(
            fixture.state().window_focus(),
            Some(id),
            "{scenario}: on the right"
        );
        if scenario == "control_place" {
            fixture.state_mut().apply_batch(vec![Effect::Wm(WmOp::Place(
                id,
                rect(640.0, 0.0, 640.0, 800.0),
            ))]);
            fixture.roundtrip(&mut client).expect("a roundtrip");
        }
        let answers = !scenario.ends_with("timeout");
        place_the_snap(&mut fixture, &mut client, toplevel, answers);
        assert_eq!(fixture.state().windows().group(id), group(1), "{scenario}");
        assert_eq!(told_group(&fixture), Some(Some(GroupId(1))), "{scenario}");
        if !answers {
            take_configure(&mut fixture, &mut client, toplevel);
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(fixture.state().window_output(id), Some(left), "{scenario}");
        assert_eq!(fixture.state().windows().group(id), group(1), "{scenario}");
        let switched_away = matches!(scenario, "switch" | "switch_timeout");
        assert_eq!(
            fixture.state().windows().is_shown(id),
            !switched_away,
            "{scenario}"
        );
        if matches!(scenario, "control" | "control_place" | "switch_back") {
            assert_eq!(fixture.state().window_focus(), Some(id), "{scenario}");
            assert_eq!(client.keyboard_focus(), Some(toplevel.into()), "{scenario}");
        }
        if switched_away {
            assert_eq!(fixture.state().window_focus(), None, "{scenario}");
            switch_left_to(&mut fixture, GroupId(1));
            fixture.roundtrip(&mut client).expect("a roundtrip");
            assert!(fixture.state().windows().is_shown(id), "{scenario}: back");
        }
        fixture
            .state()
            .windows()
            .verify_invariants()
            .expect("the invariants hold");
    }
}

/// A 64x48 window of the right output's group 2, which has the focus, dropped in the right
/// half of the left output (group 1) while most of it is still on the right: its snap waits
/// for the client.
fn dropped_onto_the_left() -> (Fixture, TestClient, ClientToplevel, WindowId) {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (1400.0, 100.0));
    let id = only_window(&fixture);
    let half_right = SnapResult::Rect(FractionRect {
        x: 0.5,
        y: 0.0,
        width: 0.5,
        height: 1.0,
    });
    declare_zones(&mut fixture, vec![zone(4, SnapEdge::Right, half_right)]);
    group_per_output(&mut fixture, id);
    fixture.state_mut().apply_batch(vec![
        Effect::Wm(WmOp::SetGroup(id, Some(crate::wm::groups::GroupId(2)))),
        Effect::Wm(WmOp::Focus(Some(id))),
    ]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (1405.0, 110.0),
        &[(1300.0, 350.0), (1277.0, 400.0)],
    );
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().txn_deadline().is_some(), "the snap waits");
    (fixture, client, toplevel, id)
}

/// Codex's re-review of 8d1a863e: two places of the policy's while a drop onto the left
/// output waits, one on the left (in the drop's part) and one on the right, in either order,
/// in one batch or two. The later decides, when the batches apply, whether the window joins
/// the drop's group 1: on the left it does, on the right it stays in group 2; either way it
/// is shown on its output with the focus and the keyboard.
#[test]
fn the_later_of_two_places_decides_whether_a_drop_joins_its_group() {
    let [left_x, right_x] = [640.0, 1400.0];
    for (xs, one_batch) in [
        ([left_x, right_x], true),
        ([right_x, left_x], true),
        ([left_x, right_x], false),
        ([right_x, left_x], false),
    ] {
        let case = format!("{xs:?}, one batch: {one_batch}");
        let (mut fixture, mut client, toplevel, id) = dropped_onto_the_left();
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let places: Vec<Effect> = xs
            .iter()
            .map(|&x| Effect::Wm(WmOp::Place(id, rect(x, 0.0, 640.0, 800.0))))
            .collect();
        if one_batch {
            fixture.state_mut().apply_batch(places);
        } else {
            for place in places {
                fixture.state_mut().apply_batch(vec![place]);
            }
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configure(&mut fixture, &mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(fixture.state().txn_deadline(), None, "{case}");
        assert_eq!(
            window_rect(&fixture),
            rect(xs[1], 0.0, 640.0, 800.0),
            "{case}"
        );
        let (output, group) = if xs[1] == left_x {
            (left, crate::wm::groups::GroupId(1))
        } else {
            (right, crate::wm::groups::GroupId(2))
        };
        assert_eq!(fixture.state().window_output(id), Some(output), "{case}");
        assert_eq!(fixture.state().windows().group(id), Some(group), "{case}");
        assert!(fixture.state().windows().is_shown(id), "{case}");
        assert_eq!(fixture.state().window_focus(), Some(id), "{case}");
        assert_eq!(client.keyboard_focus(), Some(toplevel.into()), "{case}");
        fixture
            .state()
            .windows()
            .verify_invariants()
            .expect("the invariants hold");
    }
}

/// The policy switches the left output to group 3, which no window is in.
fn switch_left_to_the_empty_group(fixture: &mut Fixture) {
    switch_left_to(fixture, GroupId(3));
}

/// The policy switches the left output to `group`.
fn switch_left_to(fixture: &mut Fixture, group: GroupId) {
    let [left, _] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture.state_mut().apply_commands(
        vec![Command::ActivateGroup {
            output: PolicyOutputId(left.0),
            group,
            transition: None,
        }],
        2,
    );
}

/// The waiting snap's place applies: the client takes the size (`answers`), or the batch's
/// deadline passes.
fn place_the_snap(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    answers: bool,
) {
    if answers {
        take_configure(fixture, client, toplevel);
    } else {
        let deadline = fixture.state().txn_deadline().expect("a batch waits");
        fixture.state_mut().apply_due_batches(deadline);
        fixture.roundtrip(client).expect("a roundtrip");
    }
}

/// Window `id` (of `toplevel`) is hidden and has neither the focus nor the keyboard; the
/// keyboard left it since the last check once if `left_now`, else not at all, and never came
/// back; the policy was told, since event `told`, once that no window has the focus.
fn switched_away(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    told: usize,
    left_now: bool,
) {
    fixture.roundtrip(client).expect("a roundtrip");
    assert!(!fixture.state().windows().is_shown(id), "hidden");
    assert_eq!(fixture.state().window_focus(), None);
    assert_eq!(client.keyboard_focus(), None, "the keyboard left it");
    let keyboard: Vec<SeatEvent> = client
        .take_seat_events()
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::KeyboardEnter { .. } | SeatEvent::KeyboardLeave { .. }
            )
        })
        .collect();
    let left = SeatEvent::KeyboardLeave {
        surface: Some(toplevel),
    };
    assert_eq!(keyboard, if left_now { vec![left] } else { vec![] });
    let focus_told: Vec<&Event> = fixture.state().policy_events()[told..]
        .iter()
        .filter(|e| matches!(e, Event::FocusChanged(_)))
        .collect();
    assert_eq!(focus_told, [&Event::FocusChanged(None)]);
    fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("the invariants hold");
}

/// A drop in a zone whose part is the size the window has places it at once: the landing
/// ends with that place, and the window's group hides it again as it would any other window
/// (a switch of its output's group takes it and its focus away).
#[test]
fn a_snap_at_the_size_the_window_has_ends_its_landing() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (300.0, 0.0));
    let [left, _] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(300.0, 0.0, 640.0, 800.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(300.0, 0.0, 640.0, 800.0));
    declare_zones(&mut fixture, vec![zone(4, SnapEdge::Left, half_left())]);
    group_per_output(&mut fixture, id);

    mod_press(
        &mut fixture,
        BTN_LEFT,
        (310.0, 400.0),
        &[(100.0, 400.0), (3.0, 400.0)],
    );
    let watch = FocusWatch::start(&mut fixture, &mut client, id);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        window_rect(&fixture),
        rect(0.0, 0.0, 640.0, 800.0),
        "at once"
    );
    watch.kept(&mut fixture, &mut client, toplevel);

    fixture.state_mut().apply_effect(Effect::Wm(WmOp::ShowGroup(
        left,
        Some(crate::wm::groups::GroupId(9)),
    )));
    assert!(fixture.state().windows().hidden_by_group(id), "landed");
    assert_eq!(fixture.state().window_focus(), None);
}

/// Codex's review of eb2faac9 (its #2): a wide window snapped to a narrow part at the right
/// edge of the output it is on. The snap's place applies as its client takes the narrow size;
/// at the window's old width that place would hang mostly over the other output, whose group
/// would hide it. It keeps the focus: the commit's batch is settled once the window manager
/// took that size (since the review of c960a093). At the batch's deadline (no commit), the
/// place puts it there at its old width and it still loses the focus: open, as before.
#[test]
fn a_wide_window_snapped_to_a_narrow_part_keeps_the_focus() {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (100.0, 0.0));
    let id = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(100.0, 0.0, 900.0, 600.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(100.0, 0.0, 900.0, 600.0));
    let quarter_right = SnapResult::Rect(FractionRect {
        x: 0.75,
        y: 0.0,
        width: 0.25,
        height: 1.0,
    });
    declare_zones(&mut fixture, vec![zone(4, SnapEdge::Right, quarter_right)]);
    group_per_output(&mut fixture, id);

    // Held 10 px from its right edge: at the drop all of it is on the left output.
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (990.0, 300.0),
        &[(1100.0, 350.0), (1275.0, 400.0)],
    );
    let watch = FocusWatch::start(&mut fixture, &mut client, id);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    watch.kept(&mut fixture, &mut client, toplevel);
    take_configure(&mut fixture, &mut client, toplevel);

    assert_eq!(window_rect(&fixture), rect(960.0, 0.0, 320.0, 800.0));
    watch.kept(&mut fixture, &mut client, toplevel);
}

/// What tells whether a window keeps the focus from a point on: the window manager's focus,
/// the keyboard, and the focus the policy is told.
struct FocusWatch {
    id: WindowId,
    told_before: usize,
}

impl FocusWatch {
    /// Window `id` has the focus now; the client's seat events so far are dropped.
    fn start(fixture: &mut Fixture, client: &mut TestClient, id: WindowId) -> Self {
        fixture.roundtrip(client).expect("a roundtrip");
        assert_eq!(fixture.state().window_focus(), Some(id), "focused at first");
        client.take_seat_events();
        Self {
            id,
            told_before: fixture.state().policy_events().len(),
        }
    }

    /// The window still has the focus, its client's toplevel kept the keyboard, and the
    /// policy was told of no change of the focus since the start.
    fn kept(&self, fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
        fixture.roundtrip(client).expect("a roundtrip");
        assert_eq!(fixture.state().window_focus(), Some(self.id));
        assert!(fixture.state().windows().is_shown(self.id), "shown");
        let left: Vec<SeatEvent> = client
            .take_seat_events()
            .into_iter()
            .filter(|e| matches!(e, SeatEvent::KeyboardLeave { .. }))
            .collect();
        assert_eq!(
            left,
            [],
            "the keyboard stays on {toplevel:?}, the focused window"
        );
        assert_eq!(
            client.keyboard_focus(),
            Some(toplevel.into()),
            "the keyboard is on the focused window"
        );
        let told: Vec<&Event> = fixture.state().policy_events()[self.told_before..]
            .iter()
            .filter(|e| matches!(e, Event::FocusChanged(_)))
            .collect();
        assert_eq!(told, Vec::<&Event>::new(), "no change of the focus told");
    }
}

/// The group the policy was told the window of the last move or resize is in when it ended.
fn told_group(fixture: &Fixture) -> Option<Option<GroupId>> {
    fixture
        .state()
        .policy_events()
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::WindowChanged {
                info,
                reason: ChangeReason::Interactive,
                ..
            } => Some(info.group),
            _ => None,
        })
}

/// m4-stage2-freeze 7.1 (CP-M4-2 K4-1): a window snapped on another output joins the group
/// that output showed at the drop (the dropped output's group then, as WF's; a switch of that
/// output while the window is on its way does not change it: CP-M4-3 Q2-4), once it gets
/// there, though most of it was still on the output it came from at the drop: in a zone of
/// the policy's or at the top edge, whether its client takes the size (`answers`) or the
/// batch's 100 ms pass. The policy is told so once it is there. It keeps the focus all along.
fn a_window_snapped_on_another_output_joins_its_group(zones: Option<Vec<SnapZone>>, answers: bool) {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let (mut fixture, mut client, toplevel) = window_at(fixture, false, (1200.0, 300.0));
    let [_, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let id = only_window(&fixture);
    let at_top = zones.is_none();
    if let Some(zones) = zones {
        declare_zones(&mut fixture, zones);
    }
    group_per_output(&mut fixture, id);

    // Held 60 px from its left edge: most of it stays on the left output.
    let drop = if at_top {
        (1285.0, 3.0)
    } else {
        (1283.0, 400.0)
    };
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (1260.0, 310.0),
        &[(1270.0, 350.0), drop],
    );
    assert!(preview(&mut fixture, right).is_some());
    let watch = FocusWatch::start(&mut fixture, &mut client, id);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state().windows().is_shown(id),
        "shown where it was until it is placed"
    );
    watch.kept(&mut fixture, &mut client, toplevel);
    if answers {
        take_configure(&mut fixture, &mut client, toplevel);
    } else {
        let deadline = fixture.state().txn_deadline().expect("a batch waits");
        fixture.state_mut().apply_due_batches(deadline);
    }
    watch.kept(&mut fixture, &mut client, toplevel);

    assert_eq!(window_rect(&fixture).left(), 1280.0, "on the right output");
    assert_eq!(
        fixture.state().windows().group(id),
        fixture.state().windows().shown_group(right)
    );
    assert!(fixture.state().windows().shown_at(id).is_some(), "shown");
    let world = fixture.state_mut().policy_world_now();
    assert_eq!(world.windows[0].group, Some(GroupId(2)));
    assert_eq!(told_group(&fixture), Some(Some(GroupId(2))));
}

#[test]
fn a_window_snapped_in_a_zone_on_another_output_joins_its_group() {
    let zones = || Some(vec![zone(4, SnapEdge::Left, half_left())]);
    a_window_snapped_on_another_output_joins_its_group(zones(), true);
    a_window_snapped_on_another_output_joins_its_group(zones(), false);
}

#[test]
fn a_window_maximized_on_another_output_joins_its_group() {
    a_window_snapped_on_another_output_joins_its_group(None, true);
    a_window_snapped_on_another_output_joins_its_group(None, false);
}

/// The policy (a host of version 2) declares groups 1 and 3 (empty) on the left output and
/// group 2 on the right one, and puts window `id` in group 1.
fn group_per_output(fixture: &mut Fixture, id: WindowId) {
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let group = |n: u32, on: &str| GroupDecl {
        id: GroupId(n),
        name: String::new(),
        output: Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: on.into(),
        }),
        cell: None,
    };
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(vec![
                group(1, "fixture-1"),
                group(2, "fixture-2"),
                group(3, "fixture-1"),
            ]),
            Command::SetGroup {
                id: policy_window(id),
                group: Some(GroupId(1)),
            },
        ],
        2,
    );
    assert_eq!(
        fixture.state().windows().shown_group(left),
        Some(crate::wm::groups::GroupId(1))
    );
    assert_eq!(
        fixture.state().windows().shown_group(right),
        Some(crate::wm::groups::GroupId(2))
    );
}

/// Note 3 (2026-11-16): a snapped window that goes fullscreen is no longer snapped, and
/// leaves fullscreen back on the part it was snapped to, at that size (not tiled).
#[test]
fn a_snapped_window_leaves_fullscreen_back_on_its_part() {
    let (mut fixture, mut client, toplevel) =
        window_at(Fixture::new().expect("a fixture"), false, (300.0, 300.0));
    declare_zones(&mut fixture, vec![zone(4, SnapEdge::Left, half_left())]);
    mod_press(
        &mut fixture,
        BTN_LEFT,
        (310.0, 310.0),
        &[(100.0, 300.0), (3.0, 400.0)],
    );
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 640.0, 800.0));

    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));

    client.unset_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, asked) = last_configure(&client, toplevel);
    assert_eq!(asked.size, (640, 800), "the size of its part");
    assert!(!asked.fullscreen);
    assert_eq!(client.tiled(toplevel), [false; 4]);
    take_configure(&mut fixture, &mut client, toplevel);
    assert_eq!(window_rect(&fixture), rect(0.0, 0.0, 640.0, 800.0));
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
}
