// SPDX-License-Identifier: GPL-3.0-or-later
//! A subsurface's place in its parent's stack (`wl_subsurface.place_above` and
//! `place_below`) through a compositor (L2; the vendored Smithay's patch 18): a subsurface
//! placed against itself ends its client with `bad_surface`, as the protocol says, and
//! kokeWM serves the others; placed against a sibling or its parent, it moves there. And
//! what a commit leaves for the end of its dispatch: the pointer.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_upward};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_subsurface;

use crate::testkit::client::{ClientError, Placement};
use crate::testkit::fixture::{Fixture, FixtureError};

/// The interface and code of the protocol error that ended the client whose roundtrip gave
/// `result`.
fn protocol_error(result: Result<(), FixtureError>) -> (String, u32) {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code)
        }
        other => panic!("not a protocol error: {other:?}"),
    }
}

/// The server's surface of the fixture's only window.
fn window_surface(fixture: &Fixture) -> WlSurface {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    let (_, record) = windows.iter().next().expect("one window");
    record
        .window()
        .toplevel()
        .expect("a toplevel")
        .wl_surface()
        .clone()
}

/// The surfaces of `root`'s tree in the order they are drawn, the farthest first.
fn stack(root: &WlSurface) -> Vec<WlSurface> {
    let mut stack = Vec::new();
    with_surface_tree_upward(
        root,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |surface, _, _| stack.push(surface.clone()),
        |_, _, _| true,
    );
    stack
}

/// A window's one subsurface, the last of its parent's stack, placed against itself: its
/// client is ended with `wl_subsurface.bad_surface`, and another client maps a window.
fn placed_against_itself(placement: Placement) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client.commit(toplevel).expect("committed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client
        .place_subsurface(subsurface, placement, subsurface)
        .expect("sent");
    assert_eq!(
        protocol_error(fixture.roundtrip(&mut client)),
        (
            "wl_subsurface".to_owned(),
            wl_subsurface::Error::BadSurface as u32
        )
    );

    let mut other = fixture.connect().expect("another client");
    fixture
        .map_toplevel(&mut other)
        .expect("another client's window");
    drop(client);
    fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(
        fixture.state().windows().len(),
        1,
        "the other client's window alone"
    );
    fixture
        .roundtrip(&mut other)
        .expect("the other client stays");
}

/// RC-08: `place_above` naming the subsurface itself, the last child, made Smithay insert
/// it past the end of the stack (a panic that ended kokeWM).
#[test]
fn a_subsurface_placed_above_itself_ends_its_client_with_bad_surface() {
    placed_against_itself(Placement::Above);
}

/// RC-08: `place_below` naming the subsurface itself was taken as a valid request that
/// changed nothing.
#[test]
fn a_subsurface_placed_below_itself_ends_its_client_with_bad_surface() {
    placed_against_itself(Placement::Below);
}

/// The guard of the two above: two subsurfaces A and B of a window, A made first, placed
/// against the sibling and the parent. A above B draws the parent, B, A; then A below the
/// parent draws A, the parent, B. The client gets no error.
#[test]
fn a_subsurface_placed_against_a_sibling_or_its_parent_moves_there() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let a = client.create_subsurface(toplevel, (0, 0)).expect("A");
    let b = client.create_subsurface(toplevel, (8, 0)).expect("B");
    client.commit(toplevel).expect("committed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let root = window_surface(&fixture);
    let made = stack(&root);
    assert_eq!(made.len(), 3, "the parent, A, B");
    let (parent, a_surface, b_surface) = (made[0].clone(), made[1].clone(), made[2].clone());
    assert_eq!(parent, root, "a new subsurface is above its parent");

    client
        .place_subsurface(a, Placement::Above, b)
        .expect("sent");
    client.commit(toplevel).expect("committed");
    fixture.roundtrip(&mut client).expect("no protocol error");
    assert_eq!(
        stack(&root),
        [parent.clone(), b_surface.clone(), a_surface.clone()]
    );

    client
        .place_subsurface(a, Placement::Below, toplevel)
        .expect("sent");
    client.commit(toplevel).expect("committed");
    fixture.roundtrip(&mut client).expect("no protocol error");
    assert_eq!(stack(&root), [a_surface, parent, b_surface]);
}

/// A commit that puts something else under a still pointer leaves the pointer where it was
/// until it is settled, once for all the commits a dispatch applied.
#[test]
fn the_pointer_follows_the_commits_of_a_dispatch_once_settled() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let under = |fixture: &Fixture| fixture.state().seat.pointer.current_focus();
    let window = window_surface(&fixture);
    assert_eq!(under(&fixture), Some(window.clone()));

    client
        .set_input_region(toplevel, [40, 40, 1, 1], &[])
        .expect("a region");
    client.commit(toplevel).expect("committed");
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(under(&fixture), Some(window), "not at the commit");
    fixture.state_mut().settle_pointer();
    assert_eq!(under(&fixture), None, "its input region left the pointer");
}
