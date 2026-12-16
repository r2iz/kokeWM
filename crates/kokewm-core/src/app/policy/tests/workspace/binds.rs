// SPDX-License-Identifier: GPL-3.0-or-later
//! The `wl_output`s a taskbar's client binds after its groups exist (ADR-030 decision 12,
//! J-3994; judgment-log 146.2 and 146.4): the next publish enters each one in its output's
//! group of every manager of that client, after the changes it tells and in the order of the
//! groups, then `done`. No iteration lists a client's `wl_output`s but a group's making (the
//! scans are counted where they are listed), an idle publish visits no manager, a bind of a
//! client without one waits for the next publish alone, and binds in one dispatch with a
//! release, a stop, a removal, a manager's bind, a second bind or a bind of another output
//! are told as the scan of every iteration told them.

use super::{Capabilities, GroupRemoved, State, WorkspaceLeave};
use super::{Desk, Done, Finished, OutputEnter};
use crate::output::configure::HeadId;
use crate::testkit::client::{ClientWorkspaces, WorkspaceEvent};
use crate::testkit::fixture::Fixture;

impl Desk {
    /// The compositor dispatches what the taskbar sent; no publish runs yet.
    fn dispatch(&mut self) {
        self.hosted
            .fixture
            .dispatch_requests(&self.bar)
            .expect("dispatched");
    }

    /// How many times the compositor listed a client's `wl_output`s of an output.
    fn scans(&self) -> u64 {
        self.hosted.fixture.state().workspace_binding_scans()
    }

    /// How many times a publish visited a manager.
    fn visits(&self) -> u64 {
        self.hosted.fixture.state().workspace_manager_visits()
    }

    /// The events `manager` got since `mark`.
    fn since_of(&self, manager: ClientWorkspaces, mark: usize) -> Vec<WorkspaceEvent> {
        self.bar.workspace_events(manager)[mark..].to_vec()
    }

    /// The `output_enter`s `manager`'s groups got since `mark` (of the list's length).
    fn enters_since(&self, manager: ClientWorkspaces, mark: usize) -> Vec<(usize, Option<usize>)> {
        self.bar.workspace_output_enters(manager)[mark..].to_vec()
    }
}

fn enter_fixture_2() -> [WorkspaceEvent; 2] {
    [OutputEnter(1, "fixture-2".into()), Done]
}

/// A manager's bind lists its client's `wl_output`s once for each group it makes (the
/// positive control: two outputs, two listings), and the iterations after it, with nothing
/// changed and nothing bound, list none.
#[test]
fn an_idle_iteration_scans_no_binding() {
    let mut desk = Desk::new();
    let before = desk.scans();
    desk.bar.bind_workspaces().expect("a second manager");
    desk.roundtrip();
    let at_bind = desk.scans() - before;
    let before = desk.scans();
    for _ in 0..3 {
        desk.roundtrip();
    }
    let idle = desk.scans() - before;
    assert_eq!(
        (at_bind, idle),
        (2, 0),
        "(the listings of the bind, of the idle iterations)"
    );
}

/// Judgment-log 146.4 (CC-04b): a publish with a bind visits the managers (the positive
/// control: the client's two), and the idle iterations after it, with nothing changed and
/// nothing bound, visit none.
#[test]
fn an_idle_publish_visits_no_manager() {
    let mut desk = Desk::new();
    desk.bar.bind_workspaces().expect("a second manager");
    desk.roundtrip();
    let before = desk.visits();
    desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.roundtrip();
    let at_bind = desk.visits() - before;
    let before = desk.visits();
    for _ in 0..3 {
        desk.roundtrip();
    }
    let idle = desk.visits() - before;
    assert_eq!(
        (at_bind, idle),
        (2, 0),
        "(the visits of the bind's publish, of the idle iterations)"
    );
}

/// Judgment-log 146.4 (CC-04b): the bind of a client that has no manager waits for the next
/// publish alone, which drops it: one waits after its dispatch, none after the publish.
#[test]
fn a_bind_of_a_client_without_a_manager_is_dropped_at_the_publish() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().workspace_binds_waiting(),
        0,
        "its first binds"
    );
    client.bind_output_again(0).expect("a second wl_output");
    fixture.dispatch_requests(&client).expect("dispatched");
    assert_eq!(fixture.state().workspace_binds_waiting(), 1, "the bind");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().workspace_binds_waiting(), 0, "the publish");
}

/// Judgment-log 146.4 (CC-03): `wl_output`s of two outputs bound in one dispatch, the second
/// output's first: each manager enters them in the order of its groups (as the scan of every
/// iteration did), each output's in the order they were bound, then `done` once.
#[test]
fn binds_of_two_outputs_in_one_dispatch_are_entered_in_the_groups_order() {
    let mut desk = Desk::new();
    let second = desk.bar.bind_workspaces().expect("a second manager");
    desk.roundtrip();
    let managers = [desk.m, second];
    let marks = managers.map(|m| desk.bar.workspace_events(m).len());
    let enters = managers.map(|m| desk.bar.workspace_output_enters(m).len());
    let later = desk.bar.bind_output_again(1).expect("fixture-2's");
    let first = desk.bar.bind_output_again(0).expect("fixture-1's");
    let last = desk.bar.bind_output_again(1).expect("fixture-2's again");
    desk.dispatch();
    desk.roundtrip();
    desk.roundtrip();
    for (i, m) in managers.into_iter().enumerate() {
        assert_eq!(
            desk.since_of(m, marks[i]),
            [
                OutputEnter(0, "fixture-1".into()),
                OutputEnter(1, "fixture-2".into()),
                OutputEnter(1, "fixture-2".into()),
                Done
            ],
            "manager {i}"
        );
        assert_eq!(
            desk.enters_since(m, enters[i]),
            [(0, Some(first)), (1, Some(later)), (1, Some(last))],
            "manager {i}"
        );
    }
}

/// A `wl_output` bound later is entered once in its output's group of each manager of its
/// client (the new resource itself), each told `done` once; another client's manager is told
/// nothing; the iterations after tell nothing more, and none lists a binding.
#[test]
fn a_wl_output_bound_later_enters_each_manager_of_its_client_once() {
    let mut desk = Desk::new();
    let second = desk.bar.bind_workspaces().expect("a second manager");
    let mut other = desk.hosted.fixture.connect().expect("another taskbar");
    let theirs = other.bind_workspaces().expect("its manager");
    desk.hosted
        .fixture
        .roundtrip(&mut other)
        .expect("a roundtrip");
    desk.roundtrip();
    let managers = [desk.m, second];
    let marks = managers.map(|m| desk.bar.workspace_events(m).len());
    let enters = managers.map(|m| desk.bar.workspace_output_enters(m).len());
    let their_mark = other.workspace_events(theirs).len();
    let scans = desk.scans();

    let again = desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.roundtrip();
    for (i, m) in managers.into_iter().enumerate() {
        assert_eq!(desk.since_of(m, marks[i]), enter_fixture_2(), "manager {i}");
        assert_eq!(
            desk.enters_since(m, enters[i]),
            [(1, Some(again))],
            "manager {i}: the new wl_output"
        );
    }

    for _ in 0..3 {
        desk.roundtrip();
    }
    desk.hosted
        .fixture
        .settle(&mut [&mut desk.bar, &mut other])
        .expect("settled");
    for (i, m) in managers.into_iter().enumerate() {
        assert_eq!(
            desk.since_of(m, marks[i]),
            enter_fixture_2(),
            "manager {i}: nothing more"
        );
    }
    let told: Vec<_> = other.workspace_events(theirs)[their_mark..].to_vec();
    assert_eq!(
        told,
        Vec::<WorkspaceEvent>::new(),
        "another client's manager"
    );
    assert_eq!(desk.scans(), scans, "no binding listed");
}

/// A `wl_output` bound and released in one dispatch is told nothing: no enter, no `done`.
#[test]
fn a_wl_output_released_in_its_binds_dispatch_is_told_nothing() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    let again = desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.bar.release_output(again).expect("released");
    desk.dispatch();
    desk.roundtrip();
    assert_eq!(desk.since(mark), Vec::<WorkspaceEvent>::new());
}

/// A manager stopped in the dispatch of a bind is told `finished` alone.
#[test]
fn a_manager_stopped_in_a_binds_dispatch_is_told_finished_alone() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.bar.stop_workspaces(desk.m);
    desk.dispatch();
    desk.roundtrip();
    assert_eq!(desk.since(mark), [Finished]);
}

/// A bind whose output goes before the publish: the group's removal alone (its workspaces
/// leave first), no enter.
#[test]
fn a_bind_whose_output_goes_before_the_publish_is_told_the_removal_alone() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.dispatch();
    desk.hosted.fixture.remove_output(desk.outputs[1]);
    desk.roundtrip();
    assert_eq!(
        desk.since(mark),
        [
            WorkspaceLeave {
                group: 1,
                workspace: 2
            },
            WorkspaceLeave {
                group: 1,
                workspace: 3
            },
            GroupRemoved(1),
            Capabilities(2, 0),
            Capabilities(3, 0),
            State(2, 0),
            Done,
        ]
    );
}

/// A `wl_output` bound, then a manager, in one dispatch: the manager's bind enters both of
/// the output's `wl_output`s, and the publish tells it nothing more; the first manager is
/// told the new one at the publish.
#[test]
fn a_manager_bound_after_a_wl_output_in_one_dispatch_enters_it_at_its_bind() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    let enters = desk.bar.workspace_output_enters(desk.m).len();
    let again = desk.bar.bind_output_again(1).expect("a second wl_output");
    let second = desk.bar.bind_workspaces().expect("a second manager");
    desk.dispatch();
    desk.roundtrip();
    assert_eq!(
        desk.bar.workspace_output_enters(second),
        [(0, Some(0)), (1, Some(1)), (1, Some(again))]
    );
    assert_eq!(desk.bar.workspace_dones(second), 1, "the bind's done alone");
    assert_eq!(desk.bar.workspace_events(second).last(), Some(&Done));
    assert_eq!(desk.since(mark), enter_fixture_2());
    assert_eq!(desk.enters_since(desk.m, enters), [(1, Some(again))]);
}

/// A manager bound, then a `wl_output`, in one dispatch: the bind tells the manager
/// everything there is and `done`; the publish enters the new `wl_output` in each of the
/// client's managers, then `done`.
#[test]
fn a_wl_output_bound_after_a_manager_in_one_dispatch_is_entered_at_the_publish() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    let second = desk.bar.bind_workspaces().expect("a second manager");
    let again = desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.dispatch();
    desk.roundtrip();
    let events = desk.bar.workspace_events(second);
    let bound = events
        .iter()
        .position(|e| *e == Done)
        .expect("the bind's done");
    assert_eq!(events[bound + 1..], enter_fixture_2());
    assert_eq!(
        desk.bar.workspace_output_enters(second),
        [(0, Some(0)), (1, Some(1)), (1, Some(again))]
    );
    assert_eq!(desk.since(mark), enter_fixture_2());
}

/// Two binds of one output in one dispatch: each of the client's managers enters both, once
/// each, and is told one `done`.
#[test]
fn two_binds_of_one_output_are_each_entered_once_in_one_done() {
    let mut desk = Desk::new();
    let second = desk.bar.bind_workspaces().expect("a second manager");
    desk.roundtrip();
    let managers = [desk.m, second];
    let marks = managers.map(|m| desk.bar.workspace_events(m).len());
    let enters = managers.map(|m| desk.bar.workspace_output_enters(m).len());
    let first = desk.bar.bind_output_again(1).expect("a second wl_output");
    let next = desk.bar.bind_output_again(1).expect("a third wl_output");
    desk.dispatch();
    desk.roundtrip();
    desk.roundtrip();
    for (i, m) in managers.into_iter().enumerate() {
        assert_eq!(
            desk.since_of(m, marks[i]),
            [
                OutputEnter(1, "fixture-2".into()),
                OutputEnter(1, "fixture-2".into()),
                Done
            ],
            "manager {i}"
        );
        assert_eq!(
            desk.enters_since(m, enters[i]),
            [(1, Some(first)), (1, Some(next))],
            "manager {i}"
        );
    }
}

/// The replug: the group of the output's new id enters only the `wl_output` the client binds
/// of the new global, never the one of the global that went.
#[test]
fn a_replugged_outputs_group_enters_only_its_own_wl_output() {
    let mut desk = Desk::new();
    let gone = desk.outputs[1];
    let frame = desk
        .hosted
        .fixture
        .state()
        .output_frame(gone)
        .expect("a frame");
    desk.hosted.fixture.remove_output(gone);
    desk.roundtrip();
    let enters = desk.bar.workspace_output_enters(desk.m).len();
    let back = desk
        .hosted
        .fixture
        .plug_output("fixture-2", frame, HeadId(1));
    assert_ne!(back, gone, "ids are never reused");
    desk.roundtrip();
    desk.roundtrip();
    // The client's wl_outputs: fixture-1's (0), the one of the global that went (1), the
    // new global's (2). Its groups: fixture-1's, the one that went, the new one.
    assert_eq!(desk.enters_since(desk.m, enters), [(2, Some(2))]);
    assert_eq!(desk.bar.workspace_group_of(desk.m, "fixture-2"), Some(2));
}
