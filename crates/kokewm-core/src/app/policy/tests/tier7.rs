// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients say of their toplevels (modal, the tag, the description) and the bell, as a
//! host of the seventh stage is told of them, and that lower ones are told nothing.

use koke_policy::check::MAX_TOPLEVEL_TAG;
use koke_policy::contract::{Event, ManageHints, RequestKind, ToPolicy, WindowInfo};

use wayland_protocols::xdg::dialog::v1::client::xdg_dialog_v1::XdgDialogV1;

use super::{Hosted, placed};
use crate::app::policy::bridge::{Change, policy_window};
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;

fn hosted(version: u32) -> Hosted {
    let fixture = Fixture::new().expect("a fixture");
    Hosted::speaking(fixture, RemoteLimits::default(), version)
}

/// A dialog of a window.
struct Dialog {
    top: ClientToplevel,
    object: XdgDialogV1,
    /// What the host was asked about it.
    hints: ManageHints,
    /// What the host was told as it mapped.
    info: WindowInfo,
}

/// A window with a dialog that says all it can before its first commit, both placed.
fn dialog(hosted: &mut Hosted, client: &mut TestClient) -> Dialog {
    let parent = hosted.map_placed(client, 0.0, 0.0);
    let top = client.create_toplevel_without_commit().expect("a toplevel");
    client.set_parent(top, parent).expect("a request");
    let object = client.xdg_dialog(top).expect("a dialog");
    object.set_modal();
    let long = "t".repeat(MAX_TOPLEVEL_TAG + 1);
    client.set_toplevel_tag(top, &long).expect("a request");
    client
        .set_toplevel_description(top, "保存の確認")
        .expect("a request");
    client.commit(top).expect("the initial commit");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    let request = hosted.request();
    let RequestKind::Manage { ref hints, .. } = request.kind else {
        panic!("a new window: {request:?}");
    };
    let hints = hints.clone();
    hosted.answer(&request, placed(100.0, 100.0));
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(top).expect("attached");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    let mapped = hosted.host.pending().into_iter().find_map(|msg| match msg {
        ToPolicy::Event(Event::WindowMapped(info)) => Some(info),
        _ => None,
    });
    Dialog {
        top,
        object,
        hints,
        info: mapped.expect("told of the window"),
    }
}

/// The bells the host was told since it last read.
fn bells(hosted: &mut Hosted) -> Vec<Option<koke_policy::contract::PolicyWindowId>> {
    let told = hosted.host.pending();
    told.into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::Bell(window)) => Some(window),
            _ => None,
        })
        .collect()
}

#[test]
fn a_host_is_told_what_a_client_says_of_its_dialog() {
    let mut hosted = hosted(7);
    let mut client = hosted.fixture.connect().expect("a client");
    let Dialog { hints, info, .. } = dialog(&mut hosted, &mut client);
    let tag = "t".repeat(MAX_TOPLEVEL_TAG);
    assert!(hints.modal && info.modal);
    assert!(hints.parent.is_some());
    assert_eq!((&hints.toplevel_tag, &info.toplevel_tag), (&tag, &tag));
    assert_eq!(hints.toplevel_description, "保存の確認");
    assert_eq!(info.toplevel_description, "保存の確認");
    assert_eq!(info.tag, "", "the policy's own tag");
}

/// Below the seventh stage a host gets the same worlds without them, and no bell.
#[test]
fn a_lower_host_is_told_none_of_it() {
    for version in 2..=6 {
        let mut hosted = hosted(version);
        let mut client = hosted.fixture.connect().expect("a client");
        let Dialog {
            top, hints, info, ..
        } = dialog(&mut hosted, &mut client);
        assert!(!hints.modal && !info.modal, "stage {version}");
        for said in [
            hints.toplevel_tag,
            hints.toplevel_description,
            info.toplevel_tag,
            info.toplevel_description,
        ] {
            assert_eq!(said, "", "stage {version}");
        }
        client.ring_bell(Some(top.into())).expect("a request");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(bells(&mut hosted), [], "stage {version}");
    }
}

/// What a client says anew of a mapped dialog comes with the next message's world; below the
/// seventh stage the window is not told again for it.
#[test]
fn a_later_change_comes_with_the_next_message() {
    for version in [6, 7] {
        let mut hosted = hosted(version);
        let mut client = hosted.fixture.connect().expect("a client");
        let dialog = dialog(&mut hosted, &mut client);
        dialog.object.unset_modal();
        client
            .set_toplevel_tag(dialog.top, "later")
            .expect("a request");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(hosted.host.pending(), [], "no message of its own");

        let state = hosted.fixture.state_mut();
        let other = (state.windows().world().stack)
            .into_iter()
            .find(|&id| policy_window(id) != dialog.info.id)
            .expect("its parent");
        state.tell_policy(Change::ClientChanged(other));
        let told: Vec<_> = (hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::WorldDelta(delta) => Some(delta.windows),
                _ => None,
            })
            .flatten()
            .filter(|info| info.id == dialog.info.id)
            .map(|info| (info.modal, info.toplevel_tag))
            .collect();
        let anew = [(false, "later".to_owned())];
        let expected = if version == 7 { &anew[..] } else { &[] };
        assert_eq!(told, expected, "stage {version}");
    }
}

/// A bell is told with its window, or without one, on a locked screen too; one too soon after
/// the client's last is not.
#[test]
fn a_host_hears_the_bell() {
    let mut hosted = hosted(7);
    let mut client = hosted.fixture.connect().expect("a client");
    let mut other = hosted.fixture.connect().expect("a client");
    let top = hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.fixture.state().windows().world().stack[0];
    bells(&mut hosted);
    for _ in 0..5 {
        client.ring_bell(Some(top.into())).expect("a request");
    }
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(bells(&mut hosted), [Some(policy_window(id))], "once");

    other.lock_session().expect("a lock");
    other.ring_bell(None).expect("a request");
    hosted.fixture.roundtrip(&mut other).expect("a roundtrip");
    assert_eq!(bells(&mut hosted), [None]);
}
