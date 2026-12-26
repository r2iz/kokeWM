// SPDX-License-Identifier: GPL-3.0-or-later
//! The overlays a host of the eighth stage shows; that lower ones have none.

use koke_policy::contract::ui::{UiLength, UiNode, UiNodeId, UiStyle, UiVec2};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, Event, Overlay, OverlayAnchor, OverlayId,
    ShowOverlay, ToPolicy,
};

use super::Hosted;
use crate::app::census_keys::OSD_OVERLAYS;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;

fn hosted(version: u32) -> Hosted {
    let fixture = Fixture::new().expect("a fixture");
    Hosted::speaking(fixture, RemoteLimits::default(), version)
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
