// SPDX-License-Identifier: GPL-3.0-or-later
//! The depth of a subsurface tree through a compositor (L2; W5C-1): Smithay walks a tree by
//! recursion, so a request that makes one deeper than 64 subsurfaces below its root surface
//! ends its client with `wl_display.error(no_memory)`, and kokeWM serves the others. Both the
//! new parent's depth and the height of the tree it takes on count.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_upward};
use wayland_client::backend::WaylandError;

use crate::testkit::client::{ClientError, ClientSubsurface, ClientSurface, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

/// The interface, code and message of the protocol error that ended the client whose
/// roundtrip gave `result`.
fn protocol_error(result: Result<(), FixtureError>) -> (String, u32, String) {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code, e.message)
        }
        other => panic!("not a protocol error: {other:?}"),
    }
}

/// The error that ends a client whose tree became `depth` deep.
fn too_deep(depth: usize) -> (String, u32, String) {
    (
        "wl_display".to_owned(),
        2,
        format!("a subsurface tree too deep: {depth} levels (limit 64)"),
    )
}

/// `n` subsurfaces, each a child of the one before, the first a child of `parent`; the
/// deepest last.
fn chain(
    client: &mut TestClient,
    parent: impl Into<ClientSurface>,
    n: usize,
) -> Vec<ClientSubsurface> {
    let mut parent = parent.into();
    let mut made = Vec::with_capacity(n);
    for _ in 0..n {
        let subsurface = client.create_subsurface(parent, (0, 0)).expect("sent");
        parent = subsurface.into();
        made.push(subsurface);
    }
    made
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

/// How many subsurfaces deep `root`'s tree is below it.
fn depth_below(root: &WlSurface) -> usize {
    let mut deepest = 0;
    with_surface_tree_upward(
        root,
        0,
        |_, _, &depth| TraversalAction::DoChildren(depth + 1),
        |_, _, &depth| deepest = deepest.max(depth),
        |_, _, _| true,
    );
    deepest
}

/// A chain of 65 subsurfaces under a window: the 65th ends the client with `no_memory`, the
/// log tells it, and another client maps a window.
#[test]
fn a_chain_one_past_the_depth_limit_ends_its_client_with_no_memory() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    chain(&mut client, toplevel, 65);
    let ((), log) = capture(|| {
        assert_eq!(protocol_error(fixture.roundtrip(&mut client)), too_deep(65));
    });
    let ended = log.lines("a client is ended: past the depth of subsurface trees (no_memory)");
    assert_eq!(ended.len(), 1, "{log:?}");
    assert_eq!(ended[0].level, tracing::Level::WARN);
    assert_eq!(ended[0].field("depth"), Some("65"), "{:?}", ended[0]);
    assert_eq!(ended[0].field("limit"), Some("64"), "{:?}", ended[0]);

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

/// The guard: a chain of 64 subsurfaces under a window is served, and the window commits.
#[test]
fn a_chain_at_the_depth_limit_is_served() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    chain(&mut client, toplevel, 64);
    client.commit(toplevel).expect("committed");
    fixture.roundtrip(&mut client).expect("no protocol error");
    assert_eq!(depth_below(&window_surface(&fixture)), 64);
}

/// An orphan tree 32 subsurfaces deep, each part within the limit: made a child of the 32nd
/// subsurface of another chain it is served (64 deep), of the 33rd it ends the client (65).
#[test]
fn an_orphan_tree_attached_past_the_depth_limit_ends_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let parents = chain(&mut client, toplevel, 33);
    let orphan = chain(&mut client, toplevel, 32)[0];
    client.destroy_subsurface_role(orphan).expect("sent");
    fixture
        .roundtrip(&mut client)
        .expect("both chains are fine");

    client
        .make_subsurface_again(orphan, parents[31])
        .expect("sent");
    fixture.roundtrip(&mut client).expect("64 deep is fine");

    client.destroy_subsurface_role(orphan).expect("sent");
    client
        .make_subsurface_again(orphan, parents[32])
        .expect("sent");
    assert_eq!(protocol_error(fixture.roundtrip(&mut client)), too_deep(65));
}

/// A chain grown upward without a root: each new orphan surface is made the parent of the
/// chain's top, whose own parent has no parent. The tree it makes 65 deep ends the client.
#[test]
fn a_chain_grown_upward_from_orphans_past_the_depth_limit_ends_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let mut orphan = || {
        let surface = client.create_subsurface(toplevel, (0, 0)).expect("sent");
        client.destroy_subsurface_role(surface).expect("sent");
        surface
    };
    let mut top = orphan();
    let mut parents = Vec::new();
    for _ in 0..65 {
        parents.push(orphan());
    }
    for &parent in &parents[..64] {
        client.make_subsurface_again(top, parent).expect("sent");
        top = parent;
    }
    fixture.roundtrip(&mut client).expect("64 deep is fine");

    client
        .make_subsurface_again(top, parents[64])
        .expect("sent");
    assert_eq!(protocol_error(fixture.roundtrip(&mut client)), too_deep(65));
}
