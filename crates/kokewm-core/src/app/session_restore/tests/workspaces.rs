// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspaces the windows come back to: by their monitor and their cell of the grid, not
//! by the policy's numbers; not shown, without the focus; and at login, before the policy
//! declared them.

use koke_policy::contract::{Command, GridCell, GroupDecl, GroupId, HeadIdentity};
use koke_policy::session::PROTOCOL_VERSION;

use super::{
    App, Win, apply, connect_as, ended, frame_of, long_after, place, rect, right_of_the_first,
    started, state_dir,
};
use crate::app::activation::Outcome;
use crate::app::client::ClientState;
use crate::app::policy::bridge::Effect;
use crate::output::configure::HeadId;
use crate::testkit::client::{SessionReason, TestClient, TokenSpec};
use crate::testkit::fixture::Fixture;
use crate::wm::ops::WmOp;
use crate::wm::{WindowId, groups};

const RESTORE: SessionReason = SessionReason::SessionRestore;

/// The group of number `id` at column `column`, monitor `connector`'s (`None`: any output's).
fn group(id: u32, connector: Option<&str>, column: u32) -> GroupDecl {
    GroupDecl {
        id: GroupId(id),
        name: String::new(),
        output: connector.map(|connector| HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: connector.into(),
        }),
        cell: Some(GridCell { column, row: 0 }),
    }
}

/// The policy declares `groups`; each output shows its first.
fn declare(fixture: &mut Fixture, groups: Vec<GroupDecl>) {
    let commands = vec![Command::DeclareGroups(groups)];
    fixture
        .state_mut()
        .apply_commands(commands, PROTOCOL_VERSION);
}

fn group_of(fixture: &Fixture, window: WindowId) -> Option<u32> {
    fixture.state().windows().group(window).map(|group| group.0)
}

fn shown_group(fixture: &Fixture) -> Option<u32> {
    let output = fixture.output_id();
    let shown = fixture.state().windows().shown_group(output);
    shown.map(|group| group.0)
}

/// Puts `win` into group `group`.
fn send_to(fixture: &mut Fixture, app: &mut App, win: &Win, group: u32) {
    let group = Some(groups::GroupId(group));
    apply(fixture, app, win, WmOp::SetGroup(win.id, group));
}

/// A client whose window has the focus and an input serial (a click on it).
fn focused_client(fixture: &mut Fixture) -> (TestClient, WindowId, String) {
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("mapped");
    let id = *super::window_ids(fixture).last().expect("its window");
    let at = fixture.state().windows().rect(id).expect("placed").origin();
    fixture.click(at.x() + 5.0, at.y() + 5.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().windows().focus(), Some(id));
    let token = client
        .request_activation_token(TokenSpec {
            surface: Some(toplevel.into()),
            serial: true,
        })
        .expect("a token request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let token = client.activation_token(token).expect("answered").to_owned();
    (client, id, token)
}

/// An application left on the second workspace, which is not shown; its session's id.
fn left_on_the_second(fixture: &mut Fixture) -> String {
    let mut app = App::new(fixture);
    let win = app.open(fixture, "w");
    place(fixture, &mut app, &win, rect(200.0, 150.0, 500.0, 300.0));
    send_to(fixture, &mut app, &win, 2);
    assert_eq!(shown_group(fixture), Some(1));
    app.quit(fixture)
}

#[test]
fn a_window_comes_back_to_a_workspace_not_shown_without_the_focus() {
    let mut fixture = Fixture::new().expect("a fixture");
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let id = left_on_the_second(&mut fixture);
    let (_client, focused, started_with) = focused_client(&mut fixture);
    // The policy's numbers are others in its next run.
    declare(&mut fixture, vec![group(1, None, 0), group(8, None, 1)]);

    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    assert_eq!(group_of(&fixture, win.id), Some(8));
    let windows = fixture.state().windows();
    assert!(!windows.is_shown(win.id));
    assert_eq!(windows.focus(), Some(focused));
    assert_eq!(shown_group(&fixture), Some(1));
    windows.verify_invariants().expect("in order");

    // What it was started with does not bring the user there.
    app.client
        .activate(win.toplevel, &started_with)
        .expect("a request");
    app.roundtrip(&mut fixture);
    assert_eq!(shown_group(&fixture), Some(1));
    let outcomes = fixture.state().activation_outcomes();
    assert_eq!(outcomes.last(), Some(&(win.id, Outcome::Refused)));
}

/// The activation its client asks for before its first commit, as some do.
#[test]
fn an_activation_that_waits_does_not_bring_the_user_to_a_restored_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let id = left_on_the_second(&mut fixture);
    let (_client, focused, started_with) = focused_client(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.map(&mut fixture, "w", true, |client, toplevel| {
        client.activate(toplevel, &started_with).expect("a request");
    });
    assert_eq!(shown_group(&fixture), Some(1));
    assert_eq!(fixture.state().windows().focus(), Some(focused));
    // A token made since does.
    fixture
        .state_mut()
        .age_activation(std::time::Duration::from_secs(1));
    let (_other, _, token) = focused_client(&mut fixture);
    app.client
        .activate(win.toplevel, &token)
        .expect("a request");
    app.roundtrip(&mut fixture);
    assert_eq!(shown_group(&fixture), Some(2));
    assert_eq!(fixture.state().windows().focus(), Some(win.id));
}

/// A program the user launches opens where they are; one of `[[startup]]` says `launch` too,
/// and goes where it was, as long as the session just started.
#[test]
fn a_launched_application_opens_on_the_workspace_shown_but_at_login() {
    let state = state_dir();
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let id = left_on_the_second(&mut fixture);
    for (of_login, late, on) in [(false, false, 1), (true, false, 2), (true, true, 1)] {
        let client = connect_as(&mut fixture, |data: ClientState| data.of_login(of_login));
        let mut app = App::asking(&mut fixture, client, SessionReason::Launch, Some(&id));
        if late {
            long_after(&mut fixture);
        }
        let win = app.reopen(&mut fixture, "w");
        assert!(app.is_window_restored(&win));
        let where_it_is = group_of(&fixture, win.id);
        assert_eq!(where_it_is, Some(on), "of login: {of_login}, late: {late}");
        assert_eq!(frame_of(&fixture, &win), rect(200.0, 150.0, 500.0, 300.0));
        assert_eq!(shown_group(&fixture), Some(1));
        send_to(&mut fixture, &mut app, &win, 2);
        app.quit(&mut fixture);
    }
}

/// An application that started again long ago opens a window it had: the user asked for it.
#[test]
fn a_window_restored_long_after_the_restart_opens_on_the_workspace_shown() {
    let mut fixture = Fixture::new().expect("a fixture");
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let id = left_on_the_second(&mut fixture);
    for reason in [SessionReason::Recover, RESTORE] {
        let mut app = App::again(&mut fixture, reason, &id);
        long_after(&mut fixture);
        let win = app.reopen(&mut fixture, "w");
        assert!(app.is_window_restored(&win));
        assert_eq!(group_of(&fixture, win.id), Some(1), "{reason:?}");
        assert_eq!(fixture.state().windows().focus(), Some(win.id));
        send_to(&mut fixture, &mut app, &win, 2);
        app.quit(&mut fixture);
    }
}

/// The windows of the login come before the policy host: they are shown until it declares its
/// workspaces, and are in their own from then on.
#[test]
fn windows_that_come_before_the_workspaces_go_into_their_own() {
    let state = state_dir();
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let mut app = App::new(&mut fixture);
    let first = app.open(&mut fixture, "first");
    let second = app.open(&mut fixture, "second");
    send_to(&mut fixture, &mut app, &second, 2);
    assert_eq!(group_of(&fixture, first.id), Some(1));
    let id = app.id.clone();
    ended(fixture, vec![app]);

    // A login whose policy never comes: nothing is forgotten.
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "second");
    place(&mut fixture, &mut app, &win, rect(1.0, 2.0, 300.0, 200.0));
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let first = app.reopen(&mut fixture, "first");
    let second = app.reopen(&mut fixture, "second");
    let windows = fixture.state().windows();
    assert!(windows.is_shown(second.id), "no workspace yet");
    assert_eq!(windows.focus(), Some(second.id));
    declare(&mut fixture, vec![group(7, None, 0), group(9, None, 1)]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, first.id), Some(7));
    assert_eq!(group_of(&fixture, second.id), Some(9));
    assert_eq!(shown_group(&fixture), Some(7));
    let windows = fixture.state().windows();
    assert!(!windows.is_shown(second.id));
    assert_eq!(
        windows.focus(),
        Some(first.id),
        "it went with the workspace"
    );
    windows.verify_invariants().expect("in order");
    // Once: the user's own choice stays as the policy declares them again.
    send_to(&mut fixture, &mut app, &second, 7);
    declare(&mut fixture, vec![group(7, None, 0), group(9, None, 1)]);
    assert_eq!(group_of(&fixture, second.id), Some(7));
}

/// What an application was started with before the policy had its workspaces does not bring the
/// user to the window's as the policy declares them.
#[test]
fn an_activation_of_before_the_workspaces_does_not_switch_to_the_windows() {
    let state = state_dir();
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let id = left_on_the_second(&mut fixture);
    ended(fixture, Vec::new());

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let (_client, _, started_with) = focused_client(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(2));
    app.client
        .activate(win.toplevel, &started_with)
        .expect("a request");
    app.roundtrip(&mut fixture);
    assert_eq!(shown_group(&fixture), Some(1));
    let outcomes = fixture.state().activation_outcomes();
    assert_eq!(outcomes.last(), Some(&(win.id, Outcome::Refused)));
}

/// An activation of before the workspaces brings the user to a window that is in the one shown.
#[test]
fn an_activation_of_before_the_workspaces_holds_for_the_one_shown() {
    let state = state_dir();
    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let mut app = App::new(&mut fixture);
    app.open(&mut fixture, "w");
    let id = app.id.clone();
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    let (_client, _, started_with) = focused_client(&mut fixture);
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    app.client
        .activate(win.toplevel, &started_with)
        .expect("a request");
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(1));
    assert_eq!(fixture.state().windows().focus(), Some(win.id));
}

/// The policy may have groups that are on no grid: nothing is remembered of them, and its own
/// choice for the window stays.
#[test]
fn a_group_without_a_cell_is_the_policys_to_choose() {
    let mut fixture = Fixture::new().expect("a fixture");
    let off_the_grid = |id| GroupDecl {
        cell: None,
        ..group(id, None, 0)
    };
    declare(&mut fixture, vec![off_the_grid(1), off_the_grid(2)]);
    let id = left_on_the_second(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert!(app.is_window_restored(&win));
    assert_eq!(group_of(&fixture, win.id), Some(1));
    assert_eq!(fixture.state().windows().focus(), Some(win.id));
}

/// The policy opens the window on the monitor the user is at, in the workspace shown there; it
/// goes to its own monitor, whatever that one shows, and is seen there.
#[test]
fn a_launched_window_is_seen_on_its_own_monitor() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    let was = rect(1400.0, 100.0, 500.0, 300.0);
    place(&mut fixture, &mut app, &win, was);
    let second = fixture.state().windows().output_of(win.id).expect("on it");
    let id = app.quit(&mut fixture);
    for shown in [1, 2] {
        let shown = Some(groups::GroupId(shown));
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::ShowGroup(second, shown)));
        let client = fixture.connect().expect("a client");
        let mut app = App::asking(&mut fixture, client, SessionReason::Launch, Some(&id));
        let win = app.reopen(&mut fixture, "w");
        assert_eq!(frame_of(&fixture, &win), was);
        let windows = fixture.state().windows();
        assert_eq!(windows.group(win.id), shown);
        assert!(windows.is_shown(win.id));
        assert_eq!(windows.focus(), Some(win.id));
        app.quit(&mut fixture);
    }
}

/// The four workspaces of the fixture's two monitors, the first `first`.
fn of_two_monitors(first: u32) -> Vec<GroupDecl> {
    vec![
        group(first, Some("fixture-1"), 0),
        group(first + 1, Some("fixture-1"), 1),
        group(first + 2, Some("fixture-2"), 0),
        group(first + 3, Some("fixture-2"), 1),
    ]
}

/// A window whose monitor is away as it comes back is in its workspace again once it is home,
/// in this run or a later one.
#[test]
fn a_workspace_of_a_monitor_that_is_away_is_kept() {
    let state = state_dir();
    let was = rect(1400.0, 100.0, 500.0, 300.0);
    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state.path());
    declare(&mut fixture, of_two_monitors(1));
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    place(&mut fixture, &mut app, &win, was);
    send_to(&mut fixture, &mut app, &win, 4);
    let id = app.id.clone();
    ended(fixture, vec![app]);

    for back in [false, true] {
        let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
        declare(&mut fixture, of_two_monitors(1)[..2].to_vec());
        let mut app = App::again(&mut fixture, RESTORE, &id);
        let win = app.reopen(&mut fixture, "w");
        assert_eq!(
            group_of(&fixture, win.id),
            Some(1),
            "of the monitor it is on"
        );
        assert!(fixture.state().windows().is_shown(win.id));
        if back {
            fixture.plug_output("fixture-2", right_of_the_first(), HeadId(7));
            app.roundtrip(&mut fixture);
            assert_eq!(frame_of(&fixture, &win), was);
            declare(&mut fixture, of_two_monitors(1));
            app.roundtrip(&mut fixture);
            assert_eq!(group_of(&fixture, win.id), Some(4));
            assert!(!fixture.state().windows().is_shown(win.id));
        }
        ended(fixture, vec![app]);
    }
    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state.path());
    declare(&mut fixture, of_two_monitors(1));
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert_eq!(group_of(&fixture, win.id), Some(4));
    assert_eq!(frame_of(&fixture, &win), was);
}

/// Each monitor has workspaces of its own at the same cells.
#[test]
fn a_window_comes_back_to_its_monitors_workspace() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    declare(&mut fixture, of_two_monitors(1));
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    place(
        &mut fixture,
        &mut app,
        &win,
        rect(1400.0, 100.0, 500.0, 300.0),
    );
    send_to(&mut fixture, &mut app, &win, 4);
    let id = app.quit(&mut fixture);
    declare(&mut fixture, of_two_monitors(11));
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert_eq!(group_of(&fixture, win.id), Some(14));
    assert_eq!(frame_of(&fixture, &win), rect(1400.0, 100.0, 500.0, 300.0));
    app.quit(&mut fixture);

    // The grid is smaller now: the window is on its monitor, on the workspace shown there.
    declare(
        &mut fixture,
        vec![
            group(1, Some("fixture-1"), 0),
            group(3, Some("fixture-2"), 0),
        ],
    );
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    assert_eq!(group_of(&fixture, win.id), Some(3));
    assert!(fixture.state().windows().is_shown(win.id));
}
