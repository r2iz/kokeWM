// SPDX-License-Identifier: GPL-3.0-or-later
//! The tiled edges the policy says (`SetTiled`, a manage reply's) against the headless
//! fixture: what the client is told and in how many configures, with places, size modes,
//! snaps and the initial configure.

use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::Batch;
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient, ToplevelConfigure};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};

/// [left, right, top, bottom], as the test client reads them.
const ALL: [bool; 4] = [true; 4];
const NONE: [bool; 4] = [false; 4];

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
}

fn edges([left, right, top, bottom]: [bool; 4]) -> TiledEdges {
    TiledEdges {
        left,
        right,
        top,
        bottom,
    }
}

/// One mapped 64x48 window at (100, 100), its configures answered.
fn one_window() -> (Fixture, TestClient, ClientToplevel, WindowId) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("a window");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect(100.0, 100.0, 64.0, 48.0))));
    settle(&mut fixture, &mut client, toplevel);
    (fixture, client, toplevel, id)
}

/// Lets the client answer the configure it received last, if it has not, at its size.
fn settle(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    fixture.roundtrip(client).expect("a roundtrip");
    if client.is_configured(toplevel) {
        let (serial, configure) = last(client, toplevel);
        let (width, height) = configure.size;
        client.ack_configure(toplevel, serial).expect("acked");
        if width > 0 && height > 0 {
            client
                .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
                .expect("committed");
        }
    }
    fixture.roundtrip(client).expect("a roundtrip");
}

fn last(client: &TestClient, toplevel: ClientToplevel) -> (u32, ToplevelConfigure) {
    *client
        .configures(toplevel)
        .last()
        .expect("a configure was received")
}

fn count(client: &TestClient, toplevel: ClientToplevel) -> usize {
    client.configures(toplevel).len()
}

fn tiled(id: WindowId, at: [bool; 4]) -> Effect {
    Effect::Tiled(id, edges(at))
}

#[test]
fn set_tiled_tells_the_client_once_and_only_a_change() {
    let (mut fixture, mut client, toplevel, id) = one_window();
    let before = count(&client, toplevel);
    let size = last(&client, toplevel).1.size;

    fixture.state_mut().apply_effect(tiled(id, ALL));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before + 1, "one configure");
    assert_eq!(client.tiled(toplevel), ALL);
    assert_eq!(
        last(&client, toplevel).1.size,
        size,
        "the size it was asked"
    );

    fixture.state_mut().apply_effect(tiled(id, ALL));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before + 1, "the same edges again");

    fixture
        .state_mut()
        .apply_effect(tiled(id, [true, false, true, true]));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before + 2);
    assert_eq!(client.tiled(toplevel), [true, false, true, true]);
}

/// A Sway-like layout's batch: the edges and a place with a new size go out in one
/// configure, whichever the policy sent first, and the place waits for it as before.
#[test]
fn set_tiled_and_a_place_with_a_new_size_go_out_in_one_configure() {
    for tiled_first in [true, false] {
        let (mut fixture, mut client, toplevel, id) = one_window();
        let before = count(&client, toplevel);
        let place = Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 640.0, 800.0)));
        let effects = if tiled_first {
            vec![tiled(id, ALL), place]
        } else {
            vec![place, tiled(id, ALL)]
        };

        fixture.state_mut().apply_batch(effects);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(count(&client, toplevel), before + 1, "first: {tiled_first}");
        assert_eq!(last(&client, toplevel).1.size, (640, 800));
        assert_eq!(client.tiled(toplevel), ALL);
        assert_eq!(
            fixture.state().windows().rect(id),
            Some(rect(100.0, 100.0, 64.0, 48.0)),
            "the place waits for the size"
        );

        settle(&mut fixture, &mut client, toplevel);
        assert_eq!(
            fixture.state().windows().rect(id),
            Some(rect(0.0, 0.0, 640.0, 800.0))
        );
    }
}

/// A move that keeps the size applies at once, and the edges go out alone.
#[test]
fn set_tiled_with_a_move_applies_the_move_at_once() {
    let (mut fixture, mut client, toplevel, id) = one_window();
    let before = count(&client, toplevel);
    fixture.state_mut().apply_batch(vec![
        Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 64.0, 48.0))),
        tiled(id, [true, false, true, false]),
    ]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().windows().rect(id),
        Some(rect(0.0, 0.0, 64.0, 48.0))
    );
    assert_eq!(count(&client, toplevel), before + 1);
    assert_eq!(client.tiled(toplevel), [true, false, true, false]);
    assert_eq!(fixture.state().txn_deadline(), None, "nothing waits");
}

#[test]
fn a_maximize_and_a_fullscreen_tell_no_edges_and_their_end_tells_them_again() {
    for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
        let (mut fixture, mut client, toplevel, id) = one_window();
        fixture.state_mut().apply_effect(tiled(id, ALL));
        settle(&mut fixture, &mut client, toplevel);

        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMode(id, mode)));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.tiled(toplevel), NONE, "{mode:?}");
        settle(&mut fixture, &mut client, toplevel);

        let before = count(&client, toplevel);
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(count(&client, toplevel), before + 1, "one configure");
        let (_, restored) = last(&client, toplevel);
        assert!(!restored.maximized && !restored.fullscreen);
        assert_eq!(restored.size, (64, 48));
        assert_eq!(client.tiled(toplevel), ALL, "{mode:?}");
    }
}

#[test]
fn edges_set_in_a_maximize_go_out_with_its_end() {
    let (mut fixture, mut client, toplevel, id) = one_window();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    settle(&mut fixture, &mut client, toplevel);
    let before = count(&client, toplevel);

    fixture.state_mut().apply_effect(tiled(id, ALL));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before, "nothing to tell yet");

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before + 1);
    assert_eq!(client.tiled(toplevel), ALL);
}

/// A snap tells its own edges over the policy's while it lasts; the policy's edges set
/// meanwhile wait for its end (a move out of it), and then go out.
#[test]
fn a_snap_tells_its_edges_until_it_ends() {
    let (mut fixture, mut client, toplevel, id) = one_window();
    fixture
        .state_mut()
        .apply_effect(tiled(id, [false, true, false, false]));
    settle(&mut fixture, &mut client, toplevel);

    let mut batch = Batch::default();
    fixture.state_mut().snap_to(
        id,
        rect(0.0, 0.0, 640.0, 800.0),
        (OutputId(0), rect(0.0, 0.0, 1280.0, 800.0)),
        rect(100.0, 100.0, 64.0, 48.0),
        &mut batch,
    );
    fixture.state_mut().commit_batch(batch);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.tiled(toplevel),
        [true, false, true, true],
        "the snap's"
    );
    settle(&mut fixture, &mut client, toplevel);

    let before = count(&client, toplevel);
    fixture.state_mut().apply_effect(tiled(id, ALL));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before, "the snap's still");
    assert!(fixture.state().windows().is_snapped(id));

    let mut batch = Batch::default();
    fixture.state_mut().unsnap(id, &mut batch);
    fixture.state_mut().commit_batch(batch);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(count(&client, toplevel), before + 1);
    assert_eq!(last(&client, toplevel).1.size, (64, 48));
    assert_eq!(client.tiled(toplevel), ALL, "the policy's again");
}

/// The policy's place takes a window out of its snap: the edges set in the same batch go
/// out with the place's configure, whichever came first.
#[test]
fn a_place_of_a_snapped_window_tells_the_edges_of_its_batch() {
    for tiled_first in [true, false] {
        let (mut fixture, mut client, toplevel, id) = one_window();
        let mut batch = Batch::default();
        fixture.state_mut().snap_to(
            id,
            rect(0.0, 0.0, 640.0, 800.0),
            (OutputId(0), rect(0.0, 0.0, 1280.0, 800.0)),
            rect(100.0, 100.0, 64.0, 48.0),
            &mut batch,
        );
        fixture.state_mut().commit_batch(batch);
        settle(&mut fixture, &mut client, toplevel);
        let before = count(&client, toplevel);

        let place = Effect::Wm(WmOp::Place(id, rect(0.0, 0.0, 320.0, 400.0)));
        let effects = if tiled_first {
            vec![tiled(id, ALL), place]
        } else {
            vec![place, tiled(id, ALL)]
        };
        fixture.state_mut().apply_batch(effects);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!fixture.state().windows().is_snapped(id));
        assert_eq!(count(&client, toplevel), before + 1, "first: {tiled_first}");
        assert_eq!(last(&client, toplevel).1.size, (320, 400));
        assert_eq!(client.tiled(toplevel), ALL, "first: {tiled_first}");
    }
}

/// A window its client unmaps keeps its edges, and is told them again with its new
/// initial configure.
#[test]
fn an_unmapped_window_is_told_its_edges_again() {
    let (mut fixture, mut client, toplevel, id) = one_window();
    fixture.state_mut().apply_effect(tiled(id, ALL));
    settle(&mut fixture, &mut client, toplevel);

    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.tiled(toplevel), ALL);
    assert_eq!(fixture.state().windows().tiled(id), edges(ALL));
}

/// Window `id` snapped to the left half of a 1280x800 usable area, its configure answered.
fn snap_left(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
) {
    let mut batch = Batch::default();
    fixture.state_mut().snap_to(
        id,
        rect(0.0, 0.0, 640.0, 800.0),
        (OutputId(0), rect(0.0, 0.0, 1280.0, 800.0)),
        rect(100.0, 100.0, 64.0, 48.0),
        &mut batch,
    );
    fixture.state_mut().commit_batch(batch);
    settle(fixture, client, toplevel);
    assert_eq!(
        client.tiled(toplevel),
        [true, false, true, true],
        "the snap's"
    );
}

/// A move that keeps the size of a settled snap, or a normal state alone, takes the window
/// out of it with no configure of its own: the policy's edges, back, go out at the batch's
/// end.
#[test]
fn a_batch_that_ends_a_settled_snap_tells_the_policys_edges() {
    type Exit = fn(WindowId) -> Effect;
    let exits: [(&str, Exit); 2] = [
        ("a move", |id| {
            Effect::Wm(WmOp::Place(id, rect(10.0, 10.0, 640.0, 800.0)))
        }),
        ("normal", |id| {
            Effect::Wm(WmOp::SetMode(id, WindowMode::Normal))
        }),
    ];
    for (what, exit) in exits {
        let (mut fixture, mut client, toplevel, id) = one_window();
        fixture.state_mut().apply_effect(tiled(id, ALL));
        settle(&mut fixture, &mut client, toplevel);
        snap_left(&mut fixture, &mut client, toplevel, id);
        let before = count(&client, toplevel);

        fixture.state_mut().apply_batch(vec![exit(id)]);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!fixture.state().windows().is_snapped(id), "{what}");
        assert_eq!(count(&client, toplevel), before + 1, "{what}");
        assert_eq!(client.tiled(toplevel), ALL, "{what}");
        assert_eq!(last(&client, toplevel).1.size, (640, 800), "{what}");
    }
}

/// A snapped window its client unmaps and maps again is still snapped, and told its snap's
/// edges again; its unsnap tells the policy's.
#[test]
fn a_remapped_snapped_window_is_told_its_snaps_edges_again() {
    let (mut fixture, mut client, toplevel, id) = one_window();
    fixture
        .state_mut()
        .apply_effect(tiled(id, [false, true, false, false]));
    settle(&mut fixture, &mut client, toplevel);
    snap_left(&mut fixture, &mut client, toplevel, id);

    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().windows().is_mapped(id));
    assert!(fixture.state().windows().is_snapped(id));
    assert_eq!(
        client.tiled(toplevel),
        [true, false, true, true],
        "the snap's again"
    );
    let (serial, _) = last(&client, toplevel);
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: 640,
                height: 800,
            },
        )
        .expect("mapped again");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().windows().is_mapped(id));
    assert!(fixture.state().windows().is_snapped(id));

    let mut batch = Batch::default();
    fixture.state_mut().unsnap(id, &mut batch);
    fixture.state_mut().commit_batch(batch);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.tiled(toplevel),
        [false, true, false, false],
        "the policy's"
    );
}

/// A maximize that cancels a resize, with edges set in its batch: the resize's end tells
/// none of them on the way (the maximize tells none, and its end tells them).
#[test]
fn a_maximize_that_cancels_a_resize_tells_no_passing_edges() {
    use crate::testkit::input_codes::BTN_LEFT;
    use crate::wm::interactive::{Interaction, ResizeEdges};
    let (mut fixture, mut client, toplevel, id) = one_window();
    fixture.pointer_at(160.0, 145.0);
    fixture.button(BTN_LEFT, true);
    let corner = ResizeEdges {
        right: true,
        bottom: true,
        ..ResizeEdges::default()
    };
    assert!(
        fixture
            .state_mut()
            .begin_interactive(id, Interaction::Resize(corner), BTN_LEFT),
        "a resize"
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let seen = client.tiled_configures(toplevel).len();

    fixture.state_mut().apply_batch(vec![
        tiled(id, ALL),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)),
    ]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let told = client.tiled_configures(toplevel);
    assert!(told.len() > seen, "the maximize's configure");
    assert!(
        told[seen..].iter().all(|&t| t == NONE),
        "no edges on the way: {:?}",
        &told[seen..]
    );
    assert!(last(&client, toplevel).1.maximized);
    settle(&mut fixture, &mut client, toplevel);

    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.tiled(toplevel), ALL);
}
