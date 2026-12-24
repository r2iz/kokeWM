// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-toplevel-tag against the headless fixture: what the window manager keeps of a tag, and
//! requests for toplevels that are gone.

use koke_policy::check::{MAX_TOPLEVEL_DESCRIPTION, MAX_TOPLEVEL_TAG};

use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::wm::ToplevelTag;

fn said(tag: &str, description: &str) -> ToplevelTag {
    ToplevelTag {
        tag: tag.into(),
        description: description.into(),
    }
}

/// The tag of the only window.
fn kept(fixture: &Fixture) -> ToplevelTag {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    let (id, _) = windows.iter().next().expect("a window");
    windows.toplevel_tag(id).expect("a live window").clone()
}

fn connected() -> (Fixture, TestClient) {
    let mut fixture = Fixture::new().expect("a fixture");
    let client = fixture.connect().expect("a client");
    (fixture, client)
}

/// A tag set before the first commit is known with it, needs no commit later on, and goes
/// when the client unmaps the window.
#[test]
fn a_tag_counts_at_once_until_the_window_unmaps() {
    let (mut fixture, mut client) = connected();
    let top = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_toplevel_tag(top, "main").expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(kept(&fixture), said("main", ""));

    client.commit(top).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(top).expect("mapped");
    client
        .set_toplevel_description(top, "The main window")
        .expect("a request");
    client.set_toplevel_tag(top, "settings").expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let now = said("settings", "The main window");
    assert_eq!(kept(&fixture), now);
    assert_eq!(
        fixture.state().windows().world().windows[0].toplevel_tag,
        now
    );

    client.unmap(top).expect("a commit without a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(kept(&fixture), said("", ""));
    client.set_toplevel_tag(top, "again").expect("a request");
    client.ack_configure_and_attach(top).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        kept(&fixture),
        said("again", ""),
        "set for the next mapping"
    );
}

/// What a client may say is as long as a Wayland message; what kokeWM keeps is cut where the
/// contract's caps are, at a character's boundary.
#[test]
fn a_long_tag_is_cut() {
    let (mut fixture, mut client) = connected();
    let top = fixture.map_toplevel(&mut client).expect("mapped");
    let long = "あ".repeat(1000);
    client.set_toplevel_tag(top, &long).expect("a request");
    client
        .set_toplevel_description(top, &long)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let ToplevelTag { tag, description } = kept(&fixture);
    assert_eq!(tag, "あ".repeat(MAX_TOPLEVEL_TAG / 3));
    assert_eq!(description, "あ".repeat(MAX_TOPLEVEL_DESCRIPTION / 3));
}

/// A tag changes nothing kokeWM draws.
#[test]
fn a_tag_asks_for_no_frame() {
    let (mut fixture, mut client) = connected();
    let top = fixture.map_toplevel(&mut client).expect("mapped");
    fixture.state_mut().take_redraw();
    client.set_toplevel_tag(top, "main").expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().redraw_pending());
}

/// The tag of one toplevel is that window's alone, also after another took its surface's
/// place in the client.
#[test]
fn a_tag_goes_with_its_toplevel() {
    let (mut fixture, mut client) = connected();
    let first = fixture.map_toplevel(&mut client).expect("mapped");
    client.set_toplevel_tag(first, "first").expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.destroy_toplevel(first).expect("destroyed");
    let _second = fixture.map_toplevel(&mut client).expect("mapped");
    assert_eq!(kept(&fixture), said("", ""));
}
