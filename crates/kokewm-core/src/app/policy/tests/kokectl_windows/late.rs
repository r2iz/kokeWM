// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows sent to another output whose clients take the size they have there late: the place
//! applied without it (100 ms), and the old size reaches back onto the output the window left.
//! It stays in its workspace, in sight and with the focus, until its client takes the size.

use super::pending::{shown_in, time_is_up};
use super::*;
use crate::testkit::fixture::OutputSpec;

/// Outputs of `sizes` side by side, from the left: fixture-1, fixture-2 and so on.
fn outputs(sizes: &[(i32, i32)]) -> Fixture {
    let specs: Vec<_> = (sizes.iter())
        .map(|&mode| OutputSpec { mode, scale: 120 })
        .collect();
    Fixture::with_outputs(&specs).expect("a fixture")
}

/// 600x800 and 1280x800 logical: what fills the second one is mostly there still at the top
/// left of the first.
fn narrow_and_wide() -> Fixture {
    outputs(&[(600, 800), (1280, 800)])
}

/// A window at `rect` in the workspace of fixture-2 of [`narrow_and_wide`], maximized, which
/// was sent (`request`) and whose client has not taken its new size in time.
fn late(rect: Place, request: impl Fn(&WindowSelector) -> Ask) -> Desk {
    let mut desk = Desk::on(narrow_and_wide(), &[(rect, 21)]);
    desk.set_state(0, WindowState::Maximized);
    assert_eq!(desk.ask(request(&desk.name(0))), DONE);
    time_is_up(&mut desk);
    assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0), "at its old size");
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
    desk
}

const OWN: Place = (700.0, 50.0, 400.0, 300.0);

/// Nothing is left waiting for window `at`.
fn settled(desk: &Desk, at: usize) -> bool {
    let state = desk.hosted.fixture.state();
    let id = desk.windows[at].id;
    state.txns.held().next().is_none()
        && !state.txns.waits_for(id)
        && state.windows().arriving(id).is_none()
}

fn show(desk: &mut Desk, output: usize, group: u32) {
    let output = desk.hosted.fixture.output_ids()[output];
    desk.hosted.send(vec![Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: PolicyGroupId(group),
        transition: None,
    }]);
}

#[test]
fn a_sent_window_joins_the_workspace_when_its_client_takes_the_size() {
    for state in [WindowState::Maximized, WindowState::Fullscreen] {
        let mut desk = Desk::on(narrow_and_wide(), &[(OWN, 21)]);
        desk.set_state(0, state);
        assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-1"))), DONE);
        time_is_up(&mut desk);
        assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0), "{state:?}");
        assert_eq!(shown_in(&desk, 0), (Some(21), true), "{state:?}");
        assert_eq!(desk.focus(), Some(0), "{state:?}");

        desk.takes(0);
        assert_eq!(desk.rect(0), (0.0, 0.0, 600.0, 800.0), "{state:?}");
        assert_eq!(shown_in(&desk, 0), (Some(11), true), "{state:?}");
        assert_eq!(desk.focus(), Some(0), "{state:?}");
        assert!(settled(&desk, 0));
        desk.set_state(0, WindowState::Normal);
        assert_eq!(desk.rect(0), (100.0, 50.0, 400.0, 300.0), "{state:?}");
    }
}

#[test]
fn a_late_window_goes_into_a_workspace_its_output_does_not_show() {
    let mut desk = Desk::on(
        narrow_and_wide(),
        &[
            ((650.0, 50.0, 300.0, 200.0), 21),
            ((10.0, 50.0, 300.0, 200.0), 11),
            (OWN, 21),
        ],
    );
    desk.set_state(2, WindowState::Maximized);
    assert_eq!(desk.ask(send(&desk.name(2), Some(12), None)), DONE);
    time_is_up(&mut desk);
    assert_eq!(shown_in(&desk, 2), (Some(21), true));
    assert_eq!(desk.focus(), Some(2));
    let _ = desk.told();

    let toplevel = desk.windows[2].toplevel;
    desk.roundtrip();
    let size = (desk.client.last_configure(toplevel)).expect("asked").size;
    assert_eq!(size, (600, 800));
    desk.draw(toplevel, size);
    assert_eq!(shown_in(&desk, 2), (Some(12), false));
    assert_eq!(
        desk.focus(),
        Some(0),
        "on the output it left, not the window with the focus before it"
    );
    assert!(settled(&desk, 2));
    // The policy learns the workspace before the size: a window on fixture-1 in the workspace of
    // fixture-2 is one the default policy takes into the workspace fixture-1 shows.
    let id = policy_window(desk.windows[2].id);
    let told: Vec<_> = (desk.hosted.host.pending().into_iter())
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::WindowChanged { info, .. }) if info.id == id => {
                Some(("changed", info.group))
            }
            ToPolicy::Event(Event::GeometryTaken { id: taken, .. }) if taken == id => {
                Some(("size", None))
            }
            _ => None,
        })
        .collect();
    let changed = ("changed", Some(PolicyGroupId(12)));
    assert_eq!(told.first(), Some(&changed), "{told:?}");
    assert!(told.contains(&("size", None)), "{told:?}");
    assert!(told.iter().all(|t| t.0 == "size" || *t == changed));
}

#[test]
fn a_window_sent_out_of_sight_leaves_the_focus_on_the_output_it_left() {
    let mut desk = Desk::new(&[
        ((1380.0, 50.0, 300.0, 200.0), 21),
        ((10.0, 50.0, 300.0, 200.0), 11),
        ((1700.0, 50.0, 400.0, 300.0), 21),
    ]);
    assert_eq!(desk.ask(send(&desk.name(2), Some(12), None)), DONE);
    assert_eq!(desk.rect(2), (420.0, 50.0, 400.0, 300.0));
    assert_eq!(shown_in(&desk, 2), (Some(12), false));
    assert_eq!(desk.focus(), Some(0));

    // One without the focus takes it nowhere.
    let mut desk = Desk::new(&[
        ((1700.0, 50.0, 400.0, 300.0), 21),
        ((1380.0, 50.0, 300.0, 200.0), 21),
        ((10.0, 50.0, 300.0, 200.0), 11),
    ]);
    assert_eq!(desk.ask(send(&desk.name(0), Some(12), None)), DONE);
    assert_eq!(desk.focus(), Some(2));
}

#[test]
fn a_late_window_that_leaves_a_snap_stays_in_sight() {
    let mut desk = Desk::on(narrow_and_wide(), &[((700.0, 50.0, 200.0, 300.0), 21)]);
    desk.drop_at(0, (800.0, 100.0), (SnapEdge::Right, 1879.5));
    desk.takes(0);
    assert_eq!(desk.rect(0), (1240.0, 0.0, 640.0, 800.0));

    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-1"))), DONE);
    time_is_up(&mut desk);
    assert_eq!(desk.rect(0), (400.0, 0.0, 640.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
    assert_eq!(desk.focus(), Some(0));
    desk.takes(0);
    assert_eq!(desk.rect(0), (400.0, 0.0, 200.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_client_that_takes_another_size_than_it_was_asked_for_keeps_its_window_in_sight() {
    for in_time in [true, false] {
        let mut desk = Desk::on(narrow_and_wide(), &[(OWN, 21)]);
        desk.set_state(0, WindowState::Maximized);
        assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-1"))), DONE);
        if !in_time {
            time_is_up(&mut desk);
        }
        desk.roundtrip();
        desk.draw(desk.windows[0].toplevel, (1300, 800));
        assert_eq!(desk.rect(0), (0.0, 0.0, 1300.0, 800.0));
        assert_eq!(shown_in(&desk, 0), (Some(21), true), "most of it is there");
        assert_eq!(desk.focus(), Some(0));
        assert!(settled(&desk, 0));
    }
}

#[test]
fn a_late_window_stays_in_sight_on_an_output_between_the_two() {
    let mut desk = Desk::on(outputs(&[(300, 800), (700, 800), (1280, 800)]), &[]);
    show(&mut desk, 2, 30);
    desk.map((1100.0, 50.0, 400.0, 300.0), 30, None);
    desk.set_state(0, WindowState::Maximized);
    assert_eq!(desk.rect(0), (1000.0, 0.0, 1280.0, 800.0));

    assert_eq!(desk.ask(send(&desk.name(0), Some(11), None)), DONE);
    time_is_up(&mut desk);
    assert_eq!(
        desk.rect(0),
        (0.0, 0.0, 1280.0, 800.0),
        "mostly on fixture-2"
    );
    assert_eq!(shown_in(&desk, 0), (Some(30), true));
    assert_eq!(desk.focus(), Some(0));
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 300.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_newer_request_replaces_a_late_send() {
    let there = |id: &WindowSelector| send(id, None, Some("fixture-1"));
    // Back where it was.
    let mut desk = late(OWN, there);
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (600.0, 0.0, 1280.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
    assert_eq!(desk.focus(), Some(0));
    assert!(settled(&desk, 0));

    // Into another workspace there.
    let mut desk = late(OWN, there);
    assert_eq!(desk.ask(send(&desk.name(0), Some(12), None)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 600.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(12), false));
    assert!(settled(&desk, 0));

    // It fills the output it goes to in another way.
    let mut desk = late(OWN, there);
    desk.ask_state(0, WindowState::Fullscreen);
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 600.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert!(settled(&desk, 0));

    // Or fills it instead of going there at its own size, which it goes back to.
    let mut desk = Desk::on(narrow_and_wide(), &[((700.0, 50.0, 200.0, 300.0), 21)]);
    desk.drop_at(0, (800.0, 100.0), (SnapEdge::Right, 1879.5));
    desk.takes(0);
    assert_eq!(desk.ask(there(&desk.name(0))), DONE);
    time_is_up(&mut desk);
    desk.set_state(0, WindowState::Fullscreen);
    assert_eq!(desk.rect(0), (0.0, 0.0, 600.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    desk.set_state(0, WindowState::Normal);
    assert_eq!(desk.rect(0), (400.0, 0.0, 200.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));

    // A move of one that goes there at its own size.
    for (on, x, group) in [("fixture-1", 30.0, 12), ("fixture-2", 630.0, 21)] {
        let mut desk = Desk::on(narrow_and_wide(), &[((700.0, 50.0, 200.0, 300.0), 21)]);
        desk.drop_at(0, (800.0, 100.0), (SnapEdge::Right, 1879.5));
        desk.takes(0);
        assert_eq!(desk.ask(send(&desk.name(0), Some(12), None)), DONE);
        time_is_up(&mut desk);
        assert_eq!(desk.ask(to(&desk.name(0), 30.0, 40.0, Some(on))), DONE);
        desk.takes(0);
        assert_eq!(desk.rect(0), (x, 40.0, 200.0, 300.0), "{on}");
        assert_eq!(shown_in(&desk, 0), (Some(group), group == 21), "{on}");
        assert!(settled(&desk, 0), "{on}");
    }
}

#[test]
fn a_late_window_goes_with_the_workspace_it_is_still_in() {
    let mut desk = late(OWN, |id| send(id, None, Some("fixture-1")));
    show(&mut desk, 1, 30);
    assert_eq!(shown_in(&desk, 0), (Some(21), false));
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 600.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true), "it arrives");
    assert!(settled(&desk, 0));
}

#[test]
fn what_the_policy_or_the_user_does_with_a_late_window_ends_the_send() {
    // The policy puts it in a workspace.
    let mut desk = late(OWN, |id| send(id, None, Some("fixture-1")));
    let id = policy_window(desk.windows[0].id);
    let group = Some(PolicyGroupId(30));
    desk.hosted.send(vec![Command::SetGroup { id, group }]);
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 600.0, 800.0));
    assert_eq!(desk.group(0), Some(30));
    assert!(settled(&desk, 0));

    // The user takes it.
    let mut desk = late(OWN, |id| send(id, None, Some("fixture-1")));
    let fixture = &mut desk.hosted.fixture;
    fixture.pointer_at(900.0, 100.0);
    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(1200.0, 300.0);
    assert_eq!(
        fixture.state().interactive.window(),
        Some(desk.windows[0].id)
    );
    fixture.button(BTN_LEFT, false);
    fixture.key(KEY_LEFTMETA, false);
    desk.takes(0);
    assert_eq!(desk.group(0), Some(21));
    assert!(desk.shown(0));
    assert!(settled(&desk, 0));

    // It goes, for now or for good.
    for destroyed in [false, true] {
        let mut desk = late(OWN, |id| send(id, None, Some("fixture-1")));
        let toplevel = desk.windows[0].toplevel;
        if destroyed {
            desk.client.destroy_toplevel(toplevel).expect("destroyed");
        } else {
            desk.client.unmap(toplevel).expect("unmapped");
        }
        desk.roundtrip();
        assert!(settled(&desk, 0), "destroyed: {destroyed}");
    }
}

/// A client that never answers: however often its window is sent, one send waits.
#[test]
fn the_sends_of_a_client_that_hangs_do_not_pile_up() {
    let mut desk = late(OWN, |id| send(id, None, Some("fixture-1")));
    for group in [12, 11, 12, 11] {
        assert_eq!(desk.ask(send(&desk.name(0), Some(group), None)), DONE);
        time_is_up(&mut desk);
        assert_eq!(shown_in(&desk, 0), (Some(21), true));
        assert_eq!(desk.focus(), Some(0));
    }
    let state = desk.hosted.fixture.state();
    assert_eq!(state.txns.held().count(), 1);
    assert_eq!(state.txn_deadline(), None, "nothing wakes the loop for it");
    desk.takes(0);
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert!(settled(&desk, 0));
}
