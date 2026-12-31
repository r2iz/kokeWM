// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's messages as a host of the eighth stage gets them, and the overlays it shows; that
//! lower ones have neither.

use std::time::Duration;

use koke_policy::contract::ui::{UiLength, UiNode, UiNodeId, UiStyle, UiVec2};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, Event, Overlay, OverlayAnchor, OverlayId,
    PolicyMessage, ShowOverlay, ToPolicy,
};
use koke_policy::message::MOST;

use super::Hosted;
use crate::app::census_keys::OSD_OVERLAYS;
use crate::app::policy::messages::NotSent;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;

fn hosted(version: u32) -> Hosted {
    let fixture = Fixture::new().expect("a fixture");
    Hosted::speaking(fixture, RemoteLimits::default(), version)
}

fn message(hosted: &mut Hosted, body: &str) -> Result<(), NotSent> {
    let state = hosted.fixture.state_mut();
    state.send_policy_message("volume".into(), body.into())
}

/// The bodies of the messages the host was told since it last read.
fn bodies(hosted: &mut Hosted) -> Vec<String> {
    let told = hosted.host.pending();
    told.into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::Message(PolicyMessage { name, body })) => {
                assert_eq!(name, "volume");
                Some(body)
            }
            _ => None,
        })
        .collect()
}

fn show(id: u32, side: f32) -> Command {
    let style = UiStyle {
        width: Some(UiLength::Px(side)),
        height: Some(UiLength::Px(40.0)),
        ..UiStyle::default()
    };
    let overlay = Overlay {
        tree: UiNode {
            style: Some(style),
            ..UiNode::new(UiNodeId(1))
        },
        output: None,
        anchor: OverlayAnchor::Bottom,
        margin: UiVec2 { x: 0.0, y: 20.0 },
        duration_ms: 0,
    };
    Command::ShowOverlay(Box::new(ShowOverlay {
        id: OverlayId(id),
        overlay: Some(overlay),
    }))
}

/// The overlays the state holds.
fn shown(hosted: &mut Hosted) -> u64 {
    hosted.fixture.state_mut().run_overlays();
    hosted.fixture.census().count(OSD_OVERLAYS)
}

/// The refusals the host was told since it last read.
fn refusals(hosted: &mut Hosted) -> Vec<(DeclarationKind, Option<u32>, DeclarationRefusal)> {
    let told = hosted.host.pending();
    told.into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::DeclarationsRefused(refused)) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.kind, r.declared_id, r.reason.expect("a reason")))
        .collect()
}

#[test]
fn a_message_goes_to_the_host_in_order_and_no_faster_than_its_rate() {
    let mut hosted = hosted(8);
    for body in ["42", "", "43"] {
        assert_eq!(message(&mut hosted, body), Ok(()));
    }
    assert_eq!(bodies(&mut hosted), ["42", "", "43"]);
    hosted.clock.advance(Duration::from_millis(400));
    for _ in 3..MOST {
        assert_eq!(message(&mut hosted, "44"), Ok(()));
    }
    assert_eq!(message(&mut hosted, "45"), Err(NotSent::TooMany));
    assert_eq!(bodies(&mut hosted).len(), MOST - 3);
    // The first three are a second old now, the others are not.
    hosted.clock.advance(Duration::from_millis(600));
    for _ in 0..3 {
        assert_eq!(message(&mut hosted, "46"), Ok(()));
    }
    assert_eq!(message(&mut hosted, "47"), Err(NotSent::TooMany));
    assert_eq!(bodies(&mut hosted), ["46"; 3]);
}

#[test]
fn a_message_is_refused_without_a_host_that_can_take_it() {
    let mut old = hosted(7);
    assert_eq!(message(&mut old, "42"), Err(NotSent::OldHost(7)));
    assert!(bodies(&mut old).is_empty());

    let mut hosted = hosted(8);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert!(matches!(
        message(&mut hosted, "42"),
        Err(NotSent::NoHost(_))
    ));
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert!(bodies(&mut hosted).is_empty());
    assert_eq!(message(&mut hosted, "42"), Ok(()));
    assert_eq!(bodies(&mut hosted), ["42"]);
}

/// Sent means that the host's connection took it.
#[test]
fn a_message_the_connection_does_not_take_is_refused() {
    let mut hosted = hosted(8);
    // The host goes, which no loop has seen yet.
    let (_, other) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, other));
    let refused = message(&mut hosted, "42");
    assert!(matches!(refused, Err(NotSent::NoHost(_))), "{refused:?}");

    // It does not count: the next host gets as many as if none had been sent.
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.connect(ours);
    for _ in 0..MOST {
        assert_eq!(message(&mut hosted, "43"), Ok(()));
    }
    assert_eq!(message(&mut hosted, "44"), Err(NotSent::TooMany));
}

/// A host that reads nothing has its messages taken for it to read, until they are too many.
#[test]
fn a_message_that_breaks_the_connection_is_refused() {
    let limits = RemoteLimits {
        unread: 16 * 1024,
        ..RemoteLimits::default()
    };
    let fixture = Fixture::new().expect("a fixture");
    let mut hosted = Hosted::opened(fixture, limits, 8, true);
    let body = "x".repeat(4096);
    let mut sent = 0;
    let refused = loop {
        match message(&mut hosted, &body) {
            Ok(()) => sent += 1,
            Err(refused) => break refused,
        }
    };
    assert!((3..20).contains(&sent), "{sent} waited");
    let NotSent::NoHost(why) = refused else {
        panic!("not for its connection: {refused:?}");
    };
    assert!(why.contains("broke"), "the first it did not take: {why}");
    assert!(hosted.host.is_closed());
}

#[test]
fn the_hosts_overlays_show_and_what_is_refused_is_told() {
    let mut hosted = hosted(8);
    hosted.send(vec![show(1, 120.0), show(2, 9999.0)]);
    assert_eq!(shown(&mut hosted), 1);
    let told = refusals(&mut hosted);
    let [(DeclarationKind::Overlay, Some(2), _)] = told[..] else {
        panic!("the second one: {told:?}");
    };
    hosted.send(vec![Command::ShowOverlay(Box::new(ShowOverlay {
        id: OverlayId(1),
        overlay: None,
    }))]);
    assert_eq!(refusals(&mut hosted), []);
}

/// Below the eighth stage the command is not one of the host's contract.
#[test]
fn a_lower_host_shows_no_overlay() {
    let mut hosted = hosted(7);
    hosted.send(vec![show(1, 120.0)]);
    assert_eq!(shown(&mut hosted), 0);
}

/// Handed over by hand, what the host shows meanwhile is not kept for the hand-back.
#[test]
fn an_overlay_of_a_host_handed_over_is_dropped() {
    let mut hosted = hosted(8);
    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.send(vec![show(1, 120.0)]);
    assert_eq!(shown(&mut hosted), 0);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(shown(&mut hosted), 0);
    hosted.send(vec![show(1, 120.0)]);
    assert_eq!(shown(&mut hosted), 1);
}
