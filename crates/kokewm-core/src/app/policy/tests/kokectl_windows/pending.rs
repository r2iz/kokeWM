// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests on windows whose clients have not taken the size they were asked for: where the
//! window is hidden meanwhile, which workspace it ends in, and one request right after another.

use super::*;
use crate::testkit::fixture::OutputSpec;

/// 1280x800 and 1000x700 logical, side by side: a window that fills one takes another size on
/// the other.
pub(super) fn uneven() -> Fixture {
    let mode = |mode| OutputSpec { mode, scale: 120 };
    Fixture::with_outputs(&[mode((1280, 800)), mode((1000, 700))]).expect("a fixture")
}

/// The batches waited long enough: they apply without their windows' sizes.
pub(super) fn time_is_up(desk: &mut Desk) {
    let state = desk.hosted.fixture.state_mut();
    let deadline = state.txn_deadline().expect("a batch waits");
    state.apply_due_batches(deadline);
}

pub(super) fn shown_in(desk: &Desk, at: usize) -> (Option<u32>, bool) {
    (desk.group(at), desk.shown(at))
}

#[test]
fn a_resize_joins_the_other_outputs_workspace_only_where_the_client_goes_there() {
    let narrow = ((1000.0, 50.0, 200.0, 300.0), 11);
    // Its client takes less than it was asked for.
    let mut desk = Desk::new(&[narrow]);
    assert_eq!(desk.ask(sized(&desk.name(0), 900.0, 300.0)), DONE);
    desk.roundtrip();
    desk.draw(desk.windows[0].toplevel, (210, 300));
    assert_eq!(desk.rect(0), (1000.0, 50.0, 210.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert_eq!(desk.focus(), Some(0));

    // Or nothing in time.
    let mut desk = Desk::new(&[narrow]);
    assert_eq!(desk.ask(sized(&desk.name(0), 900.0, 300.0)), DONE);
    time_is_up(&mut desk);
    assert_eq!(desk.rect(0), (1000.0, 50.0, 200.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert_eq!(desk.focus(), Some(0));
    // Its size comes after all: hidden, as by a resize of the user's, until it is activated.
    desk.takes(0);
    assert_eq!(shown_in(&desk, 0), (Some(11), false));
    let activate = Ask::ToplevelActivate { id: desk.name(0) };
    assert_eq!(desk.ask(activate), DONE);
    let request = desk.hosted.request();
    desk.hosted.answer(&request, Reply::Allow(true));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));

    // Or is taken back before it answered.
    let mut desk = Desk::new(&[narrow]);
    assert_eq!(desk.ask(sized(&desk.name(0), 900.0, 300.0)), DONE);
    assert_eq!(desk.ask(to(&desk.name(0), 0.0, 0.0, None)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 900.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
}

#[test]
fn a_switch_of_workspaces_meanwhile_does_not_lose_a_moved_window() {
    let mut desk = Desk::new(&[((300.0, 50.0, 400.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 500.0, 320.0)), DONE);
    let there = to(&desk.name(0), 0.0, 0.0, Some("fixture-2"));
    assert_eq!(desk.ask(there), DONE);
    let output = desk.hosted.fixture.output_ids()[0];
    desk.hosted.send(vec![Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: PolicyGroupId(12),
        transition: None,
    }]);
    desk.takes(0);
    assert_eq!(desk.rect(0), (1280.0, 0.0, 500.0, 320.0));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
}

#[test]
fn a_dialog_on_its_way_elsewhere_is_not_sent_with_its_parent() {
    let mut desk = Desk::new(&[((300.0, 50.0, 400.0, 300.0), 11)]);
    desk.map((320.0, 80.0, 100.0, 80.0), 11, Some(0));
    assert_eq!(desk.ask(sized(&desk.name(1), 200.0, 150.0)), DONE);
    let there = to(&desk.name(1), 0.0, 0.0, Some("fixture-2"));
    assert_eq!(desk.ask(there), DONE);
    assert_eq!(desk.ask(send(&desk.name(0), Some(12), None)), DONE);
    desk.takes(1);
    assert_eq!(shown_in(&desk, 0), (Some(12), false));
    assert_eq!(shown_in(&desk, 1), (Some(21), true));
}

#[test]
fn a_family_of_which_one_waits_stays_in_sight_and_keeps_the_focus() {
    let mut desk = Desk::on(uneven(), &[((600.0, 50.0, 400.0, 300.0), 11)]);
    desk.map((620.0, 80.0, 100.0, 80.0), 11, Some(0));
    desk.set_state(0, WindowState::Maximized);
    assert_eq!(desk.focus(), Some(1), "the dialog");

    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    assert!(desk.shown(0) && desk.shown(1), "neither is hidden");
    assert_eq!(desk.focus(), Some(1));
    desk.takes(0);
    assert_eq!(desk.rect(0), (1280.0, 0.0, 1000.0, 700.0));
    assert_eq!(desk.rect(1), (1900.0, 80.0, 100.0, 80.0));
    assert_eq!(
        [shown_in(&desk, 0), shown_in(&desk, 1)],
        [(Some(21), true); 2]
    );
    assert_eq!(desk.focus(), Some(1));
    let mut told = desk.told_interactive();
    told.sort_unstable();
    assert_eq!(told, [0, 1], "each once");
}

#[test]
fn a_size_that_never_comes_leaves_a_sent_window_where_it_was_sent() {
    let mut desk = Desk::on(uneven(), &[((600.0, 50.0, 400.0, 300.0), 11)]);
    desk.set_state(0, WindowState::Maximized);
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    time_is_up(&mut desk);
    assert_eq!((desk.rect(0).0, desk.rect(0).1), (1280.0, 0.0));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_send_right_after_another_goes_on_from_there() {
    // There twice, then back: its own place does not wander.
    let mut desk = Desk::on(uneven(), &[((300.0, 50.0, 400.0, 300.0), 11)]);
    desk.set_state(0, WindowState::Maximized);
    for output in ["fixture-2", "fixture-2"] {
        assert_eq!(desk.ask(send(&desk.name(0), None, Some(output))), DONE);
    }
    desk.takes(0);
    assert_eq!(desk.rect(0), (1280.0, 0.0, 1000.0, 700.0));
    assert_eq!(desk.told_interactive(), [0], "once");
    desk.set_state(0, WindowState::Normal);
    assert_eq!(desk.rect(0), (1580.0, 50.0, 400.0, 300.0));

    desk.set_state(0, WindowState::Maximized);
    for output in ["fixture-1", "fixture-2", "fixture-1"] {
        assert_eq!(desk.ask(send(&desk.name(0), None, Some(output))), DONE);
        assert!(desk.shown(0));
    }
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    desk.set_state(0, WindowState::Normal);
    assert_eq!(desk.rect(0), (300.0, 50.0, 400.0, 300.0));
}

#[test]
fn a_resize_then_a_send_then_a_move_all_count() {
    let mut desk = Desk::new(&[((300.0, 50.0, 400.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 500.0, 320.0)), DONE);
    assert_eq!(
        desk.ask(send(&desk.name(0), Some(30), Some("fixture-2"))),
        DONE
    );
    assert_eq!(shown_in(&desk, 0), (Some(11), true), "on its way");
    // On the output it goes to, it keeps the workspace it was sent into.
    let there = to(&desk.name(0), 40.0, 60.0, Some("fixture-2"));
    assert_eq!(desk.ask(there), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (1320.0, 60.0, 500.0, 320.0));
    assert_eq!(desk.group(0), Some(30));
    assert_eq!(desk.told_interactive(), [0], "once");
}

/// The dialog took its size, its parent has not: the batch still holds the dialog's place and
/// the workspace of the first send, which the second one replaces.
#[test]
fn a_send_replaces_the_workspace_of_one_that_still_waits_for_another_window() {
    let mut desk = Desk::new(&[((300.0, 50.0, 400.0, 300.0), 30)]);
    desk.map((320.0, 80.0, 100.0, 80.0), 30, Some(0));
    for at in [0, 1] {
        assert_eq!(desk.ask(sized(&desk.name(at), 200.0, 150.0)), DONE);
    }
    assert_eq!(desk.ask(send(&desk.name(0), Some(21), None)), DONE);
    desk.takes(1);
    assert_eq!(desk.group(1), Some(30), "its parent keeps it waiting");
    let again = send(&desk.name(0), Some(30), Some("fixture-2"));
    assert_eq!(desk.ask(again), DONE);
    desk.takes(0);
    assert_eq!([desk.group(0), desk.group(1)], [Some(30); 2]);
    assert_eq!(desk.rect(0), (1580.0, 50.0, 200.0, 150.0));
    assert_eq!(desk.rect(1), (1600.0, 80.0, 200.0, 150.0));
}

#[test]
fn a_send_back_to_the_workspace_it_is_still_in_ends_the_sends_before_it() {
    let mut desk = Desk::new(&[((300.0, 50.0, 400.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 500.0, 320.0)), DONE);
    for request in [
        send(&desk.name(0), None, Some("fixture-2")),
        send(&desk.name(0), Some(12), None),
        send(&desk.name(0), Some(11), None),
    ] {
        assert_eq!(desk.ask(request), DONE);
    }
    desk.takes(0);
    assert_eq!(desk.rect(0), (300.0, 50.0, 500.0, 320.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
}

#[test]
fn a_send_right_after_a_resize_leaves_the_focus_on_its_output() {
    let mut desk = Desk::new(&[
        ((100.0, 50.0, 400.0, 300.0), 11),
        ((1380.0, 60.0, 320.0, 240.0), 21),
        ((600.0, 50.0, 400.0, 300.0), 11),
    ]);
    assert_eq!(desk.ask(sized(&desk.name(2), 500.0, 320.0)), DONE);
    assert_eq!(desk.ask(send(&desk.name(2), Some(12), None)), DONE);
    assert_eq!(shown_in(&desk, 2), (Some(12), false));
    assert_eq!(
        desk.focus(),
        Some(0),
        "not the other output's, focused later"
    );
    desk.takes(2);
    assert_eq!(desk.rect(2), (600.0, 50.0, 500.0, 320.0));
    assert_eq!(shown_in(&desk, 2), (Some(12), false));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_send_to_where_a_resize_leaves_a_window_goes_by_the_size_its_client_takes() {
    let mut desk = Desk::new(&[((1000.0, 50.0, 600.0, 300.0), 21)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 900.0, 300.0)), DONE);
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    desk.roundtrip();
    desk.draw(desk.windows[0].toplevel, (500, 300));
    assert_eq!(desk.rect(0), (1000.0, 50.0, 500.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_send_to_the_workspace_of_a_family_that_waits_changes_nothing() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    desk.map((120.0, 80.0, 100.0, 80.0), 11, Some(0));
    desk.map((600.0, 50.0, 400.0, 300.0), 11, None);
    let _ = desk.told();
    let stack = |desk: &Desk| desk.hosted.fixture.state().windows().world().stack;
    let before = stack(&desk);
    assert_eq!(desk.ask(sized(&desk.name(1), 200.0, 150.0)), DONE);
    assert_eq!(desk.ask(send(&desk.name(0), Some(11), None)), DONE);
    desk.takes(1);
    assert_eq!(desk.rect(1), (120.0, 80.0, 200.0, 150.0));
    assert_eq!(stack(&desk), before, "not raised");
    assert_eq!(desk.told_interactive(), [1], "of its resize alone");
}

#[test]
fn a_send_to_where_a_drop_is_snapping_a_window_keeps_the_snap() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    desk.drop_left(0, 300.0, 100.0);
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-1"))), DONE);
    desk.takes(0);
    assert!(desk.snapped(0));
    assert_eq!(desk.rect(0), (0.0, 0.0, 640.0, 800.0));
    // It remembers its own size.
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (1280.0, 0.0, 400.0, 300.0));
}

#[test]
fn a_move_on_the_way_out_of_a_maximize_is_where_it_goes_back_to() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    desk.set_state(0, WindowState::Maximized);
    desk.ask_state(0, WindowState::Normal);
    assert_eq!(desk.ask(to(&desk.name(0), 700.0, 70.0, None)), DONE);
    desk.ask_state(0, WindowState::Maximized);
    desk.takes(0);
    assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0));
    desk.set_state(0, WindowState::Normal);
    assert_eq!(desk.rect(0), (700.0, 70.0, 400.0, 300.0));
}

/// Its client has not taken the size it has there: the window fills the output it was sent to,
/// not the one it is still on.
#[test]
fn a_window_filled_right_after_a_send_fills_the_output_it_goes_to() {
    let there = |desk: &mut Desk| {
        assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    };
    let filled = |desk: &mut Desk, state: WindowState| {
        desk.ask_state(0, state);
        desk.takes(0);
        assert_eq!(desk.rect(0), (1280.0, 0.0, 1000.0, 700.0), "{state:?}");
        assert_eq!(shown_in(desk, 0), (Some(21), true));
        desk.set_state(0, WindowState::Normal);
        let id = desk.windows[0].id;
        if desk.hosted.fixture.state().windows().mode(id) == Some(WindowMode::Maximized) {
            // Out of the fullscreen, into the maximize before it.
            desk.set_state(0, WindowState::Normal);
        }
        let (x, _, width, height) = desk.rect(0);
        assert_eq!((width, height), (400.0, 300.0));
        assert!(x >= 1280.0, "{state:?}: back there, not at {x}");
    };
    for (state, next) in [
        (WindowState::Maximized, WindowState::Fullscreen),
        (WindowState::Fullscreen, WindowState::Maximized),
    ] {
        let mut desk = Desk::on(uneven(), &[((600.0, 50.0, 400.0, 300.0), 11)]);
        desk.set_state(0, state);
        there(&mut desk);
        filled(&mut desk, next);

        let mut desk = Desk::on(uneven(), &[((100.0, 50.0, 400.0, 300.0), 11)]);
        desk.snap_left(0, 300.0, 100.0);
        there(&mut desk);
        filled(&mut desk, next);
    }
}

#[test]
fn a_window_filled_right_after_a_resize_or_a_move_goes_back_to_what_was_asked() {
    let mut desk = Desk::on(uneven(), &[((100.0, 50.0, 400.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 500.0, 320.0)), DONE);
    desk.set_state(0, WindowState::Maximized);
    assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0));
    desk.set_state(0, WindowState::Normal);
    assert_eq!(desk.rect(0), (100.0, 50.0, 500.0, 320.0));

    assert_eq!(desk.ask(sized(&desk.name(0), 400.0, 300.0)), DONE);
    let there = to(&desk.name(0), 20.0, 30.0, Some("fixture-2"));
    assert_eq!(desk.ask(there), DONE);
    desk.set_state(0, WindowState::Maximized);
    assert_eq!(desk.rect(0), (1280.0, 0.0, 1000.0, 700.0));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
    desk.set_state(0, WindowState::Normal);
    assert_eq!(desk.rect(0), (1300.0, 30.0, 400.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
}

/// Its client has not answered in time: the newest size it was asked for still counts.
#[test]
fn a_request_after_a_size_that_is_late_goes_on_from_that_size() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 800.0, 600.0)), DONE);
    time_is_up(&mut desk);
    assert_eq!(desk.ask(sized(&desk.name(0), 400.0, 300.0)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (100.0, 50.0, 400.0, 300.0), "back");

    assert_eq!(desk.ask(sized(&desk.name(0), 800.0, 600.0)), DONE);
    time_is_up(&mut desk);
    assert_eq!(desk.ask(to(&desk.name(0), 10.0, 20.0, None)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (10.0, 20.0, 800.0, 600.0));

    // One that chose a size of its own since is moved at that size.
    let contents = ShmContents::Sparse {
        width: 500,
        height: 400,
        stride: 2000,
    };
    (desk.client)
        .attach_shm(desk.windows[0].toplevel, contents)
        .expect("attached");
    desk.roundtrip();
    assert_eq!(desk.ask(to(&desk.name(0), 30.0, 40.0, None)), DONE);
    desk.roundtrip();
    assert_eq!(desk.rect(0), (30.0, 40.0, 500.0, 400.0));
}

/// A window that started maximized or fullscreen has no size of its own to go back to.
#[test]
fn a_window_that_started_maximized_goes_to_the_other_output_too() {
    for state in [WindowState::Maximized, WindowState::Fullscreen] {
        let mut desk = Desk::on(uneven(), &[]);
        desk.map_in(state, (900.0, 50.0, 400.0, 300.0), 11, None);
        assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0), "{state:?}");
        assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
        desk.takes(0);
        assert_eq!(desk.rect(0), (1280.0, 0.0, 1000.0, 700.0));
        assert_eq!(shown_in(&desk, 0), (Some(21), true));

        // Back at the size its client chooses, it is still there; until it chose one, there
        // is none to place.
        desk.ask_state(0, WindowState::Normal);
        for request in [
            to(&desk.name(0), 9.0, 9.0, None),
            sized(&desk.name(0), 500.0, 400.0),
            send(&desk.name(0), None, Some("fixture-1")),
        ] {
            let Response::Error { code, message } = desk.ask(request) else {
                panic!("refused");
            };
            assert_eq!(code, ErrorCode::Refused);
            assert!(message.contains("ask again"), "{message}");
        }
        desk.roundtrip();
        desk.draw(desk.windows[0].toplevel, (320, 240));
        let (x, _, width, height) = desk.rect(0);
        assert_eq!((width, height), (320.0, 240.0));
        assert!((1280.0..=2280.0 - 320.0).contains(&x), "{state:?}: {x}");
        assert_eq!(shown_in(&desk, 0), (Some(21), true));
        assert_eq!(desk.ask(to(&desk.name(0), 9.0, 9.0, None)), DONE);
        assert_eq!(desk.rect(0), (9.0, 9.0, 320.0, 240.0));
    }
}
