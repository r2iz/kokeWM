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
