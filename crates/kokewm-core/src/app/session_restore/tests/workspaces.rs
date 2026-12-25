// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspaces the windows come back to: by their monitor and their cell of the grid, not
//! by the policy's numbers; not shown, without the focus; and at login, before the policy
//! declared them.

use std::path::Path;

use koke_geom::{GlobalLogical, Rect};
use koke_policy::contract::{Command, GridCell, GroupDecl, GroupId, HeadIdentity, PolicyOutputId};
use koke_policy::session::PROTOCOL_VERSION;

use super::{
    App, Win, apply, connect_as, ended, frame_of, login_is_over, long_after, place, rect,
    right_of_the_first, started, state_dir, take_size, window_ids,
};
use crate::app::activation::Outcome;
use crate::app::client::ClientState;
use crate::app::policy::bridge::{self, Effect};
use crate::output::configure::HeadId;
use crate::testkit::client::{ClientToplevel, SeatEvent, SessionReason, TestClient, TokenSpec};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_LEFTMETA};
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

/// The policy starts anew, as the C# host has it do: `groups` are its workspaces, the output
/// shows the first, and so do the `windows` it knows, which are in none as far as it knows.
fn open_policy(fixture: &mut Fixture, groups: Vec<GroupDecl>, windows: &[&Win]) {
    let first = groups[0].id;
    let mut commands = vec![Command::ResetDeclarations, Command::DeclareGroups(groups)];
    commands.push(Command::ActivateGroup {
        output: PolicyOutputId(fixture.output_id().0),
        group: first,
        transition: None,
    });
    commands.extend(windows.iter().map(|win| Command::SetGroup {
        id: bridge::policy_window(win.id),
        group: Some(first),
    }));
    fixture
        .state_mut()
        .apply_commands(commands, PROTOCOL_VERSION);
}

/// The first row of a grid of `columns` workspaces, their numbers from `first` on.
fn grid(first: u32, columns: u32) -> Vec<GroupDecl> {
    (0..columns)
        .map(|column| group(first + column, None, column))
        .collect()
}

/// An application whose windows `(name, column)` were left in the workspaces of a grid of
/// `columns`, in a session of the state directory `state` that ended; its session's id.
fn left_in(state: &Path, columns: u32, windows: &[(&str, u32)]) -> String {
    let mut fixture = started(Fixture::new().expect("a fixture"), state);
    open_policy(&mut fixture, grid(1, columns), &[]);
    let mut app = App::new(&mut fixture);
    for &(name, column) in windows {
        let win = app.open(&mut fixture, name);
        send_to(&mut fixture, &mut app, &win, 1 + column);
    }
    let id = app.id.clone();
    ended(fixture, vec![app]);
    id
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

/// At login the C# host declares its workspaces twice: for its built-in policy, and for the
/// user's some seconds later, as of a world that may not know yet where the first took the
/// windows. They stay in their own.
#[test]
fn a_second_declaration_at_login_leaves_the_windows_in_their_workspaces() {
    let state = state_dir();
    let id = left_in(state.path(), 4, &[("hidden", 1), ("shown", 0)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let hidden = app.reopen(&mut fixture, "hidden");
    let shown = app.reopen(&mut fixture, "shown");
    for _ in 0..2 {
        open_policy(&mut fixture, grid(1, 4), &[&hidden, &shown]);
        app.roundtrip(&mut fixture);
        assert_eq!(group_of(&fixture, hidden.id), Some(2));
        assert_eq!(group_of(&fixture, shown.id), Some(1));
        let windows = fixture.state().windows();
        assert!(!windows.is_shown(hidden.id));
        assert_eq!(windows.focus(), Some(shown.id));
        assert_eq!(shown_group(&fixture), Some(1));
        windows.verify_invariants().expect("in order");
    }
    // Where the user took it since, it stays.
    send_to(&mut fixture, &mut app, &hidden, 3);
    open_policy(&mut fixture, grid(1, 4), &[&shown]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, hidden.id), Some(3));
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    open_policy(&mut fixture, grid(1, 4), &[]);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let hidden = app.reopen(&mut fixture, "hidden");
    assert_eq!(group_of(&fixture, hidden.id), Some(3), "remembered there");
}

/// The built-in policy's grid is the smaller one: the workspace of a window comes with the
/// user's policy, and is not forgotten until then, wherever kokeWM ends.
#[test]
fn a_workspace_only_the_users_policy_has_is_waited_for_at_login() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("w", 4)]);

    for opened_before in [true, false] {
        for users_policy_comes in [false, true] {
            let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
            let again = |fixture: &mut Fixture| {
                let mut app = App::again(fixture, RESTORE, &id);
                let win = app.reopen(fixture, "w");
                (app, win)
            };
            let early = opened_before.then(|| again(&mut fixture));
            let known: Vec<&Win> = early.iter().map(|(_, win)| win).collect();
            open_policy(&mut fixture, grid(1, 4), &known);
            let (mut app, win) = early.unwrap_or_else(|| again(&mut fixture));
            app.roundtrip(&mut fixture);
            assert_eq!(group_of(&fixture, win.id), Some(1), "the policy's choice");
            assert!(fixture.state().windows().is_shown(win.id));
            if users_policy_comes {
                open_policy(&mut fixture, grid(11, 5), &[&win]);
                app.roundtrip(&mut fixture);
                assert_eq!(group_of(&fixture, win.id), Some(15));
                assert!(!fixture.state().windows().is_shown(win.id));
                fixture.state().windows().verify_invariants().expect("ok");
            }
            ended(fixture, vec![app]);
        }
    }
}

/// Once the login is over, a policy that starts anew (the user changed it) takes no window
/// anywhere: neither one that was in its workspace, nor one whose workspace never came.
#[test]
fn a_policy_that_starts_long_after_the_login_moves_no_window() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("kept", 1), ("lost", 4)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    open_policy(&mut fixture, grid(1, 4), &[]);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let kept = app.reopen(&mut fixture, "kept");
    let lost = app.reopen(&mut fixture, "lost");
    assert_eq!(group_of(&fixture, kept.id), Some(2));
    assert_eq!(group_of(&fixture, lost.id), Some(1));
    long_after(&mut fixture);
    open_policy(&mut fixture, grid(1, 5), &[&kept, &lost]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, kept.id), Some(1), "as the policy says");
    assert_eq!(group_of(&fixture, lost.id), Some(1));
    ended(fixture, vec![app]);
}

/// The user goes to the workspace of a window that is still to map: it takes the focus there,
/// and what its application was started with holds, as for any window that opens.
#[test]
fn a_window_that_maps_where_the_user_went_takes_the_focus() {
    let mut fixture = Fixture::new().expect("a fixture");
    declare(&mut fixture, vec![group(1, None, 0), group(2, None, 1)]);
    let id = left_on_the_second(&mut fixture);
    let (_client, before, started_with) = focused_client(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let toplevel = app.client.create_toplevel_without_commit().expect("one");
    app.client
        .restore_in_session(app.session, toplevel, "w")
        .expect("a request");
    app.client.commit(toplevel).expect("the first commit");
    app.roundtrip(&mut fixture);
    assert_eq!(fixture.state().windows().focus(), Some(before));

    let output = fixture.output_id();
    let second = Some(groups::GroupId(2));
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::ShowGroup(output, second)));
    take_size(&mut app.client, toplevel);
    app.roundtrip(&mut fixture);
    let window = *window_ids(&fixture).last().expect("the window");
    let windows = fixture.state().windows();
    assert_eq!(windows.group(window), second);
    assert!(windows.is_shown(window));
    assert_eq!(windows.focus(), Some(window));

    app.client
        .activate(toplevel, &started_with)
        .expect("a request");
    app.roundtrip(&mut fixture);
    let outcomes = fixture.state().activation_outcomes();
    assert_ne!(outcomes.last(), Some(&(window, Outcome::Refused)));
}

/// What an application was started with does not take its window out of the taskbar.
#[test]
fn a_minimized_window_stays_so_whatever_it_was_started_with() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    apply(
        &mut fixture,
        &mut app,
        &win,
        WmOp::SetMinimized(win.id, true),
    );
    let id = app.quit(&mut fixture);
    let (_client, focused, started_with) = focused_client(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    app.client
        .activate(win.toplevel, &started_with)
        .expect("a request");
    app.roundtrip(&mut fixture);
    let windows = fixture.state().windows();
    assert!(windows.is_minimized(win.id));
    assert_eq!(windows.focus(), Some(focused));
    let outcomes = fixture.state().activation_outcomes();
    assert_eq!(outcomes.last(), Some(&(win.id, Outcome::Refused)));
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
    // The second is across both monitors, a little more of it on its own.
    for x in [1400.0, 1060.0] {
        let state = state_dir();
        let was = rect(x, 100.0, 500.0, 300.0);
        let id = left_on_two_monitors(state.path(), was, 4);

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
}

/// An application whose window was at `was`, on the second of two monitors, in group `group` of
/// [`of_two_monitors`], in a session of the state directory `state` that ended; its session's id.
fn left_on_two_monitors(state: &Path, was: Rect<f64, GlobalLogical>, group: u32) -> String {
    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state);
    declare(&mut fixture, of_two_monitors(1));
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    place(&mut fixture, &mut app, &win, was);
    send_to(&mut fixture, &mut app, &win, group);
    let id = app.id.clone();
    ended(fixture, vec![app]);
    id
}

/// The first commit of the window "w" as it was; its client is still to draw it.
fn commit_first(fixture: &mut Fixture, app: &mut App) -> ClientToplevel {
    let toplevel = app.client.create_toplevel_without_commit().expect("one");
    app.client
        .restore_in_session(app.session, toplevel, "w")
        .expect("a request");
    app.client.commit(toplevel).expect("the first commit");
    app.roundtrip(fixture);
    toplevel
}

/// The windows go into their workspaces before a loop iteration's frames, and what is read of
/// them after the frames moves nothing: nobody would draw that until something else changes.
#[test]
fn a_window_that_is_home_moves_before_the_frames() {
    let state = state_dir();
    let id = left_on_two_monitors(state.path(), rect(1400.0, 100.0, 500.0, 300.0), 4);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, of_two_monitors(1)[..2].to_vec());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    fixture.plug_output("fixture-2", right_of_the_first(), HeadId(7));
    assert_eq!(fixture.state().windows().home(win.id), None, "it is home");
    let state = fixture.state_mut();
    // As when its place waited for its size, and the policy's batch did not.
    let groups = of_two_monitors(1).into_iter().map(bridge::group_spec);
    state.windows.declare_groups(groups.collect());
    let _drawn = state.take_redraw();
    state.refresh_published();
    assert!(!state.redraw_pending());
    assert_ne!(state.windows().group(win.id), Some(groups::GroupId(4)));
    state.follow_restored_windows();
    assert_eq!(state.windows().group(win.id), Some(groups::GroupId(4)));
    assert!(state.redraw_pending());
}

/// The monitor of a window comes while its client is still to draw it: it maps there, in its
/// workspace, whether or not the policy kept that while the monitor was away. It takes no
/// focus, and what its application was started with does not bring the user there.
#[test]
fn a_window_maps_on_its_monitor_though_that_came_after_its_first_commit() {
    let state = state_dir();
    let was = rect(1400.0, 100.0, 500.0, 300.0);
    let id = left_on_two_monitors(state.path(), was, 4);

    for (kept, at_login) in [(2, true), (4, true), (2, false), (4, false)] {
        let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
        if !at_login {
            login_is_over(&mut fixture);
        }
        declare(&mut fixture, of_two_monitors(1)[..kept].to_vec());
        let (_client, focused, started_with) = focused_client(&mut fixture);
        let mut app = App::again(&mut fixture, RESTORE, &id);
        let toplevel = commit_first(&mut fixture, &mut app);
        let second = fixture.plug_output("fixture-2", right_of_the_first(), HeadId(7));
        declare(&mut fixture, of_two_monitors(1));
        take_size(&mut app.client, toplevel);
        app.roundtrip(&mut fixture);
        let window = *window_ids(&fixture).last().expect("the window");
        let windows = fixture.state().windows();
        assert_eq!(windows.rect(window), Some(was));
        assert_eq!(windows.output_of(window), Some(second));
        assert_eq!(windows.home(window), None);
        assert_eq!(windows.group(window), Some(groups::GroupId(4)));
        assert_eq!(windows.focus(), Some(focused));
        windows.verify_invariants().expect("in order");
        let mut told = app.client.seat_events().iter();
        let is_focus = |event: &SeatEvent| matches!(event, SeatEvent::KeyboardEnter { .. });
        assert!(!told.any(is_focus), "not even for a moment");

        app.client
            .activate(toplevel, &started_with)
            .expect("a request");
        app.roundtrip(&mut fixture);
        let outcomes = fixture.state().activation_outcomes();
        assert_eq!(outcomes.last(), Some(&(window, Outcome::Refused)));
        ended(fixture, vec![app]);
    }
}

/// The policy opened a launched window in the workspace shown on the monitor the user is at; its
/// own monitor, which came since, shows another of the same ones: it is seen there.
#[test]
fn a_launched_window_is_seen_on_its_monitor_that_came_since() {
    let state = state_dir();
    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state.path());
    let any_monitors = || vec![group(1, None, 0), group(2, None, 1)];
    declare(&mut fixture, any_monitors());
    let mut app = App::new(&mut fixture);
    let win = app.open(&mut fixture, "w");
    let was = rect(1400.0, 100.0, 500.0, 300.0);
    place(&mut fixture, &mut app, &win, was);
    let id = app.id.clone();
    ended(fixture, vec![app]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, any_monitors());
    let (first, second) = (fixture.output_id(), Some(groups::GroupId(2)));
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::ShowGroup(first, second)));
    let client = fixture.connect().expect("a client");
    let mut app = App::asking(&mut fixture, client, SessionReason::Launch, Some(&id));
    let toplevel = commit_first(&mut fixture, &mut app);
    let window = *window_ids(&fixture).last().expect("the window");
    // As a policy that names a workspace in its answer has it.
    let windows = &mut fixture.state_mut().windows;
    windows
        .apply(WmOp::SetGroup(window, second))
        .expect("known");
    let own = fixture.plug_output("fixture-2", right_of_the_first(), HeadId(7));
    take_size(&mut app.client, toplevel);
    app.roundtrip(&mut fixture);
    let windows = fixture.state().windows();
    assert_eq!(windows.rect(window), Some(was));
    assert_eq!(windows.group(window), windows.shown_group(own));
    assert_ne!(windows.group(window), second);
    assert_eq!(windows.focus(), Some(window));
}

/// Two monitors hold parts of a window: the one that holds most of it is its own, though its
/// corner is on the other, before it maps too.
#[test]
fn a_window_across_two_monitors_waits_for_the_workspace_of_its_own() {
    let state = state_dir();
    let was = rect(1200.0, 100.0, 500.0, 300.0);
    let id = left_on_two_monitors(state.path(), was, 4);

    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let toplevel = commit_first(&mut fixture, &mut app);
    let window = *window_ids(&fixture).last().expect("the window");
    declare(&mut fixture, of_two_monitors(1));
    assert_eq!(group_of(&fixture, window), Some(4));
    take_size(&mut app.client, toplevel);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, window), Some(4));
    assert_eq!(fixture.state().windows().rect(window), Some(was));
}

/// Its own monitor shows its workspace: what its application was started with holds, though the
/// monitor its corner is on shows another.
#[test]
fn a_window_across_two_monitors_is_in_sight_on_its_own() {
    let state = state_dir();
    let id = left_on_two_monitors(state.path(), rect(1200.0, 100.0, 500.0, 300.0), 3);

    let mut fixture = started(Fixture::two_outputs().expect("a fixture"), state.path());
    let (_client, _, started_with) = focused_client(&mut fixture);
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let toplevel = commit_first(&mut fixture, &mut app);
    declare(&mut fixture, of_two_monitors(1));
    app.client
        .activate(toplevel, &started_with)
        .expect("a request");
    app.roundtrip(&mut fixture);
    let window = *window_ids(&fixture).last().expect("the window");
    assert_eq!(group_of(&fixture, window), Some(3));
    let outcomes = fixture.state().activation_outcomes();
    assert_eq!(outcomes.last(), Some(&(window, Outcome::UntilMapped)));
}

/// Moves (`BTN_LEFT`) or resizes (`BTN_RIGHT`) `win` by `by` from inside it, up to the drop:
/// the button is still down.
fn drag(fixture: &mut Fixture, win: &Win, button: u32, by: (f64, f64)) {
    let at = frame_of(fixture, win).origin();
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(at.x() + 5.0, at.y() + 5.0);
    fixture.button(button, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(at.x() + 5.0 + by.0, at.y() + 5.0 + by.1);
    assert!(fixture.state().interactive.holds(win.id));
}

/// The policy declares its workspaces while the user drags a window that waits for its own: it
/// does not vanish from their hand, nor as they drop it.
#[test]
fn a_window_the_user_drags_does_not_go_to_its_workspace() {
    let state = state_dir();
    let id = left_in(state.path(), 4, &[("w", 1)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    drag(&mut fixture, &win, BTN_LEFT, (40.0, 30.0));
    for _ in 0..2 {
        open_policy(&mut fixture, grid(1, 4), &[&win]);
        app.roundtrip(&mut fixture);
        assert_eq!(group_of(&fixture, win.id), Some(1));
    }
    fixture.button(BTN_LEFT, false);
    app.roundtrip(&mut fixture);
    open_policy(&mut fixture, grid(1, 4), &[&win]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(1));
    assert!(fixture.state().windows().is_shown(win.id));
}

/// The user's policy numbers its workspaces anew while they resize a window whose workspace the
/// built-in policy does not have: where the policy puts it meanwhile is nobody's choice.
#[test]
fn a_window_the_user_resizes_goes_to_its_workspace_afterwards() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("w", 4)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    open_policy(&mut fixture, grid(1, 4), &[&win]);
    app.roundtrip(&mut fixture);
    drag(&mut fixture, &win, BTN_RIGHT, (10.0, 10.0));
    open_policy(&mut fixture, grid(11, 5), &[&win]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(11), "in their hand");
    fixture.button(BTN_RIGHT, false);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(15));
}

/// The policy puts a window that waits into the workspace shown each time it starts anew, which
/// may be another one: nobody moved it.
#[test]
fn a_window_that_waits_is_where_the_policy_puts_it_as_it_starts() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("w", 4)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    let mut from_the_second = grid(1, 4);
    from_the_second.rotate_left(1);
    for (groups, on) in [(grid(1, 4), 1), (from_the_second, 2), (grid(1, 5), 5)] {
        open_policy(&mut fixture, groups, &[&win]);
        app.roundtrip(&mut fixture);
        assert_eq!(group_of(&fixture, win.id), Some(on));
    }
}

/// A policy may number its workspaces anew without starting anew: the window it takes along is
/// not one somebody moved.
#[test]
fn a_window_that_waits_is_followed_through_other_numbers() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("w", 4)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    open_policy(&mut fixture, grid(1, 4), &[&win]);
    app.roundtrip(&mut fixture);
    for (first, columns, on) in [(11, 4, 11), (21, 5, 25)] {
        declare(&mut fixture, grid(first, columns));
        app.roundtrip(&mut fixture);
        assert_eq!(group_of(&fixture, win.id), Some(on));
    }
}

/// The built-in policy has no such workspace, and the user takes the window to another of its
/// before their own policy, which has it, runs: the window stays where they took it.
#[test]
fn a_window_taken_elsewhere_between_the_declarations_stays_there() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("w", 4)]);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    open_policy(&mut fixture, grid(1, 4), &[&win]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(1));
    send_to(&mut fixture, &mut app, &win, 3);
    open_policy(&mut fixture, grid(1, 5), &[]);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(3));
}

/// A window kokectl moves is where the user put it, as one they drag there: it does not go to
/// the workspace it waited for. One it gives a size does.
#[test]
fn a_window_kokectl_moves_does_not_go_to_its_workspace() {
    let state = state_dir();
    let id = left_in(state.path(), 5, &[("w", 4)]);

    for (moves, resizes) in [(false, false), (false, true), (true, false)] {
        let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
        let mut app = App::again(&mut fixture, RESTORE, &id);
        let win = app.reopen(&mut fixture, "w");
        open_policy(&mut fixture, grid(1, 4), &[&win]);
        app.roundtrip(&mut fixture);
        assert_eq!(group_of(&fixture, win.id), Some(1));
        if moves {
            let moved = fixture.state_mut().move_window(win.id, (30.0, 40.0), None);
            assert_eq!(moved, Ok(()));
        }
        if resizes {
            let resized = fixture.state_mut().resize_window(win.id, (300.0, 200.0));
            assert_eq!(resized, Ok(()));
        }
        open_policy(&mut fixture, grid(1, 5), &[]);
        app.roundtrip(&mut fixture);
        let group = if moves { 1 } else { 5 };
        assert_eq!(group_of(&fixture, win.id), Some(group));
    }
}

/// A policy may leave the windows of a monitor that came back where they are: one the user
/// takes home by hand is in the workspace they dropped it in, not hidden in its former one.
#[test]
fn a_window_the_user_takes_home_stays_in_the_workspace_shown() {
    let state = state_dir();
    let id = left_on_two_monitors(state.path(), rect(1400.0, 100.0, 500.0, 300.0), 4);

    let mut fixture = started(Fixture::new().expect("a fixture"), state.path());
    declare(&mut fixture, of_two_monitors(1)[..2].to_vec());
    let mut app = App::again(&mut fixture, RESTORE, &id);
    let win = app.reopen(&mut fixture, "w");
    drag(&mut fixture, &win, BTN_LEFT, (10.0, 10.0));
    fixture.plug_output("fixture-2", right_of_the_first(), HeadId(7));
    declare(&mut fixture, of_two_monitors(1));
    fixture.pointer_at(1600.0, 300.0);
    app.roundtrip(&mut fixture);
    fixture.button(BTN_LEFT, false);
    app.roundtrip(&mut fixture);
    assert_eq!(group_of(&fixture, win.id), Some(3));
    let windows = fixture.state().windows();
    assert!(windows.is_shown(win.id));
    assert_eq!(windows.home(win.id), None);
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
