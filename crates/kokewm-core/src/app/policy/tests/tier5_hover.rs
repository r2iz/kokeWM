// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the window under the pointer told to a policy host (the fourth amendment of the fifth
//! stage, judgment-log 147): a session of version 5 is told it again after its welcome and
//! at the hand-back, and hears nothing of it while the policy is handed over; a session of
//! version 4 is told nothing of it (`tier::outgoing`).

use koke_policy::contract::{Command, Event, HoverCause, PolicyWindowId, ToPolicy};

use super::Hosted;
use crate::app::policy::bridge;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;

/// A host of `version` connected, and what it was told after the whole world.
fn opened(version: u32) -> (Hosted, Vec<ToPolicy>) {
    Hosted::opened_told(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    )
}

/// The window told and why, of each hover notice among `told`.
fn hovers(told: &[ToPolicy]) -> Vec<(Option<PolicyWindowId>, HoverCause)> {
    told.iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::PointerHover { window, cause, .. }) => Some((*window, *cause)),
            _ => None,
        })
        .collect()
}

/// The ids of the windows, in the order the world has them (`Hosted::corners`).
fn ids(hosted: &Hosted) -> Vec<PolicyWindowId> {
    hosted
        .corners()
        .iter()
        .map(|(id, _)| bridge::policy_window(*id))
        .collect()
}

#[test]
fn a_session_of_version_5_is_told_the_window_under_the_pointer_after_its_welcome() {
    let (mut hosted, told) = opened(5);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        hovers(&told),
        [(None, HoverCause::Scene)],
        "the pointer has not moved"
    );

    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 10.0, 10.0);
    hosted.fixture.pointer_at(20.0, 20.0);
    let [id] = ids(&hosted)[..] else {
        panic!("one window");
    };
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    let (world, told) = hosted.connect_told(ours);

    assert!(world.windows.iter().any(|w| w.id == id));
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(hovers(&told), [(Some(id), HoverCause::Scene)]);
}

/// Exactly one notice at the hand-back: no groups are declared here, so the hand-back
/// applies no batch of its own before it.
#[test]
fn while_handed_over_the_host_hears_no_hover_and_is_told_the_window_there_at_the_hand_back() {
    let (mut hosted, _) = opened(5);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 10.0, 10.0);
    hosted.map_placed(&mut client, 400.0, 10.0);
    let [left, right] = ids(&hosted)[..] else {
        panic!("two windows");
    };
    hosted.fixture.pointer_at(20.0, 20.0);
    assert_eq!(
        hovers(&hosted.host.pending()),
        [(Some(left), HoverCause::Motion)]
    );

    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.fixture.pointer_at(420.0, 20.0);
    assert_eq!(hovers(&hosted.host.pending()), [], "handed over");

    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(
        hovers(&hosted.host.pending()),
        [(Some(right), HoverCause::Scene)]
    );
}

/// Nothing after its welcome (`Hosted::connect_told` sees that nothing follows the whole
/// world below version 5), nor at a motion or a scene change.
#[test]
fn a_session_of_version_4_is_told_no_hover() {
    let (mut hosted, _) = opened(4);

    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 10.0, 10.0);
    hosted.map_placed(&mut client, 40.0, 30.0);
    let [back, _] = ids(&hosted)[..] else {
        panic!("two windows");
    };
    for (x, y) in [(20.0, 20.0), (60.0, 60.0), (300.0, 300.0), (50.0, 50.0)] {
        hosted.fixture.pointer_at(x, y);
    }
    hosted.send(vec![Command::Raise { id: back }]);
    assert_eq!(hovers(&hosted.host.pending()), []);
}

/// HOVER#5: with no output left, the pointer is on no window (the outside of the outputs is
/// none, policy.proto), even where a window stays: a host welcomed then is told none.
#[test]
fn with_no_output_the_hover_names_no_window() {
    let (mut hosted, _) = opened(5);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 10.0, 10.0);
    hosted.fixture.pointer_at(20.0, 20.0);
    let [id] = ids(&hosted)[..] else {
        panic!("one window");
    };
    assert_eq!(
        hovers(&hosted.host.pending()),
        [(Some(id), HoverCause::Motion)]
    );
    let output = hosted.fixture.output_id();
    assert!(hosted.fixture.state_mut().remove_output(output), "removed");
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;

    let ((_, told), log) = capture(|| hosted.connect_told(ours));

    assert_eq!(hovers(&told), [(None, HoverCause::Scene)]);
    assert!(
        log.lines("a motion of the pointer was observed inside a policy batch")
            .is_empty()
    );
}

fn warp(x: f64, y: f64) -> Command {
    Command::WarpCursor(koke_policy::contract::Point { x, y })
}

#[test]
fn a_policy_warp_enters_the_final_surface_and_reports_one_scene_edge() {
    use crate::testkit::client::SeatEvent;
    let (mut hosted, _) = opened(6);
    let mut client = hosted.fixture.connect().unwrap();
    client.create_relative_pointer().unwrap();
    let first = hosted.map_placed(&mut client, 10.0, 10.0);
    let second = hosted.map_placed(&mut client, 400.0, 10.0);
    hosted.fixture.pointer_at(300.0, 200.0);
    hosted.fixture.roundtrip(&mut client).unwrap();
    let before = client.seat_events().len();
    let focused = hosted.fixture.state().windows.focus();
    hosted.host.pending();
    hosted.send(vec![warp(20.0, 20.0), warp(420.5, 20.25)]);
    hosted.fixture.roundtrip(&mut client).unwrap();
    assert_eq!(hosted.fixture.state().windows.focus(), focused);
    assert!(client.relative_motions().is_empty());
    let events = &client.seat_events()[before..];
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SeatEvent::PointerEnter {surface: Some(id), ..} if *id == first))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SeatEvent::PointerEnter {surface: Some(id), ..} if *id == second))
    );
    let told = hosted.host.pending();
    assert_eq!(hovers(&told), [(Some(ids(&hosted)[1]), HoverCause::Scene)]);
    assert!(told.iter().any(|e| matches!(e, ToPolicy::Event(Event::PointerHover {pointer, ..}) if (pointer.x,pointer.y) == (420.5,20.25))));
    hosted.send(vec![warp(420.5, 20.25)]);
    assert!(hovers(&hosted.host.pending()).is_empty());
}

#[test]
fn a_policy_warp_stays_on_current_logical_outputs_and_respects_button_grabs() {
    use crate::testkit::input_codes::BTN_LEFT;
    let mut hosted = Hosted::speaking(Fixture::two_outputs().unwrap(), RemoteLimits::default(), 6);
    let location = |h: &Hosted| {
        let p = h.fixture.state().pointer_location();
        (p.x(), p.y())
    };
    hosted.fixture.pointer_at(20.0, 20.0);
    hosted.fixture.button(BTN_LEFT, true);
    hosted.send(vec![warp(1920.0, 400.0)]);
    hosted.fixture.button(BTN_LEFT, false);
    assert_eq!(location(&hosted), (20.0, 20.0));
    hosted.send(vec![warp(1920.0, 400.0), warp(f64::NAN, 0.0)]);
    assert_eq!(location(&hosted), (1920.0, 400.0));
    let outputs = hosted.fixture.output_ids();
    assert!(
        hosted
            .fixture
            .state_mut()
            .scene_cursor(outputs[0])
            .is_none()
    );
    assert!(
        hosted
            .fixture
            .state_mut()
            .scene_cursor(outputs[1])
            .is_some()
    );
    hosted.fixture.remove_output(outputs[1]);
    hosted.send(vec![warp(1920.0, -1.0)]);
    assert_eq!(location(&hosted), (1280.0 - 1.0 / 256.0, 0.0));
    assert!(hosted.fixture.state_mut().remove_output(outputs[0]));
    let before = location(&hosted);
    hosted.send(vec![warp(50.0, 30.0)]);
    assert_eq!(location(&hosted), before);
}

#[test]
fn a_stage_five_session_cannot_warp() {
    let (mut hosted, _) = opened(5);
    hosted.fixture.pointer_at(10.0, 10.0);
    hosted.send(vec![warp(20.0, 20.0)]);
    assert_eq!(hosted.fixture.state().pointer_location().x(), 10.0);
}

#[test]
fn a_policy_warp_does_not_restore_a_pointer_that_left_the_nested_session() {
    let (mut hosted, _) = opened(6);
    hosted.fixture.pointer_at(20.0, 20.0);
    hosted.fixture.inject(crate::input::InputEvent::PointerLeft);
    hosted.send(vec![warp(320.0, 120.0)]);
    let output = hosted.fixture.output_id();
    assert_eq!(hosted.fixture.state().pointer_location().x(), 20.0);
    assert!(hosted.fixture.state_mut().scene_cursor(output).is_none());
}
