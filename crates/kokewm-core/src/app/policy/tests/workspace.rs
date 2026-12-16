// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of ext-workspace (m6-plan 4.4's table, W5's row, C-05, C-06, C-33; ADR-030 decisions
//! 12–15): a taskbar's manager against the app with two outputs and a host of the second
//! stage that declared each monitor's groups, and answers (or not) the switches the
//! taskbar's commits ask for. What the taskbar is told, in which `done`, and when. And, on
//! the same desk (m7 dog2, the homes), what the host is told of a hidden workspace's window
//! across an unplug and a replug of its monitor, and how its answer puts the window back.

use koke_policy::contract::{
    ActivateGroupReply, ChangeReason, Command, Event, GridCell, GroupDecl, GroupId,
    GroupSwitchCause, HeadIdentity, PolicyOutputId, Reply, Request, RequestKind, ToPolicy,
};
use smithay::output::{Output, PhysicalProperties, Subpixel};

use super::super::bridge;
use super::super::remote::RemoteLimits;
use super::Hosted;
use crate::app::census_keys::SHELL_WORKSPACE_HANDLES;
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::testkit::client::{
    CAN_ACTIVATE, ClientSurface, ClientWorkspaces, TestClient, WORKSPACE_ACTIVE, WorkspaceEvent,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::groups::GroupId as WmGroupId;

use WorkspaceEvent::{
    Capabilities, Coordinates, Done, Finished, Group, GroupCapabilities, GroupRemoved, Name,
    OutputEnter, Removed, State, Workspace, WorkspaceEnter, WorkspaceLeave,
};

// The wl_outputs bound after the groups: told at the publish, after its changes (judgment-log
// 146.2).
mod binds;

/// A group of `monitor` (`fixture-N`; none: any output may show it).
fn decl(id: u32, name: &str, monitor: Option<u32>, cell: Option<(u32, u32)>) -> GroupDecl {
    GroupDecl {
        id: GroupId(id),
        name: name.into(),
        output: monitor.map(|n| HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: format!("fixture-{n}"),
        }),
        cell: cell.map(|(column, row)| GridCell { column, row }),
    }
}

/// Groups 11 and 12 of fixture-1 and 21 and 22 of fixture-2, on a grid of two columns, and
/// group 30 for any output (the taskbar's workspaces 0–4 in this order).
fn desk_groups() -> Vec<GroupDecl> {
    vec![
        decl(11, "", Some(1), Some((0, 0))),
        decl(12, "", Some(1), Some((1, 0))),
        decl(21, "", Some(2), Some((0, 0))),
        decl(22, "", Some(2), Some((1, 0))),
        decl(30, "any", None, None),
    ]
}

fn allow() -> Reply {
    Reply::ActivateGroup(ActivateGroupReply {
        allow: true,
        transition: None,
    })
}

fn deny() -> Reply {
    Reply::ActivateGroup(ActivateGroupReply {
        allow: false,
        transition: None,
    })
}

/// The app with the host's groups, fixture-1 showing 11 and fixture-2 21, and a taskbar
/// that bound a manager.
struct Desk {
    hosted: Hosted,
    bar: TestClient,
    m: ClientWorkspaces,
    outputs: [OutputId; 2],
}

impl Desk {
    fn new() -> Self {
        let mut hosted = Hosted::speaking(
            Fixture::two_outputs().expect("a fixture"),
            RemoteLimits::default(),
            2,
        );
        let ids = hosted.fixture.output_ids();
        let outputs = [ids[0], ids[1]];
        let show = |output: OutputId, group: u32| Command::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: GroupId(group),
            transition: None,
        };
        hosted.send(vec![
            Command::ResetDeclarations,
            Command::DeclareGroups(desk_groups()),
            show(outputs[0], 11),
            show(outputs[1], 21),
        ]);
        let mut bar = hosted.fixture.connect().expect("a taskbar");
        hosted.fixture.roundtrip(&mut bar).expect("a roundtrip");
        let m = bar.bind_workspaces().expect("the workspace global");
        hosted.fixture.roundtrip(&mut bar).expect("a roundtrip");
        Self {
            hosted,
            bar,
            m,
            outputs,
        }
    }

    fn roundtrip(&mut self) {
        self.hosted
            .fixture
            .roundtrip(&mut self.bar)
            .expect("a roundtrip");
    }

    /// How many events the taskbar's manager got so far.
    fn mark(&self) -> usize {
        self.bar.workspace_events(self.m).len()
    }

    /// The events the taskbar's manager got since `mark`.
    fn since(&self, mark: usize) -> Vec<WorkspaceEvent> {
        self.bar.workspace_events(self.m)[mark..].to_vec()
    }

    /// The taskbar activates `workspaces` and commits.
    fn commit(&mut self, workspaces: &[usize]) {
        for &w in workspaces {
            self.bar.activate_workspace(self.m, w);
        }
        self.bar.commit_workspaces(self.m);
        self.roundtrip();
    }

    /// The host's next request: a switch of a group, as a taskbar asked.
    fn switch_asked(&mut self, output: OutputId, group: u32) -> Request {
        let request = self.hosted.request();
        assert_eq!(
            request.kind,
            RequestKind::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(group),
                cause: GroupSwitchCause::ExtWorkspace,
                mode: None,
            }
        );
        request
    }

    /// The host was sent no request since it read last.
    fn nothing_asked(&mut self) {
        let requests: Vec<_> = self
            .hosted
            .host
            .pending()
            .into_iter()
            .filter(|msg| matches!(msg, ToPolicy::Request(_)))
            .collect();
        assert!(requests.is_empty(), "{requests:?}");
    }

    /// The host answers `request` with `reply`, and the taskbar sees what follows.
    fn answer(&mut self, request: &Request, reply: Reply) {
        self.hosted.answer(request, reply);
        self.roundtrip();
    }

    /// Locks the session with a client of its own, which every output shows.
    fn lock(&mut self) -> TestClient {
        let fixture = &mut self.hosted.fixture;
        let mut locker = fixture.connect().expect("a lock client");
        locker.lock_session().expect("a lock");
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        for id in self.outputs {
            assert!(fixture.state_mut().scene_lock(id).is_some());
            fixture.state_mut().lock_frame_shown(id);
        }
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        assert!(locker.is_locked());
        locker
    }

    fn unlock(&mut self, mut locker: TestClient) {
        locker.unlock_session().expect("an unlock");
        self.hosted
            .fixture
            .roundtrip(&mut locker)
            .expect("a roundtrip");
        self.roundtrip();
    }
}

/// 4.4's bind: each output's group (no capability, its output), each declared group a
/// workspace (its name, coordinates, state and capabilities; the group any output may show
/// in no group, which cannot be activated), the workspaces entering their groups, one
/// `done`. A wl_output bound later is entered. The objects are counted until the taskbar
/// goes.
#[test]
fn a_taskbar_is_told_each_outputs_group_and_the_declared_groups() {
    let mut desk = Desk::new();
    assert_eq!(desk.bar.global_version("ext_workspace_manager_v1"), Some(1));
    let workspace = |n: usize, name: &str, cell: &[u32], state: u32, caps: u32| {
        [
            Workspace(n),
            Name(n, name.into()),
            Coordinates(n, cell.to_vec()),
            State(n, state),
            Capabilities(n, caps),
        ]
    };
    let mut want = vec![
        Group(0),
        GroupCapabilities(0, 0),
        OutputEnter(0, "fixture-1".into()),
        Group(1),
        GroupCapabilities(1, 0),
        OutputEnter(1, "fixture-2".into()),
    ];
    want.extend(workspace(0, "1,1", &[0, 0], WORKSPACE_ACTIVE, CAN_ACTIVATE));
    want.extend(workspace(1, "2,1", &[1, 0], 0, CAN_ACTIVATE));
    want.extend(workspace(2, "1,1", &[0, 0], WORKSPACE_ACTIVE, CAN_ACTIVATE));
    want.extend(workspace(3, "2,1", &[1, 0], 0, CAN_ACTIVATE));
    want.extend(workspace(4, "any", &[], 0, 0));
    want.extend([
        WorkspaceEnter {
            group: 0,
            workspace: 0,
        },
        WorkspaceEnter {
            group: 0,
            workspace: 1,
        },
        WorkspaceEnter {
            group: 1,
            workspace: 2,
        },
        WorkspaceEnter {
            group: 1,
            workspace: 3,
        },
        Done,
    ]);
    assert_eq!(desk.since(0), want);

    let mark = desk.mark();
    desk.bar.bind_output_again(1).expect("a second wl_output");
    desk.roundtrip();
    assert_eq!(desk.since(mark), [OutputEnter(1, "fixture-2".into()), Done]);

    let census = || desk.hosted.fixture.census().count(SHELL_WORKSPACE_HANDLES);
    assert_eq!(census(), 8, "the manager, two groups and five workspaces");
    let Desk {
        mut hosted, bar, ..
    } = desk;
    hosted.fixture.disconnect(bar).expect("disconnected");
    assert_eq!(hosted.fixture.census().count(SHELL_WORKSPACE_HANDLES), 0);
}

/// 4.4, 3 の 17 (ADR-030 decision 15): a new declaration is told in one `done`, leaves
/// first, then the workspaces that went, the new ones, the enters, the names; a cell taken
/// away empties the coordinates of every workspace of its group in one `done`.
#[test]
fn a_declaration_is_told_in_one_done() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    let mut groups = desk_groups();
    groups[0].name = "main".into();
    groups[1] = decl(13, "", Some(1), Some((2, 0)));
    desk.hosted
        .send(vec![Command::DeclareGroups(groups.clone())]);
    desk.roundtrip();
    assert_eq!(
        desk.since(mark),
        [
            WorkspaceLeave {
                group: 0,
                workspace: 1
            },
            Removed(1),
            Workspace(5),
            Name(5, "3,1".into()),
            Coordinates(5, vec![2, 0]),
            State(5, 0),
            Capabilities(5, CAN_ACTIVATE),
            WorkspaceEnter {
                group: 0,
                workspace: 5
            },
            Name(0, "main".into()),
            Done,
        ]
    );

    let mark = desk.mark();
    groups[1].cell = None;
    desk.hosted.send(vec![Command::DeclareGroups(groups)]);
    desk.roundtrip();
    assert_eq!(
        desk.since(mark),
        [
            Name(5, "13".into()),
            Coordinates(0, vec![]),
            Coordinates(5, vec![]),
            Done
        ]
    );
}

/// 4.4's hotplug: an output that goes takes its group away (its workspaces leave first);
/// its monitor's groups stay, in no group, and cannot be activated: their activate asks
/// nothing.
#[test]
fn an_output_that_goes_takes_its_group_away() {
    let mut desk = Desk::new();
    let mark = desk.mark();
    let gone = desk.outputs[1];
    desk.hosted.fixture.remove_output(gone);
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
    let _ = desk.hosted.host.pending();
    desk.commit(&[3]);
    desk.nothing_asked();
}

/// 4.4's activate + commit (3 の 16): an activate waits for its commit, and the commit for
/// the host's answer: no state before it. An allowed switch is told in one `done`; a refused
/// one changes nothing.
#[test]
fn an_activate_waits_for_its_commit_and_its_answer() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs;
    let mark = desk.mark();
    desk.bar.activate_workspace(desk.m, 1);
    desk.roundtrip();
    desk.nothing_asked();

    desk.bar.commit_workspaces(desk.m);
    desk.roundtrip();
    let request = desk.switch_asked(left, 12);
    assert_eq!(desk.since(mark), [], "no state before the answer");
    desk.answer(&request, allow());
    assert_eq!(
        desk.since(mark),
        [State(0, 0), State(1, WORKSPACE_ACTIVE), Done]
    );

    let mark = desk.mark();
    desk.commit(&[0]);
    let request = desk.switch_asked(left, 11);
    desk.answer(&request, deny());
    assert_eq!(desk.since(mark), []);
}

/// C-06 (3 の 16, J-3540): a commit over two outputs asks a switch of each; the answers,
/// come in the reverse order, are told together in one `done`. With one refused, the other
/// output alone switches.
#[test]
fn a_commit_over_two_outputs_is_published_in_one_done() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs;
    let mark = desk.mark();
    desk.commit(&[1, 3]);
    let first = desk.switch_asked(left, 12);
    let second = desk.switch_asked(right, 22);
    desk.answer(&second, allow());
    assert_eq!(desk.since(mark), [], "the bundle waits for every answer");
    desk.answer(&first, allow());
    assert_eq!(
        desk.since(mark),
        [
            State(0, 0),
            State(1, WORKSPACE_ACTIVE),
            State(2, 0),
            State(3, WORKSPACE_ACTIVE),
            Done
        ]
    );

    let mark = desk.mark();
    desk.commit(&[0, 2]);
    let first = desk.switch_asked(left, 11);
    let second = desk.switch_asked(right, 21);
    desk.answer(&first, allow());
    desk.answer(&second, deny());
    assert_eq!(
        desk.since(mark),
        [State(0, WORKSPACE_ACTIVE), State(1, 0), Done]
    );
}

/// C-33: a commit while the session is locked asks nothing until the unlock; then its
/// switch is told in one `done`.
#[test]
fn a_commit_while_locked_waits_for_the_unlock() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs;
    let locker = desk.lock();
    let _ = desk.hosted.host.pending();
    let mark = desk.mark();
    desk.commit(&[1]);
    desk.nothing_asked();
    assert_eq!(desk.since(mark), []);

    desk.unlock(locker);
    let request = desk.switch_asked(left, 12);
    assert_eq!(desk.since(mark), []);
    desk.answer(&request, allow());
    assert_eq!(
        desk.since(mark),
        [State(0, 0), State(1, WORKSPACE_ACTIVE), Done]
    );
}

/// C-06, 3 の 16: the manager's next commit while the session is locked replaces its bundle
/// that waits (whose answer is then dropped, and the host told); the unlock asks for the
/// new one alone.
#[test]
fn the_next_commit_while_locked_replaces_the_waiting_one() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs;
    desk.commit(&[1]);
    let waiting = desk.switch_asked(left, 12);
    let locker = desk.lock();
    let mark = desk.mark();
    desk.commit(&[3]);
    desk.answer(&waiting, allow());
    assert_eq!(desk.hosted.dropped(), [waiting.seq]);
    assert_eq!(desk.since(mark), []);

    desk.unlock(locker);
    let request = desk.switch_asked(right, 22);
    desk.answer(&request, allow());
    desk.nothing_asked();
    assert_eq!(
        desk.since(mark),
        [State(2, 0), State(3, WORKSPACE_ACTIVE), Done]
    );
}

/// C-06, 4.4a: a workspace that goes while its commit waits drops its output's switch (the
/// host told when its answer comes); the other output's switch applies.
#[test]
fn a_workspace_that_goes_while_its_commit_waits_drops_its_output() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs;
    desk.commit(&[1, 3]);
    let first = desk.switch_asked(left, 12);
    let second = desk.switch_asked(right, 22);
    let mut groups = desk_groups();
    groups.remove(3);
    desk.hosted.send(vec![Command::DeclareGroups(groups)]);
    desk.roundtrip();
    let mark = desk.mark();
    desk.answer(&second, allow());
    assert_eq!(desk.hosted.dropped(), [second.seq]);
    desk.answer(&first, allow());
    assert_eq!(
        desk.since(mark),
        [State(0, 0), State(1, WORKSPACE_ACTIVE), Done]
    );
}

/// 4.4a: a manager stopped while its commit waits gets `finished` and nothing more; the
/// commit applies, told to the other managers.
#[test]
fn a_stopped_managers_commit_still_applies() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs;
    let other = desk.bar.bind_workspaces().expect("a second manager");
    desk.roundtrip();
    let other_mark = desk.bar.workspace_events(other).len();
    desk.commit(&[1]);
    let request = desk.switch_asked(left, 12);
    let mark = desk.mark();
    desk.bar.stop_workspaces(desk.m);
    desk.roundtrip();
    desk.answer(&request, allow());
    assert_eq!(desk.since(mark), [Finished]);
    assert_eq!(
        desk.bar.workspace_events(other)[other_mark..],
        [State(0, 0), State(1, WORKSPACE_ACTIVE), Done]
    );
}

/// 3 の 16: a host that does not answer in time is decided by FloatingPolicy, which allows;
/// its late answer is dropped.
#[test]
fn a_switch_the_host_does_not_answer_is_allowed_at_the_deadline() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs;
    let mark = desk.mark();
    desk.commit(&[1]);
    let request = desk.switch_asked(left, 12);
    desk.hosted.advance(100);
    desk.roundtrip();
    assert_eq!(
        desk.since(mark),
        [State(0, 0), State(1, WORKSPACE_ACTIVE), Done]
    );
    desk.answer(&request, deny());
    assert_eq!(desk.hosted.dropped(), [request.seq]);
}

/// CP-M6-2 E3-1 (5), J-3540 on the real path (`apply_group_switch`): the commands along the
/// first output's answer take the second output's group away, so the second answer is
/// dropped, the host told, and its output stays, whichever answer came first; the first
/// output switches, told with the declaration in one `done`.
#[test]
fn an_answer_whose_group_the_earlier_answer_took_away_is_dropped() {
    for reversed in [false, true] {
        let mut desk = Desk::new();
        let [left, right] = desk.outputs;
        desk.commit(&[1, 3]);
        let first = desk.switch_asked(left, 12);
        let second = desk.switch_asked(right, 22);
        let mut groups = desk_groups();
        groups.remove(3);
        let along = vec![Command::DeclareGroups(groups)];
        let mark = desk.mark();
        if reversed {
            desk.answer(&second, allow());
            assert_eq!(desk.since(mark), [], "the bundle waits for every answer");
        }
        desk.hosted.answer_along(&first, allow(), along);
        desk.roundtrip();
        if !reversed {
            desk.answer(&second, allow());
        }

        assert_eq!(desk.hosted.dropped(), [second.seq], "reversed: {reversed}");
        assert_eq!(
            desk.since(mark),
            [
                WorkspaceLeave {
                    group: 1,
                    workspace: 3
                },
                Removed(3),
                State(0, 0),
                State(1, WORKSPACE_ACTIVE),
                Done
            ],
            "reversed: {reversed}"
        );
        let world = desk.hosted.fixture.state_mut().policy_world_now();
        let active: Vec<_> = world.outputs.iter().map(|o| o.active_group).collect();
        assert_eq!(
            active,
            [Some(GroupId(12)), Some(GroupId(21))],
            "reversed: {reversed}"
        );
    }
}

/// J-4409 (CP-M6-3): a taskbar's commit over both outputs that switches the focused window's
/// workspace away leaves no window focused; the commit back gives the focus back to the
/// window that had it (as the host's workspace keys focus the window in front), told to the
/// host and to the window's keyboard. A refused switch gives nothing back.
#[test]
fn a_commit_back_gives_the_focus_back_to_the_window_that_had_it() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs;
    let mut app = desk.hosted.fixture.connect().expect("a client");
    let toplevel = desk.hosted.map_placed(&mut app, 0.0, 0.0);
    let focused = desk.hosted.fixture.state().window_focus();
    assert!(focused.is_some(), "the new window is focused");
    let mut switch =
        |desk: &mut Desk, workspaces: &[usize], groups: [u32; 2], reply: fn() -> Reply| {
            desk.commit(workspaces);
            let first = desk.switch_asked(left, groups[0]);
            let second = desk.switch_asked(right, groups[1]);
            desk.answer(&first, reply());
            desk.answer(&second, reply());
            desk.hosted
                .fixture
                .roundtrip(&mut app)
                .expect("a roundtrip");
        };

    switch(&mut desk, &[1, 3], [12, 22], allow);
    assert_eq!(desk.hosted.fixture.state().window_focus(), None);
    switch(&mut desk, &[0, 2], [11, 21], deny);
    assert_eq!(
        desk.hosted.fixture.state().window_focus(),
        None,
        "nothing switched"
    );

    let _ = desk.hosted.host.pending();
    switch(&mut desk, &[0, 2], [11, 21], allow);
    assert_eq!(desk.hosted.fixture.state().window_focus(), focused);
    assert_eq!(
        app.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    let told = desk.hosted.host.pending().into_iter().any(|msg| {
        matches!(
            msg,
            ToPolicy::Event(Event::FocusChanged(Some(id))) if Some(id) == focused.map(bridge::policy_window)
        )
    });
    assert!(told, "the host is told of the focus");
}

/// J-3999 (72.3; kept by J-4043 and CP-M6-3, J-4531): a taskbar's switch of an output's
/// group and the overview's (stage 2's `ask_group_switch`) of the same output drop neither:
/// each answer is applied as it comes, so the last answered wins; with one refused, the
/// other's group shows, whichever came first.
#[test]
fn a_taskbar_s_and_the_overview_s_switches_of_one_output_both_hold() {
    let cases = [
        // (the taskbar's answered first, the taskbar's allowed, the overview's allowed,
        // the group shown at the end)
        (true, true, true, 30),
        (false, true, true, 12),
        (true, true, false, 12),
        (false, true, false, 12),
        (true, false, true, 30),
        (false, false, true, 30),
    ];
    for (taskbar_first, taskbar, overview, shown) in cases {
        let what = format!("taskbar first {taskbar_first}, allowed {taskbar}/{overview}");
        let mut desk = Desk::new();
        let [left, _] = desk.outputs;
        desk.commit(&[1]);
        let bar = desk.switch_asked(left, 12);
        desk.hosted
            .fixture
            .state_mut()
            .ask_group_switch(left, GroupId(30), GroupSwitchCause::Expo);
        let picked = desk.hosted.request();
        assert_eq!(
            picked.kind,
            RequestKind::ActivateGroup {
                output: PolicyOutputId(left.0),
                group: GroupId(30),
                cause: GroupSwitchCause::Expo,
                mode: None,
            },
            "{what}"
        );
        let verdict = |allowed: bool| if allowed { allow() } else { deny() };
        if taskbar_first {
            desk.answer(&bar, verdict(taskbar));
            desk.answer(&picked, verdict(overview));
        } else {
            desk.answer(&picked, verdict(overview));
            desk.answer(&bar, verdict(taskbar));
        }
        assert_eq!(
            desk.hosted.dropped(),
            Vec::<u64>::new(),
            "{what}: none dropped"
        );
        let world = desk.hosted.fixture.state_mut().policy_world_now();
        assert_eq!(
            world.outputs[0].active_group,
            Some(GroupId(shown)),
            "{what}"
        );
    }
}

/// m7 dog2 (the homes, the user's U1 and U2): a window of fixture-2's hidden group 22 shows
/// on fixture-1 once fixture-2 goes (its group is stray), and the host is told its home
/// (REHOMED); the user's drag of it on fixture-1 keeps the home (INTERACTIVE). When fixture-2
/// comes back, the host's place to the home, its group 22 again and fixture-2's switch to 21
/// put it back on fixture-2, hidden by its group, and the world tells no home any more.
#[test]
fn a_hidden_workspaces_window_goes_home_hidden_after_the_replug() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs;
    let mut client = desk.hosted.fixture.connect().expect("a client");
    desk.hosted.map_placed(&mut client, 1380.0, 100.0);
    let id = desk
        .hosted
        .fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("a window");
    let policy_id = bridge::policy_window(id);
    desk.hosted.send(vec![Command::SetGroup {
        id: policy_id,
        group: Some(GroupId(22)),
    }]);
    let placed = desk
        .hosted
        .fixture
        .state()
        .windows()
        .rect(id)
        .expect("placed");
    assert!(!desk.hosted.fixture.state().windows().is_shown(id));
    let right_frame = desk
        .hosted
        .fixture
        .state()
        .output_frame(right)
        .expect("a frame");
    let _ = desk.hosted.host.pending();

    desk.hosted.fixture.remove_output(right);
    desk.hosted
        .fixture
        .roundtrip(&mut client)
        .expect("a roundtrip");
    let windows = desk.hosted.fixture.state().windows();
    assert_eq!(windows.output_of(id), Some(left));
    assert!(windows.is_shown(id), "its group is stray");
    let told = |pending: Vec<ToPolicy>, reason: ChangeReason| {
        pending.into_iter().find_map(|msg| match msg {
            ToPolicy::Event(Event::WindowChanged {
                info, reason: r, ..
            }) if info.id == policy_id && r == reason => Some(info),
            _ => None,
        })
    };
    let rehomed = told(desk.hosted.host.pending(), ChangeReason::Rehomed).expect("told");
    let home = rehomed.home.expect("a home");
    assert_eq!(home.head.connector, "fixture-2");
    assert_eq!(
        (home.rect.x, home.rect.y, home.rect.width, home.rect.height),
        (1380.0, 100.0, placed.width(), placed.height())
    );

    let at = desk
        .hosted
        .fixture
        .state()
        .windows()
        .rect(id)
        .expect("placed");
    let from = (at.left() + 20.0, at.top() + 20.0);
    let fixture = &mut desk.hosted.fixture;
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(from.0, from.1);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(from.0 + 40.0, from.1 + 30.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let dropped = told(desk.hosted.host.pending(), ChangeReason::Interactive).expect("told");
    assert_eq!(dropped.home.map(|h| h.rect), Some(home.rect), "kept");

    desk.hosted.fixture.state_mut().add_output(
        Output::new(
            "fixture-2".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "fixture".into(),
                serial_number: String::new(),
            },
        ),
        right_frame,
        HeadId(1),
    );
    desk.hosted
        .fixture
        .roundtrip(&mut client)
        .expect("a roundtrip");
    let world = desk.hosted.fixture.state_mut().policy_world_now();
    let back = world
        .outputs
        .iter()
        .find(|o| o.identity.connector == "fixture-2")
        .expect("fixture-2 is back")
        .id;
    let told_home = world.windows[0].home.clone().expect("still a home");
    assert_eq!(told_home.rect, home.rect, "the same frame");

    desk.hosted.send(vec![
        Command::Place {
            id: policy_id,
            rect: told_home.rect,
            transition: None,
        },
        Command::SetGroup {
            id: policy_id,
            group: Some(GroupId(22)),
        },
        Command::ActivateGroup {
            output: back,
            group: GroupId(21),
            transition: None,
        },
    ]);
    desk.hosted
        .fixture
        .roundtrip(&mut client)
        .expect("a roundtrip");
    let windows = desk.hosted.fixture.state().windows();
    let back = OutputId(back.0);
    assert_eq!(windows.output_of(id), Some(back), "home");
    assert_eq!(windows.group(id), Some(WmGroupId(22)));
    assert!(!windows.is_shown(id), "hidden by its group again");
    let world = desk.hosted.fixture.state_mut().policy_world_now();
    assert_eq!(world.windows[0].home, None);
}
